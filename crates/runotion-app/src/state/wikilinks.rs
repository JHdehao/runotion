//! 正文 `[[` 双向链接（WikiLinks）检测、自动补全与页底反向链接（Backlinks）索引

use super::AppState;
use crate::i18n::Locale;
use rune::TextEdit;
use runotion_core::{BlockKind, Id, Page, PageKind, RichText, SqliteStore, Store, TxSource, now_ms};
use std::collections::HashMap;

/// 页面无标题时的统一展示名（本地化）
pub fn untitled_label(locale: Locale) -> &'static str {
    locale.t("无标题", "Untitled")
}

/// 页面在双向链接场景中的展示标题（空标题回退到本地化「无标题 / Untitled」）
pub fn page_display_title(title: &str, locale: Locale) -> String {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        untitled_label(locale).to_string()
    } else {
        trimmed.to_string()
    }
}

/// 清洗将要写入 `[[...]]` 的页面标题：剔除嵌套括号与换行，避免产生畸形/无法解析的链接
pub fn sanitize_wikilink_title(title: &str) -> String {
    let cleaned = title
        .replace("[[", "")
        .replace("]]", "")
        .replace(['\r', '\n'], " ");
    let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    cleaned.trim().to_string()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WikiLinkMenuState {
    pub block_id: Id,
    pub query: String,
    pub selected_idx: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BacklinkHit {
    pub source_page_id: Id,
    pub source_title: String,
    pub snippet: String,
}

/// 工作区反向链接倒排索引：按页面块批量构建一次，避免每次按键逐页查库与全库扫描
#[derive(Debug, Default)]
pub struct BacklinkIndex {
    /// 小写 wikilink 标题 -> (来源 page_id -> 首匹配块摘要，None 表示空正文子页面引用)
    wiki_by_title: HashMap<String, HashMap<Id, Option<String>>>,
    /// 子页面目标 page_id -> (来源 page_id -> 摘要)
    subpage_by_target: HashMap<Id, HashMap<Id, Option<String>>>,
    /// 小写展示标题 -> (page_id, 展示标题)，供渲染路径 O(1) 解析双向链接
    page_titles: HashMap<String, (Id, String)>,
}

impl BacklinkIndex {
    fn build(pages: &[Page], store: &SqliteStore, locale: Locale) -> Self {
        let mut index = Self::default();
        for p in pages {
            if p.kind == PageKind::Row {
                continue;
            }
            let display = page_display_title(&p.title, locale);
            for key in link_title_keys(&p.title, locale) {
                index
                    .page_titles
                    .entry(key)
                    .or_insert_with(|| (p.id.clone(), display.clone()));
            }
            let Ok(blocks) = store.list_blocks(&p.id) else {
                continue;
            };
            for b in &blocks {
                let plain = b.content.plain_text();
                let snippet = backlink_snippet(&plain);
                if let BlockKind::SubPage { target_page_id } = &b.kind {
                    index
                        .subpage_by_target
                        .entry(target_page_id.clone())
                        .or_default()
                        .entry(p.id.clone())
                        .or_insert_with(|| snippet.clone());
                }
                for title in extract_wikilink_titles(&plain) {
                    index
                        .wiki_by_title
                        .entry(title.to_lowercase())
                        .or_default()
                        .entry(p.id.clone())
                        .or_insert_with(|| snippet.clone());
                }
            }
        }
        index
    }
}

/// 双向链接匹配键：普通标题用自身小写；空标题页同时兼容本地化回退名与英文 Untitled
fn link_title_keys(title: &str, locale: Locale) -> Vec<String> {
    let trimmed = title.trim();
    if !trimmed.is_empty() {
        return vec![trimmed.to_lowercase()];
    }
    let mut keys = vec![
        "无标题".to_string(),
        "untitled".to_string(),
        untitled_label(locale).to_lowercase(),
    ];
    keys.sort();
    keys.dedup();
    keys
}

fn backlink_snippet(plain: &str) -> Option<String> {
    let trimmed = plain.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut s: String = trimmed.chars().take(72).collect();
    if trimmed.chars().count() > 72 {
        s.push('…');
    }
    Some(s)
}

/// 从块正文提取所有完整 `[[目标标题]]` 双向链接
pub fn extract_wikilink_titles(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find("[[") {
        let after_open = &rest[open + 2..];
        let Some(close) = after_open.find("]]") else {
            break;
        };
        let title = after_open[..close].trim();
        if !title.is_empty() && !title.contains('\n') && !out.iter().any(|x| x == title) {
            out.push(title.to_string());
        }
        rest = &after_open[close + 2..];
    }
    out
}

/// 检测文本尾部是否存在尚未闭合的 `[[关键词`（用于触发页面自动补全弹窗）
pub fn detect_open_wikilink_query(text: &str) -> Option<&str> {
    let open = text.rfind("[[")?;
    let tail = &text[open + 2..];
    if tail.contains("]]") || tail.contains('\n') {
        return None;
    }
    Some(tail)
}

impl AppState {
    /// 根据当前 `[[` 查询筛选可链接的目标页面（排除自身与数据库行）
    pub fn filtered_wikilink_candidates(&self) -> Vec<&Page> {
        let q = self
            .wikilink_menu
            .as_ref()
            .map(|m| m.query.trim().to_lowercase())
            .unwrap_or_default();
        self.pages
            .iter()
            .filter(|p| {
                p.kind != PageKind::Row
                    && self.active_page_id.as_ref() != Some(&p.id)
                    && (q.is_empty() || p.title.to_lowercase().contains(&q))
            })
            .take(8)
            .collect()
    }

    /// 选中 `[[` 候选页面：将块尾未闭合的 `[[query` 替换为 `[[页面标题]] ` 并持久化
    pub fn insert_wikilink_to_page(&mut self, target_page_id: &Id) {
        let Some(menu) = self.wikilink_menu.take() else {
            return;
        };
        let Some(raw_title) = self
            .pages
            .iter()
            .find(|p| &p.id == target_page_id)
            .map(|p| page_display_title(&p.title, self.locale))
        else {
            return;
        };
        let cleaned = sanitize_wikilink_title(&raw_title);
        let title_clean = if cleaned.is_empty() {
            untitled_label(self.locale).to_string()
        } else {
            cleaned
        };
        let updated_text = self.block_edits.get(&menu.block_id).map(|edit| {
            let base = if let Some(open) = edit.text.rfind("[[") {
                &edit.text[..open]
            } else {
                edit.text.as_str()
            };
            format!("{base}[[{title_clean}]] ")
        });
        if let Some(next_text) = updated_text
            && let Some(idx) = self
                .active_blocks
                .iter()
                .position(|b| b.id == menu.block_id)
        {
            let before = self.active_blocks.clone();
            let mut updated = self.active_blocks[idx].clone();
            updated.content = RichText::from_plain(&next_text);
            updated.updated_at = now_ms();
            // 先落盘成功再提交内存状态；失败时保留原块与原编辑文本（仍含 `[[query`）供重试
            match self.store.upsert_block(&updated) {
                Ok(_) => {
                    self.active_blocks[idx] = updated;
                    let mut edit = TextEdit::new(&next_text);
                    edit.set_single_line(false);
                    edit.focused = true;
                    edit.set_caret(next_text.len());
                    self.block_edits.insert(menu.block_id.clone(), edit);
                    self.push_blocks_tx(
                        "插入双向链接",
                        &before,
                        &self.active_blocks,
                        TxSource::User,
                    );
                }
                Err(e) => {
                    self.status_toast = Some(match self.locale {
                        Locale::ZhCn => format!("插入双向链接失败：{e}"),
                        Locale::EnUs => format!("Failed to insert wikilink: {e}"),
                    });
                }
            }
        }
        self.backlink_index = None;
        self.refresh_active_backlinks();
    }

    /// 扫描工作区中所有引用当前页的双向链接（`[[当前页标题]]` 或 `SubPage` 块）
    pub fn refresh_active_backlinks(&mut self) {
        self.active_backlinks.clear();
        let Some(active_id) = self.active_page_id.clone() else {
            return;
        };
        let Some(active_title) = self
            .pages
            .iter()
            .find(|p| p.id == active_id)
            .map(|p| p.title.trim().to_string())
        else {
            return;
        };
        let target_keys = link_title_keys(&active_title, self.locale);
        // 每次刷新都按当前存储重建倒排索引，避免块/页面被删除或改写后仍命中陈旧缓存
        self.backlink_index = Some(BacklinkIndex::build(
            &self.pages,
            self.store.as_ref(),
            self.locale,
        ));
        let Some(index) = self.backlink_index.as_ref() else {
            return;
        };
        let mut candidates: HashMap<Id, Option<String>> = HashMap::new();
        if let Some(sub) = index.subpage_by_target.get(&active_id) {
            for (pid, snip) in sub {
                candidates.insert(pid.clone(), snip.clone());
            }
        }
        for key in &target_keys {
            if let Some(wiki) = index.wiki_by_title.get(key) {
                for (pid, snip) in wiki {
                    candidates
                        .entry(pid.clone())
                        .or_insert_with(|| snip.clone());
                }
            }
        }
        for p in &self.pages {
            if p.id == active_id || p.kind == PageKind::Row {
                continue;
            }
            let Some(snippet) = candidates.get(&p.id) else {
                continue;
            };
            let snippet = match snippet {
                Some(s) => s.clone(),
                None => self.locale.t("子页面引用", "Subpage reference").to_string(),
            };
            self.active_backlinks.push(BacklinkHit {
                source_page_id: p.id.clone(),
                source_title: if p.title.trim().is_empty() {
                    self.locale.t("无标题", "Untitled").to_string()
                } else {
                    p.title.clone()
                },
                snippet,
            });
        }
    }

    /// 解析当前块正文里出现的所有有效 `[[标题]]` 目标页面（供块下方渲染快捷跳转胶囊）
    pub fn resolve_block_wikilinks(&self, text: &str) -> Vec<(Id, String)> {
        let mut resolved = Vec::new();
        for title in extract_wikilink_titles(text) {
            let lower = title.to_lowercase();
            let found = if let Some(index) = &self.backlink_index {
                index.page_titles.get(&lower).cloned()
            } else {
                // 未构建反向链接索引时的兜底路径（正常页面切换后索引已完成预热）
                self.pages
                    .iter()
                    .find(|p| {
                        p.kind != PageKind::Row
                            && page_display_title(&p.title, self.locale).to_lowercase() == lower
                    })
                    .map(|p| (p.id.clone(), page_display_title(&p.title, self.locale)))
            };
            if let Some((id, display)) = found
                && !resolved.iter().any(|(rid, _)| rid == &id)
            {
                resolved.push((id, display));
            }
        }
        resolved
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn wikilink_extraction_and_open_query_detection() {
        assert_eq!(
            extract_wikilink_titles("参考 [[架构设计]] 与 [[产品路线图]]"),
            vec!["架构设计".to_string(), "产品路线图".to_string()]
        );
        assert_eq!(detect_open_wikilink_query("链接到 [[架构"), Some("架构"));
        assert_eq!(detect_open_wikilink_query("已完成 [[架构]]"), None);
    }

    #[test]
    fn wikilink_titles_are_sanitized_and_untitled_is_localized() {
        assert_eq!(sanitize_wikilink_title("  [[嵌套]]\n设计  文档 "), "嵌套 设计 文档");
        assert_eq!(page_display_title("   ", Locale::ZhCn), "无标题");
        assert_eq!(page_display_title("   ", Locale::EnUs), "Untitled");
        assert_eq!(page_display_title(" 架构设计 ", Locale::ZhCn), "架构设计");
        let keys = link_title_keys("", Locale::ZhCn);
        assert!(keys.contains(&"无标题".to_string()));
        assert!(keys.contains(&"untitled".to_string()));
    }
}
