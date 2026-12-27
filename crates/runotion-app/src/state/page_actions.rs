//! 侧栏偏好、页面右键菜单操作、侧边预览（Page Peek）、AI 文件附件与快捷模型切换

use super::{
    AiAttachment, AppState, MAX_RECENT_PAGES_CAP, PREF_OFFLINE_PINNED, PREF_PANEL_WIDTHS,
    PREF_SIDEBAR_PREFS, PREF_WIKI_PAGES, PageMenuState, PagePeekState, QuickModelOption,
    SidebarPrefs, keychain,
};
use rune::TextEdit;
use crate::i18n::Locale;
use runotion_agent::{ProviderKind, ReasoningEffort};
use runotion_core::{
    Block, CreatePageInput, Id, RichText, Store, UpdatePagePatch, now_ms, position,
};
use std::collections::HashMap;
use std::path::Path;

/// 侧边预览中某块可编辑文本：与主编辑器保持一致，按块类型读取真正渲染的字段
fn peek_block_editable(kind: &runotion_core::BlockKind) -> bool {
    kind.is_text_editable()
        || matches!(
            kind,
            runotion_core::BlockKind::Math { .. }
                | runotion_core::BlockKind::Mermaid { .. }
                | runotion_core::BlockKind::Image { .. }
        )
}

fn peek_block_edit_text(block: &Block) -> String {
    match &block.kind {
        runotion_core::BlockKind::Math { expression } => expression.clone(),
        runotion_core::BlockKind::Mermaid { source } => source.clone(),
        runotion_core::BlockKind::Image { caption, .. } => caption.clone(),
        _ => block.content.plain_text(),
    }
}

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

        // 复制块内容并保持父子嵌套映射；任一读取/写入失败都回滚新建副本页
        let src_blocks = match self.store.list_blocks(page_id) {
            Ok(blocks) => blocks,
            Err(e) => {
                let _ = self.store.purge_page(&created.id);
                self.page_menu = None;
                self.status_toast = Some(match self.locale {
                    Locale::ZhCn => format!("创建页面副本失败：{e}"),
                    Locale::EnUs => format!("Failed to duplicate page: {e}"),
                });
                return;
            }
        };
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
        if !cloned_blocks.is_empty()
            && let Err(e) = self.store.replace_page_blocks(&created.id, &cloned_blocks)
        {
            let _ = self.store.purge_page(&created.id);
            self.page_menu = None;
            self.status_toast = Some(match self.locale {
                Locale::ZhCn => format!("创建页面副本失败：{e}"),
                Locale::EnUs => format!("Failed to duplicate page: {e}"),
            });
            return;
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
        let prev_peek_page = self.page_peek.as_ref().map(|p| p.page_id.clone());
        let peek_changed = self.flush_page_peek_edits();
        // 原预览若正展示当前激活页面且改动了内容，需同步刷新主编辑器视图
        if peek_changed
            && let Some(pid) = prev_peek_page
            && self.active_page_id.as_ref() == Some(&pid)
        {
            self.load_page_view(&pid);
        }
        let Ok(page) = self.store.get_page(page_id) else {
            return;
        };
        let blocks = self.store.list_blocks(page_id).unwrap_or_default();
        let mut block_edits = HashMap::new();
        for b in &blocks {
            if !peek_block_editable(&b.kind) {
                continue;
            }
            let mut ed = TextEdit::new(peek_block_edit_text(b));
            ed.set_single_line(false);
            block_edits.insert(b.id.clone(), ed);
        }
        let original_title = page.title.clone();
        self.page_peek = Some(PagePeekState {
            page_id: page.id,
            title_edit: TextEdit::new(&original_title),
            original_title,
            blocks,
            block_edits,
        });
        self.page_menu = None;
    }

    /// 将页面预览中的未提交编辑写回存储，返回是否有实际变更
    pub fn flush_page_peek_edits(&mut self) -> bool {
        let Some(peek) = &mut self.page_peek else {
            return false;
        };
        let mut changed = false;
        let pid = peek.page_id.clone();
        let new_title = peek.title_edit.text.clone();
        let mut save_error: Option<String> = None;
        // 仅当预览标题相对打开/上次落盘基线发生变化才写入，写入失败不推进基线以便重试
        if new_title != peek.original_title {
            match self.store.get_page(&pid) {
                Ok(cur) if cur.title == new_title => {
                    peek.original_title = new_title;
                }
                Ok(_) => match self.store.update_page(
                    &pid,
                    UpdatePagePatch {
                        title: Some(new_title.clone()),
                        ..Default::default()
                    },
                ) {
                    Ok(_) => {
                        if self.active_page_id.as_ref() == Some(&pid) {
                            self.title_edit = TextEdit::new(&new_title);
                        }
                        peek.original_title = new_title;
                        changed = true;
                    }
                    Err(e) => {
                        if save_error.is_none() {
                            save_error = Some(e.to_string());
                        }
                    }
                },
                Err(e) => {
                    if save_error.is_none() {
                        save_error = Some(e.to_string());
                    }
                }
            }
        }
        for b in &mut peek.blocks {
            if !peek_block_editable(&b.kind) {
                continue;
            }
            let Some(new_text) = peek.block_edits.get(&b.id).map(|ed| ed.text.clone()) else {
                continue;
            };
            let old_text = peek_block_edit_text(b);
            if new_text == old_text {
                continue;
            }
            let prev = b.clone();
            match &mut b.kind {
                runotion_core::BlockKind::Math { expression } => {
                    *expression = new_text.clone();
                    b.content = RichText::from_plain(&new_text);
                }
                runotion_core::BlockKind::Mermaid { source } => {
                    *source = new_text.clone();
                    b.content = RichText::from_plain(&new_text);
                }
                runotion_core::BlockKind::Image { caption, .. } => {
                    *caption = new_text.clone();
                }
                _ => {
                    b.content = RichText::from_plain(&new_text);
                }
            }
            b.updated_at = now_ms();
            if let Err(e) = self.store.upsert_block(b) {
                *b = prev;
                if save_error.is_none() {
                    save_error = Some(e.to_string());
                }
            } else {
                changed = true;
            }
        }
        if let Some(err) = save_error {
            self.status_toast = Some(match self.locale {
                Locale::ZhCn => format!("保存预览编辑失败：{err}"),
                Locale::EnUs => format!("Failed to save preview edits: {err}"),
            });
        }
        if changed {
            self.backlink_index = None;
        }
        changed
    }

    pub fn close_page_peek(&mut self) {
        // 先落盘主编辑器未提交编辑，再合入预览编辑，避免关闭预览时丢失主编辑器输入
        self.flush_edits_to_store();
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

    /// AI 输入口附加本地文件（有界读取前缀内容供上下文注入，超长安全截断）
    pub fn attach_ai_file_path(&mut self, path: &Path) {
        use std::io::Read as _;
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("未命名文件")
            .to_string();
        let meta_size = std::fs::metadata(path).map_or(0, |m| m.len());
        // 只读取前缀字节（12k 字符最多约 48 KB UTF-8），避免大文件/日志占满 UI 线程或 OOM
        const MAX_PREVIEW_BYTES: u64 = 64 * 1024;
        const MAX_CHARS: usize = 12_000;
        let mut bytes = Vec::new();
        let read_result = std::fs::File::open(path).and_then(|file| {
            let mut limited = file.take(MAX_PREVIEW_BYTES);
            limited.read_to_end(&mut bytes).map(|_| ())
        });
        let preview = match read_result {
            Ok(()) => {
                if bytes.iter().take(1024).any(|&b| b == 0) {
                    None
                } else {
                    let mut text = String::from_utf8_lossy(&bytes).into_owned();
                    // 有界读取可能在多字节 UTF-8 字符中间截断：去掉末尾的替换符
                    while text.ends_with('\u{FFFD}') {
                        text.pop();
                    }
                    if text.chars().count() <= MAX_CHARS {
                        Some(text)
                    } else {
                        let mut truncated: String = text.chars().take(MAX_CHARS).collect();
                        truncated.push_str("\n…（文件过长已截断）");
                        Some(truncated)
                    }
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
        // 点击已选中的强度档位不重复写钥匙串/持久化，避免每次点击触发同步子进程
        if self.ai.route.reasoning_effort == effort {
            return;
        }
        let mut route = self.ai.route.clone();
        route.reasoning_effort = effort;
        self.ai.apply_route(route.clone(), self.ai.allow_writes);
        let kc = keychain::persist_route_with_keychain(self.store.as_ref(), &route);
        self.ai.api_key_in_keychain = kc.stored_in_keychain;
        self.status_toast = Some(match kc.error {
            Some(err) => match self.locale {
                Locale::ZhCn => format!("保存思考强度失败：{err}"),
                Locale::EnUs => format!("Failed to save reasoning effort: {err}"),
            },
            None => format!("思考强度已调整为：{}", effort.label()),
        });
    }

    pub fn select_quick_ai_model(&mut self, opt_id: &str) {
        let Some(opt) = Self::quick_model_options().iter().find(|o| o.id == opt_id) else {
            return;
        };
        let mut route = self.ai.route.clone();
        let current_endpoint = keychain::route_key_endpoint(&route);
        let target_endpoint = keychain::endpoint_for(opt.provider, opt.base_url);
        let target_is_local = keychain::is_local_endpoint(opt.base_url);
        let route_has_key = route.api_key.as_deref().is_some_and(|k| !k.trim().is_empty());
        // 仅复用属于同一端点的密钥；跨厂商标或被保留的旧密钥必须重新输入，避免泄露给其它服务商
        let target_key = if target_is_local {
            None
        } else if current_endpoint == target_endpoint && route_has_key {
            route.api_key.clone()
        } else {
            keychain::load_secret_for_endpoint(self.store.as_ref(), &target_endpoint)
        };
        let reusing_foreign_key =
            route_has_key && current_endpoint != target_endpoint && !target_is_local;
        let needs_key = !target_is_local
            && target_key.is_none()
            && (opt.provider == ProviderKind::Anthropic || reusing_foreign_key);
        if needs_key {
            self.ai_model_picker_open = false;
            self.open_ai_settings();
            self.ai_settings.provider = opt.provider;
            self.ai_settings.label = TextEdit::new(opt.name);
            self.ai_settings.base_url = TextEdit::new(opt.base_url);
            self.ai_settings.model = TextEdit::new(opt.model);
            self.ai_settings.api_key = TextEdit::new("");
            self.ai_settings.error_msg = None;
            self.status_toast = Some(match self.locale {
                Locale::ZhCn => format!("请先在 API 设置中填写 {} 的 API Key", opt.name),
                Locale::EnUs => format!("Please enter the API Key for {}", opt.name),
            });
            return;
        }
        route.label = opt.name.to_string();
        route.provider = opt.provider;
        route.base_url = opt.base_url.to_string();
        route.model = opt.model.to_string();
        route.api_key = target_key;
        self.ai.apply_route(route.clone(), self.ai.allow_writes);
        let kc = keychain::persist_route_with_keychain(self.store.as_ref(), &route);
        self.ai.api_key_in_keychain = kc.stored_in_keychain;
        self.ai_model_picker_open = false;
        self.status_toast = Some(match kc.error {
            Some(err) => match self.locale {
                Locale::ZhCn => format!("切换模型失败：{err}"),
                Locale::EnUs => format!("Failed to switch model: {err}"),
            },
            None => format!("已切换模型：{}", self.ai.route_label),
        });
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use runotion_agent::ModelRoute;

    #[test]
    fn closing_peek_keeps_main_editor_edits() {
        let mut st = AppState::new_in_memory().unwrap();
        let pid = st.active_page_id.clone().unwrap();
        let bid = st.active_blocks[0].id.clone();
        st.open_page_side_peek(&pid);
        assert!(st.page_peek.is_some());

        // 预览打开期间主编辑器继续输入（未提交）
        st.title_edit = TextEdit::new("主编辑器标题");
        if let Some(ed) = st.block_edits.get_mut(&bid) {
            *ed = TextEdit::new("主编辑器正文");
        }
        st.close_page_peek();

        assert_eq!(st.store.get_page(&pid).unwrap().title, "主编辑器标题");
        let blocks = st.store.list_blocks(&pid).unwrap();
        let first = blocks.iter().find(|b| b.id == bid).unwrap();
        assert_eq!(first.content.plain_text(), "主编辑器正文");
        assert_eq!(st.title_edit.text, "主编辑器标题");
    }

    #[test]
    fn switching_provider_never_reuses_or_deletes_foreign_key() {
        keychain::clear_test_vault();
        let mut st = AppState::new_in_memory().unwrap();
        let openai_route = ModelRoute {
            label: "OpenAI".into(),
            provider: ProviderKind::OpenAiCompat,
            base_url: "https://api.openai.com/v1".into(),
            model: "gpt-4o-mini".into(),
            api_key: Some("sk-openai-secret".into()),
            ..ModelRoute::default()
        };
        keychain::persist_route_with_keychain(st.store.as_ref(), &openai_route);
        st.ai.apply_route(openai_route, true);

        // 切到 Anthropic 不得把 OpenAI key 发往 api.anthropic.com，而是要求重新输入
        st.select_quick_ai_model("anthropic-sonnet");
        assert!(st.ai_settings_open);
        assert_eq!(st.ai_settings.provider, ProviderKind::Anthropic);
        assert!(st.ai_settings.api_key.text.trim().is_empty());
        assert_eq!(st.ai.route.provider, ProviderKind::OpenAiCompat);
        assert_eq!(st.ai.route.api_key.as_deref(), Some("sk-openai-secret"));

        st.ai_settings.api_key = TextEdit::new("sk-ant-new");
        st.save_ai_settings();
        assert_eq!(st.ai.route.provider, ProviderKind::Anthropic);
        assert_eq!(st.ai.route.api_key.as_deref(), Some("sk-ant-new"));

        // 切到 local-llm 不删除已保存的云端密钥，也不把密钥带进本地路由
        st.select_quick_ai_model("local-llm");
        assert!(keychain::is_local_endpoint(&st.ai.route.base_url));
        assert!(st.ai.route.api_key.is_none());
        assert_eq!(
            keychain::load_secret(keychain::KEYCHAIN_ACCOUNT_AI_API_KEY)
                .unwrap()
                .as_deref(),
            Some("sk-ant-new")
        );

        // 切回 Anthropic 时按端点归属恢复该密钥
        st.select_quick_ai_model("anthropic-sonnet");
        assert_eq!(st.ai.route.provider, ProviderKind::Anthropic);
        assert_eq!(st.ai.route.api_key.as_deref(), Some("sk-ant-new"));
    }
}
