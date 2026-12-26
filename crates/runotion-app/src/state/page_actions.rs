//! 侧栏偏好、页面右键菜单操作、侧边预览（Page Peek）、AI 文件附件与快捷模型切换

use super::{
    AiAttachment, AppState, MAX_RECENT_PAGES_CAP, PREF_OFFLINE_PINNED, PREF_PANEL_WIDTHS,
    PREF_SIDEBAR_PREFS, PREF_WIKI_PAGES, PageMenuState, PagePeekState, QuickModelOption,
    SidebarPrefs, keychain,
};
use rune::TextEdit;
use runotion_agent::{ProviderKind, ReasoningEffort};
use runotion_core::{
    Block, CreatePageInput, Id, RichText, Store, UpdatePagePatch, now_ms, position,
};
use std::collections::HashMap;
use std::path::Path;

impl AppState {
    pub fn update_sidebar_prefs(&mut self, mutate: impl FnOnce(&mut SidebarPrefs)) {
        mutate(&mut self.sidebar_prefs);
        self.sidebar_prefs.recent_limit =
            self.sidebar_prefs.recent_limit.clamp(1, MAX_RECENT_PAGES_CAP);
        self.sidebar_prefs.width = self.sidebar_prefs.width.clamp(180.0, 380.0);
        self.sidebar_width = self.sidebar_prefs.width;
        if let Ok(json) = serde_json::to_string(&self.sidebar_prefs) {
            let _ = self.store.set_pref(PREF_SIDEBAR_PREFS, &json);
        }
    }

    pub fn persist_panel_widths(&self) {
        let arr = [
            self.ai_panel_width.clamp(300.0, 560.0),
            self.ai_threads_width.clamp(180.0, 340.0),
            self.page_peek_width.clamp(360.0, 780.0),
        ];
        if let Ok(json) = serde_json::to_string(&arr) {
            let _ = self.store.set_pref(PREF_PANEL_WIDTHS, &json);
        }
    }

    pub fn open_page_menu(&mut self, page_id: &Id, from_recent: bool) {
        if self
            .page_menu
            .as_ref()
            .is_some_and(|m| &m.page_id == page_id && m.from_recent == from_recent)
        {
            self.page_menu = None;
            return;
        }
        let title = self
            .pages
            .iter()
            .find(|p| &p.id == page_id)
            .map(|p| p.title.clone())
            .unwrap_or_default();
        self.page_menu = Some(PageMenuState {
            page_id: page_id.clone(),
            from_recent,
            renaming: false,
            rename_edit: TextEdit::new(&title),
            moving: false,
        });
    }

    pub fn close_page_menu(&mut self) {
        self.page_menu = None;
    }

    pub fn toggle_favorite_page(&mut self, page_id: &Id) {
        let Some(page) = self.pages.iter().find(|p| &p.id == page_id).cloned() else {
            return;
        };
        if self
            .store
            .update_page(
                page_id,
                UpdatePagePatch {
                    is_favorite: Some(!page.is_favorite),
                    ..Default::default()
                },
            )
            .is_ok()
        {
            self.reload_sidebar();
            self.status_toast = Some(if !page.is_favorite {
                "已添加到最爱".to_string()
            } else {
                "已移出最爱".to_string()
            });
        }
    }

    pub fn remove_from_recent(&mut self, page_id: &Id) {
        self.recent_page_ids.retain(|id| id != page_id);
        self.persist_recent_pages();
        self.page_menu = None;
        self.status_toast = Some("已从「最近」中移除".to_string());
    }

    pub fn toggle_offline_pin(&mut self, page_id: &Id) {
        if self.offline_pinned_pages.contains(page_id) {
            self.offline_pinned_pages.remove(page_id);
            self.status_toast = Some("已关闭该页离线固定".to_string());
        } else {
            self.offline_pinned_pages.insert(page_id.clone());
            self.status_toast = Some("已开启离线查看（本地 SQLite 持久缓存）".to_string());
        }
        let raw: Vec<&str> = self.offline_pinned_pages.iter().map(Id::as_str).collect();
        if let Ok(json) = serde_json::to_string(&raw) {
            let _ = self.store.set_pref(PREF_OFFLINE_PINNED, &json);
        }
    }

    pub fn toggle_wiki_page(&mut self, page_id: &Id) {
        if self.wiki_pages.contains(page_id) {
            self.wiki_pages.remove(page_id);
            self.status_toast = Some("已转为普通页面".to_string());
        } else {
            self.wiki_pages.insert(page_id.clone());
            self.status_toast = Some("已转换为 Wiki 百科页面".to_string());
        }
        let raw: Vec<&str> = self.wiki_pages.iter().map(Id::as_str).collect();
        if let Ok(json) = serde_json::to_string(&raw) {
            let _ = self.store.set_pref(PREF_WIKI_PAGES, &json);
        }
        self.page_menu = None;
    }

    /// 创建页面副本（`to_private_root == true` 存至私人空间根目录，否则放同级）
    pub fn duplicate_page(&mut self, page_id: &Id, to_private_root: bool) {
        self.flush_edits_to_store();
        let Ok(src) = self.store.get_page(page_id) else {
            return;
        };
        let copy_title = if src.title.trim().is_empty() {
            "无标题 (副本)".to_string()
        } else {
            format!("{} (副本)", src.title)
        };
        let target_parent = if to_private_root {
            None
        } else {
            src.parent_id.clone()
        };
        let Ok(created) = self.store.create_page(CreatePageInput {
            parent_id: target_parent,
            kind: src.kind,
            title: copy_title,
            icon: src.icon.clone(),
            cover: src.cover.clone(),
            style: src.style.clone(),
            after_id: if to_private_root {
                None
            } else {
                Some(src.id.clone())
            },
        }) else {
            return;
        };

        // 复制块内容并保持父子嵌套映射
        let src_blocks = self.store.list_blocks(page_id).unwrap_or_default();
        let mut id_map: HashMap<Id, Id> = HashMap::new();
        for b in &src_blocks {
            id_map.insert(b.id.clone(), Id::new());
        }
        let ts = now_ms();
        let cloned_blocks: Vec<Block> = src_blocks
            .into_iter()
            .filter_map(|b| {
                let new_id = id_map.get(&b.id)?.clone();
                let new_parent = b
                    .parent_block_id
                    .as_ref()
                    .and_then(|pid| id_map.get(pid).cloned());
                Some(Block {
                    id: new_id,
                    page_id: created.id.clone(),
                    parent_block_id: new_parent,
                    position: b.position,
                    kind: b.kind,
                    content: b.content,
                    created_at: ts,
                    updated_at: ts,
                    hlc: b.hlc,
                })
            })
            .collect();
        if !cloned_blocks.is_empty() {
            let _ = self.store.replace_page_blocks(&created.id, &cloned_blocks);
        }

        self.reload_sidebar();
        self.select_page(&created.id);
        self.page_menu = None;
        self.status_toast = Some(if to_private_root {
            "已保存副本到私人空间".to_string()
        } else {
            "已创建页面副本".to_string()
        });
    }

    pub fn start_page_menu_rename(&mut self) {
        if let Some(m) = &mut self.page_menu {
            m.renaming = true;
            m.moving = false;
            m.rename_edit.focused = true;
            let end = m.rename_edit.text.len();
            m.rename_edit.set_caret(end);
        }
    }

    pub fn commit_page_menu_rename(&mut self) {
        let Some((pid, new_title)) = self
            .page_menu
            .as_ref()
            .map(|m| (m.page_id.clone(), m.rename_edit.text.trim().to_string()))
        else {
            return;
        };
        if new_title.is_empty() {
            return;
        }
        if self
            .store
            .update_page(
                &pid,
                UpdatePagePatch {
                    title: Some(new_title.clone()),
                    ..Default::default()
                },
            )
            .is_ok()
        {
            self.reload_sidebar();
            if self.active_page_id.as_ref() == Some(&pid) {
                self.title_edit = TextEdit::new(&new_title);
            }
            if let Some(peek) = &mut self.page_peek
                && peek.page_id == pid
            {
                peek.title_edit = TextEdit::new(&new_title);
            }
            self.status_toast = Some(format!("已重命名为「{new_title}」"));
        }
        self.page_menu = None;
    }

    /// 检查 `candidate` 是否为 `page_id` 自身或其后代（防循环移动）
    pub fn is_self_or_descendant(&self, page_id: &Id, candidate: &Id) -> bool {
        let mut cur = Some(candidate);
        let mut guard = 0usize;
        while let Some(id) = cur
            && guard < 64
        {
            if id == page_id {
                return true;
            }
            cur = self
                .pages
                .iter()
                .find(|p| &p.id == id)
                .and_then(|p| p.parent_id.as_ref());
            guard += 1;
        }
        false
    }

    pub fn move_page_to_parent(&mut self, page_id: &Id, new_parent: Option<&Id>) {
        if let Some(target) = new_parent
            && self.is_self_or_descendant(page_id, target)
        {
            self.status_toast = Some("不能移动到自身或子页面下".to_string());
            return;
        }
        let siblings = self.store.list_children(new_parent).unwrap_or_default();
        let last_pos = siblings.last().map(|p| p.position.as_str());
        let new_pos = position::between(last_pos, None);
        if self.store.move_page(page_id, new_parent, new_pos).is_ok() {
            if let Some(target) = new_parent {
                self.expanded_pages.insert(target.clone());
            }
            self.reload_sidebar();
            self.status_toast = Some("已移动页面".to_string());
        }
        self.page_menu = None;
    }

    pub fn open_page_side_peek(&mut self, page_id: &Id) {
        self.flush_edits_to_store();
        self.flush_page_peek_edits();
        let Ok(page) = self.store.get_page(page_id) else {
            return;
        };
        let blocks = self.store.list_blocks(page_id).unwrap_or_default();
        let mut block_edits = HashMap::new();
        for b in &blocks {
            let mut ed = TextEdit::new(b.content.plain_text());
            ed.set_single_line(false);
            block_edits.insert(b.id.clone(), ed);
        }
        self.page_peek = Some(PagePeekState {
            page_id: page.id,
            title_edit: TextEdit::new(&page.title),
            blocks,
            block_edits,
        });
        self.page_menu = None;
    }

    pub fn flush_page_peek_edits(&mut self) {
        let Some(peek) = &mut self.page_peek else {
            return;
        };
        let pid = peek.page_id.clone();
        let new_title = peek.title_edit.text.clone();
        if let Ok(cur) = self.store.get_page(&pid)
            && cur.title != new_title
        {
            let _ = self.store.update_page(
                &pid,
                UpdatePagePatch {
                    title: Some(new_title.clone()),
                    ..Default::default()
                },
            );
            if self.active_page_id.as_ref() == Some(&pid) {
                self.title_edit = TextEdit::new(&new_title);
            }
        }
        for b in &mut peek.blocks {
            if let Some(ed) = peek.block_edits.get(&b.id)
                && ed.text != b.content.plain_text()
            {
                b.content = RichText::from_plain(&ed.text);
                b.updated_at = now_ms();
                let _ = self.store.upsert_block(b);
            }
        }
    }

    pub fn close_page_peek(&mut self) {
        self.flush_page_peek_edits();
        let peek_id = self.page_peek.take().map(|p| p.page_id);
        self.reload_sidebar();
        if let Some(pid) = peek_id
            && self.active_page_id.as_ref() == Some(&pid)
        {
            self.load_page_view(&pid);
        }
    }

    pub fn open_page_in_new_window(&mut self, page_id: &Id) {
        self.flush_edits_to_store();
        self.page_menu = None;
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        {
            if let Ok(exe) = std::env::current_exe()
                && std::process::Command::new(exe)
                    .env("RUNOTION_INITIAL_PAGE", page_id.as_str())
                    .spawn()
                    .is_ok()
            {
                self.status_toast = Some("已在新窗口中打开页面".to_string());
                return;
            }
        }
        self.select_page(page_id);
        self.status_toast = Some("已在当前窗口打开页面".to_string());
    }

    /// AI 输入口附加本地文件（自动读取文本内容供上下文注入，超长安全截断）
    pub fn attach_ai_file_path(&mut self, path: &Path) {
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("未命名文件")
            .to_string();
        let meta_size = std::fs::metadata(path).map_or(0, |m| m.len());
        let preview = match std::fs::read(path) {
            Ok(bytes) => {
                if bytes.iter().take(1024).any(|&b| b == 0) {
                    None
                } else {
                    String::from_utf8(bytes).ok().map(|text| {
                        const MAX_CHARS: usize = 12_000;
                        if text.chars().count() <= MAX_CHARS {
                            text
                        } else {
                            let mut truncated: String = text.chars().take(MAX_CHARS).collect();
                            truncated.push_str("\n…（文件过长已截断）");
                            truncated
                        }
                    })
                }
            }
            Err(_) => {
                self.status_toast = Some(format!("无法读取文件：{name}"));
                return;
            }
        };

        let path_str = path.to_string_lossy().to_string();
        self.ai_attachments.retain(|a| a.path != path_str);
        self.ai_attachments.push(AiAttachment {
            id: Id::new(),
            name: name.clone(),
            path: path_str,
            size_bytes: meta_size,
            content_preview: preview,
        });
        self.status_toast = Some(format!("已附加文件：{name}"));
    }

    pub fn remove_ai_attachment(&mut self, id: &Id) {
        self.ai_attachments.retain(|a| &a.id != id);
    }

    /// 打开精简的「模型选择与思考强度」弹窗（与顶栏齿轮 API 设置解耦）
    pub fn open_ai_model_picker(&mut self) {
        self.ai_model_picker_open = !self.ai_model_picker_open;
    }

    pub fn quick_model_options() -> &'static [QuickModelOption] {
        &[
            QuickModelOption {
                id: "local-llm",
                name: "Local LLM",
                desc: "本地模型 · Ollama / vLLM · 离线免费",
                provider: ProviderKind::OpenAiCompat,
                base_url: runotion_agent::config::DEFAULT_LOCAL_BASE_URL,
                model: runotion_agent::config::DEFAULT_LOCAL_MODEL,
            },
            QuickModelOption {
                id: "openai-4o-mini",
                name: "GPT-4o-mini",
                desc: "OpenAI · 轻量高速",
                provider: ProviderKind::OpenAiCompat,
                base_url: "https://api.openai.com/v1",
                model: "gpt-4o-mini",
            },
            QuickModelOption {
                id: "openai-o3-mini",
                name: "o3-mini",
                desc: "OpenAI · 深度推理",
                provider: ProviderKind::OpenAiCompat,
                base_url: "https://api.openai.com/v1",
                model: "o3-mini",
            },
            QuickModelOption {
                id: "anthropic-sonnet",
                name: "Claude-Sonnet-4",
                desc: "Anthropic · 写作与长文",
                provider: ProviderKind::Anthropic,
                base_url: runotion_agent::config::DEFAULT_ANTHROPIC_BASE_URL,
                model: "claude-sonnet-4-5",
            },
            QuickModelOption {
                id: "deepseek-reasoner",
                name: "DeepSeek-R1",
                desc: "DeepSeek · 逻辑推理",
                provider: ProviderKind::OpenAiCompat,
                base_url: "https://api.deepseek.com/v1",
                model: "deepseek-reasoner",
            },
        ]
    }

    pub fn set_ai_reasoning_effort(&mut self, effort: ReasoningEffort) {
        let mut route = self.ai.route.clone();
        route.reasoning_effort = effort;
        self.ai.apply_route(route.clone(), self.ai.allow_writes);
        let kc = keychain::persist_route_with_keychain(self.store.as_ref(), &route);
        self.ai.api_key_in_keychain = kc.stored_in_keychain;
        self.status_toast = Some(format!("思考强度已调整为：{}", effort.label()));
    }

    pub fn select_quick_ai_model(&mut self, opt_id: &str) {
        let Some(opt) = Self::quick_model_options().iter().find(|o| o.id == opt_id) else {
            return;
        };
        let mut route = self.ai.route.clone();
        let needs_key = opt.provider == ProviderKind::Anthropic
            && route.api_key.as_deref().is_none_or(str::is_empty);
        if needs_key {
            self.ai_model_picker_open = false;
            self.open_ai_settings();
            self.apply_ai_preset("anthropic");
            self.status_toast = Some("请先在 API 设置中填写 Anthropic API Key".to_string());
            return;
        }
        route.label = opt.name.to_string();
        route.provider = opt.provider;
        route.base_url = opt.base_url.to_string();
        route.model = opt.model.to_string();
        if opt.id == "local-llm" {
            route.api_key = None;
        }
        self.ai.apply_route(route.clone(), self.ai.allow_writes);
        let kc = keychain::persist_route_with_keychain(self.store.as_ref(), &route);
        self.ai.api_key_in_keychain = kc.stored_in_keychain;
        self.ai_model_picker_open = false;
        self.status_toast = Some(format!("已切换模型：{}", self.ai.route_label));
    }
}
