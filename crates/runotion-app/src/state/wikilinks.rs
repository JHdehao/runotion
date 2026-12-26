//! 正文 `[[` 双向链接（WikiLinks）检测、自动补全与页底反向链接（Backlinks）索引

use super::AppState;
use rune::TextEdit;
use runotion_core::{BlockKind, Id, Page, PageKind, RichText, Store};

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
        let Some(target_title) = self
            .pages
            .iter()
            .find(|p| &p.id == target_page_id)
            .map(|p| p.title.clone())
        else {
            return;
        };
        let title_clean = if target_title.trim().is_empty() {
            "Untitled".to_string()
        } else {
            target_title
        };
        let updated_text = if let Some(edit) = self.block_edits.get_mut(&menu.block_id) {
            let base = if let Some(open) = edit.text.rfind("[[") {
                &edit.text[..open]
            } else {
                edit.text.as_str()
            };
            let next = format!("{base}[[{title_clean}]] ");
            *edit = TextEdit::new(&next);
            edit.set_single_line(false);
            edit.focused = true;
            Some(next)
        } else {
            None
        };
        if let Some(next_text) = updated_text
            && let Some(b) = self
                .active_blocks
                .iter_mut()
                .find(|b| b.id == menu.block_id)
        {
            b.content = RichText::from_plain(&next_text);
            let _ = self.store.upsert_block(b);
        }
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
        let target_lower = active_title.to_lowercase();
        let mut seen_pages = std::collections::HashSet::new();

        for p in &self.pages {
            if p.id == active_id || p.kind == PageKind::Row {
                continue;
            }
            let Ok(blocks) = self.store.list_blocks(&p.id) else {
                continue;
            };
            for b in &blocks {
                let matched_subpage = matches!(
                    &b.kind,
                    BlockKind::SubPage { target_page_id } if target_page_id == &active_id
                );
                let plain = b.content.plain_text();
                let matched_wiki = !target_lower.is_empty()
                    && extract_wikilink_titles(&plain)
                        .iter()
                        .any(|t| t.to_lowercase() == target_lower);
                if (matched_subpage || matched_wiki) && seen_pages.insert(p.id.clone()) {
                    let snippet = if plain.trim().is_empty() {
                        self.locale.t("子页面引用", "Subpage reference").to_string()
                    } else {
                        let mut s: String = plain.trim().chars().take(72).collect();
                        if plain.trim().chars().count() > 72 {
                            s.push('…');
                        }
                        s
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
                    break;
                }
            }
        }
    }

    /// 解析当前块正文里出现的所有有效 `[[标题]]` 目标页面（供块下方渲染快捷跳转胶囊）
    pub fn resolve_block_wikilinks(&self, text: &str) -> Vec<(Id, String)> {
        let mut resolved = Vec::new();
        for title in extract_wikilink_titles(text) {
            let lower = title.to_lowercase();
            if let Some(target) = self
                .pages
                .iter()
                .find(|p| p.kind != PageKind::Row && p.title.trim().to_lowercase() == lower)
                && !resolved.iter().any(|(id, _)| id == &target.id)
            {
                resolved.push((target.id.clone(), target.title.clone()));
            }
        }
        resolved
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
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
}
