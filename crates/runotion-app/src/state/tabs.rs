//! 多开标签页、历史前进/后退栈、临时新建空白页自动回收与侧栏分组管理

use super::{
    AiSettingsDraft, AppState, CustomSidebarSection, MAX_RECENT_PAGES_CAP, NavView,
    PREF_RECENT_PAGES, SettingsTab, TabTarget, WorkspaceTab,
};
use rune::TextEdit;
use runotion_core::{Block, Id, Page, PageKind, Store};

/// 判断从存储读出的块列表是否为空/仅空白且无媒体块（用于判定未编辑空白新建页）
fn stored_blocks_are_blank(blocks: &[Block]) -> bool {
    blocks.len() <= 1
        && blocks.iter().all(|b| {
            // 只有可编辑文本块且正文为空才算空白；表格/附件/子页面/分隔线等载荷类型一律视为有内容
            b.kind.is_text_editable() && b.content.plain_text().trim().is_empty()
        })
}

/// 读库失败时保守判定为非空白页，防止瞬时错误导致页面被误删
fn stored_blocks_are_blank_result(result: runotion_core::CoreResult<Vec<Block>>) -> bool {
    match result {
        Ok(blocks) => stored_blocks_are_blank(&blocks),
        Err(_) => false,
    }
}

impl AppState {
    pub fn recent_pages(&self) -> Vec<&Page> {
        let limit = self.sidebar_prefs.recent_limit.clamp(1, MAX_RECENT_PAGES_CAP);
        self.recent_page_ids
            .iter()
            .filter_map(|id| self.pages.iter().find(|p| &p.id == id))
            .take(limit)
            .collect()
    }

    pub(super) fn persist_recent_pages(&self) {
        let raw_ids: Vec<&str> = self.recent_page_ids.iter().map(Id::as_str).collect();
        if let Ok(json) = serde_json::to_string(&raw_ids) {
            let _ = self.store.set_pref(PREF_RECENT_PAGES, &json);
        }
    }

    pub(super) fn record_recent_page(&mut self, page_id: &Id) {
        self.recent_page_ids.retain(|id| id != page_id);
        self.recent_page_ids.insert(0, page_id.clone());
        self.recent_page_ids.truncate(MAX_RECENT_PAGES_CAP);
        self.persist_recent_pages();
    }

    /// 判断指定页面是否仍是「未写任何内容」的空白新建页（标题/正文/图标/封面/收藏/子页面均为空）
    pub(super) fn is_page_unedited_blank(&self, page_id: &Id) -> bool {
        let has_children = self
            .pages
            .iter()
            .any(|p| p.parent_id.as_ref() == Some(page_id));
        if has_children {
            return false;
        }
        let page = self
            .pages
            .iter()
            .find(|p| &p.id == page_id)
            .cloned()
            .or_else(|| self.store.get_page(page_id).ok());
        let Some(page) = page else {
            return false;
        };
        if page.kind == PageKind::Database
            || page.icon.is_some()
            || page.cover.is_some()
            || page.is_favorite
        {
            return false;
        }
        if self.active_page_id.as_ref() == Some(page_id) {
            let title_empty = self.title_edit.text.trim().is_empty();
            let blocks_empty = self.active_blocks.len() <= 1
                && self
                    .block_edits
                    .values()
                    .all(|e| e.text.trim().is_empty())
                && self
                    .table_cell_edits
                    .values()
                    .all(|e| e.text.trim().is_empty())
                && self.active_blocks.iter().all(|b| {
                    b.kind.is_text_editable() && b.content.plain_text().trim().is_empty()
                });
            title_empty && blocks_empty
        } else {
            if !page.title.trim().is_empty() {
                return false;
            }
            stored_blocks_are_blank_result(self.store.list_blocks(page_id))
        }
    }

    /// 若当前临时新建页已被写入内容或设置了图标/封面，正式转正保留
    pub(super) fn promote_ephemeral_if_edited(&mut self) {
        if let Some(blank_id) = self.ephemeral_blank_page_id.clone()
            && !self.is_page_unedited_blank(&blank_id)
        {
            self.ephemeral_blank_page_id = None;
            self.record_recent_page(&blank_id);
        }
    }

    /// 离开未写任何内容的临时新建页时自动销毁：不占标签栏、不留空页、不污染「最近」与回收站
    pub fn cleanup_ephemeral_blank_page(&mut self, keep_page_id: Option<&Id>) {
        self.flush_edits_to_store();
        let Some(blank_id) = self.ephemeral_blank_page_id.clone() else {
            return;
        };
        if keep_page_id == Some(&blank_id) {
            return;
        }
        if !self.is_page_unedited_blank(&blank_id) {
            self.ephemeral_blank_page_id = None;
            return;
        }

        self.ephemeral_blank_page_id = None;
        let _ = self.store.purge_page(&blank_id);

        // 从最近访问、导航历史和标签栏中彻底移除
        let before_recent = self.recent_page_ids.len();
        self.recent_page_ids.retain(|id| id != &blank_id);
        if self.recent_page_ids.len() != before_recent {
            self.persist_recent_pages();
        }
        self.nav_history
            .retain(|t| t != &TabTarget::Page(blank_id.clone()));
        if self.nav_history_idx >= self.nav_history.len() {
            self.nav_history_idx = self.nav_history.len().saturating_sub(1);
        }

        let target_blank = TabTarget::Page(blank_id.clone());
        let removed_active = self.active_tab_id.as_ref().is_some_and(|aid| {
            self.tabs
                .iter()
                .any(|t| &t.id == aid && t.target == target_blank)
        });
        self.tabs.retain(|t| t.target != target_blank);
        let mut clear_active_after_reload = false;
        if self.tabs.is_empty() {
            let fallback = WorkspaceTab {
                id: Id::new(),
                target: TabTarget::Home,
            };
            self.active_tab_id = Some(fallback.id.clone());
            self.tabs.push(fallback);
        } else if removed_active {
            // 被移除的是活动标签：清空活动标签，由后续 sync_active_tab_target / activate_tab 决定新目标，
            // 绝不改写其它既有标签页的 target（否则会丢失用户原标签页的页面）
            self.active_tab_id = None;
            clear_active_after_reload = true;
        }

        self.reload_sidebar();
        // reload_sidebar 在活动标签缺失时会回填首个标签，这里恢复为空以让调用方正确激活/新建目标标签
        if clear_active_after_reload {
            self.active_tab_id = None;
        }
        if self.active_page_id.as_ref() == Some(&blank_id) {
            // 被销毁空白页仍是当前视图：同步清空视图缓冲并置空 active_page_id，
            // 防止后续 flush_edits_to_store 把空白标题/内容写到别的页面上
            self.active_page_id = None;
            self.title_edit = TextEdit::new("");
            self.active_blocks.clear();
            self.block_edits.clear();
            self.image_path_edits.clear();
            self.table_cell_edits.clear();
            self.focused_block_id = None;
            self.active_backlinks.clear();
        }
    }

    pub fn select_page(&mut self, page_id: &Id) {
        self.cleanup_ephemeral_blank_page(Some(page_id));
        self.load_page_view(page_id);
        self.sync_active_tab_target(TabTarget::Page(page_id.clone()), true);
    }

    /// 侧边栏点击页面：若该页面已在某个标签页打开则直接切换过去；否则新建标签页打开，不替换当前标签页
    pub fn open_page_from_sidebar(&mut self, page_id: &Id) {
        self.cleanup_ephemeral_blank_page(Some(page_id));
        if let Some(existing_tid) = self
            .tabs
            .iter()
            .find(|t| t.target == TabTarget::Page(page_id.clone()))
            .map(|t| t.id.clone())
        {
            self.mobile_drawer_open = false;
            self.activate_tab(&existing_tid);
        } else {
            self.mobile_drawer_open = false;
            self.open_in_new_tab(TabTarget::Page(page_id.clone()));
        }
    }

    /// 侧边栏点击视图（主页 / Runotion AI）：已有同视图标签则切回，否则新建标签页
    pub fn open_view_from_sidebar(&mut self, view: NavView) {
        self.cleanup_ephemeral_blank_page(None);
        let target = match view {
            NavView::Home => TabTarget::Home,
            NavView::AiHome => TabTarget::AiHome,
            NavView::Page => {
                if let Some(pid) = self.active_page_id.clone() {
                    self.open_page_from_sidebar(&pid);
                    return;
                }
                TabTarget::Home
            }
        };
        self.mobile_drawer_open = false;
        if let Some(existing_tid) = self
            .tabs
            .iter()
            .find(|t| t.target == target)
            .map(|t| t.id.clone())
        {
            self.activate_tab(&existing_tid);
        } else {
            self.open_in_new_tab(target);
        }
    }

    /// 打开统一「设置」弹窗并定位到指定分栏
    pub fn open_settings(&mut self, tab: SettingsTab) {
        self.mobile_drawer_open = false;
        self.settings_tab = tab;
        if tab == SettingsTab::Ai {
            self.ai_settings = AiSettingsDraft::from_route(&self.ai.route, self.ai.allow_writes);
            self.ai_key_revealed = false;
        } else if tab == SettingsTab::Sync {
            self.sync_token_edit = TextEdit::new("");
            self.sync_token_revealed = false;
            self.sync_pending_count = self
                .store
                .list_pending_sync_ops(500)
                .map_or(0, |v| v.len());
        }
        self.settings_open = true;
    }

    /// 切换当前激活标签页至指定视图（Home / AiHome）并记录历史栈
    pub fn navigate_to_view(&mut self, view: NavView) {
        self.cleanup_ephemeral_blank_page(None);
        self.nav_view = view;
        self.mobile_drawer_open = false;
        let target = match view {
            NavView::Home => TabTarget::Home,
            NavView::AiHome => TabTarget::AiHome,
            NavView::Page => self
                .active_page_id
                .clone()
                .map(TabTarget::Page)
                .unwrap_or(TabTarget::Home),
        };
        self.sync_active_tab_target(target, true);
    }

    fn sync_active_tab_target(&mut self, target: TabTarget, record_history: bool) {
        if let Some(aid) = &self.active_tab_id
            && let Some(tab) = self.tabs.iter_mut().find(|t| &t.id == aid)
        {
            tab.target = target.clone();
        } else {
            let tab = WorkspaceTab {
                id: Id::new(),
                target: target.clone(),
            };
            self.active_tab_id = Some(tab.id.clone());
            self.tabs.push(tab);
        }
        if record_history {
            let cur_same = self.nav_history.get(self.nav_history_idx) == Some(&target);
            if !cur_same {
                if !self.nav_history.is_empty() && self.nav_history_idx + 1 < self.nav_history.len()
                {
                    self.nav_history.truncate(self.nav_history_idx + 1);
                }
                self.nav_history.push(target);
                if self.nav_history.len() > 40 {
                    self.nav_history.remove(0);
                }
                self.nav_history_idx = self.nav_history.len().saturating_sub(1);
            }
        }
    }

    pub(super) fn apply_tab_target(&mut self, target: TabTarget, record_history: bool) {
        self.flush_edits_to_store();
        // 目标页面已被删除/回收站时回退到主页，避免把悬空的 Page 目标写进标签与导航历史
        let target = match target {
            TabTarget::Page(pid) if self.pages.iter().any(|p| p.id == pid) => {
                self.load_page_view(&pid);
                TabTarget::Page(pid)
            }
            TabTarget::Page(_) => {
                self.active_page_id = None;
                self.title_edit = TextEdit::new("");
                self.active_blocks.clear();
                self.block_edits.clear();
                self.image_path_edits.clear();
                self.table_cell_edits.clear();
                self.focused_block_id = None;
                self.active_backlinks.clear();
                self.nav_view = NavView::Home;
                TabTarget::Home
            }
            TabTarget::Home => {
                self.nav_view = NavView::Home;
                TabTarget::Home
            }
            TabTarget::AiHome => {
                self.nav_view = NavView::AiHome;
                TabTarget::AiHome
            }
        };
        self.sync_active_tab_target(target, record_history);
    }

    /// 在新标签页中打开指定目标（页面 / 主页 / AI）并立即激活
    pub fn open_in_new_tab(&mut self, target: TabTarget) {
        let keep = match &target {
            TabTarget::Page(pid) => Some(pid),
            _ => None,
        };
        self.cleanup_ephemeral_blank_page(keep);
        let tab = WorkspaceTab {
            id: Id::new(),
            target: target.clone(),
        };
        let new_id = tab.id.clone();
        self.tabs.push(tab);
        self.active_tab_id = Some(new_id);
        self.apply_tab_target(target, true);
    }

    /// 点击 `+` 或 `Ctrl+T` 打开一个全新空白标签页（进入主页方便选页或新建）
    pub fn open_blank_new_tab(&mut self) {
        self.open_in_new_tab(TabTarget::Home);
    }

    /// 切换到已打开的指定标签页
    pub fn activate_tab(&mut self, tab_id: &Id) {
        let Some(target) = self
            .tabs
            .iter()
            .find(|t| &t.id == tab_id)
            .map(|t| t.target.clone())
        else {
            return;
        };
        if self.active_tab_id.as_ref() == Some(tab_id) {
            return;
        }
        let keep = match &target {
            TabTarget::Page(pid) => Some(pid),
            _ => None,
        };
        self.cleanup_ephemeral_blank_page(keep);
        if self.tabs.iter().any(|t| &t.id == tab_id) {
            self.active_tab_id = Some(tab_id.clone());
        }
        self.apply_tab_target(target, true);
    }

    /// 关闭指定标签页（至少保留 1 个标签页）
    pub fn close_tab(&mut self, tab_id: &Id) {
        let closing_target = self
            .tabs
            .iter()
            .find(|t| &t.id == tab_id)
            .map(|t| t.target.clone());
        if let Some(TabTarget::Page(pid)) = &closing_target
            && self.ephemeral_blank_page_id.as_ref() == Some(pid)
        {
            let was_active = self.active_tab_id.as_ref() == Some(tab_id);
            let closing_pos = self.tabs.iter().position(|t| &t.id == tab_id).unwrap_or(0);
            self.cleanup_ephemeral_blank_page(None);
            // cleanup 仅会在空白页仍未被编辑时移除标签；若页面已转正则继续走普通关闭流程
            if !self.tabs.iter().any(|t| &t.id == tab_id) {
                if was_active {
                    let next = self
                        .active_tab_id
                        .clone()
                        .and_then(|aid| self.tabs.iter().find(|t| t.id == aid).cloned())
                        .or_else(|| {
                            let idx = closing_pos.min(self.tabs.len().saturating_sub(1));
                            self.tabs.get(idx).cloned()
                        });
                    if let Some(tab) = next {
                        self.active_tab_id = Some(tab.id);
                        self.apply_tab_target(tab.target, false);
                    }
                }
                return;
            }
        }
        let Some(pos) = self.tabs.iter().position(|t| &t.id == tab_id) else {
            return;
        };
        if self.tabs.len() <= 1 {
            // 仅剩 1 个标签页时回到个人主页
            if let Some(only) = self.tabs.first_mut() {
                only.target = TabTarget::Home;
            }
            self.nav_view = NavView::Home;
            return;
        }
        let closing_active = self.active_tab_id.as_ref() == Some(tab_id);
        self.tabs.remove(pos);
        if closing_active {
            let next_idx = pos.min(self.tabs.len() - 1);
            if let Some(next_tab) = self.tabs.get(next_idx).cloned() {
                self.active_tab_id = Some(next_tab.id);
                self.apply_tab_target(next_tab.target, false);
            }
        }
    }

    pub fn can_go_back(&self) -> bool {
        self.nav_history_idx > 0
    }

    pub fn can_go_forward(&self) -> bool {
        self.nav_history_idx + 1 < self.nav_history.len()
    }

    pub fn nav_back(&mut self) {
        if !self.can_go_back() {
            return;
        }
        self.cleanup_ephemeral_blank_page(None);
        if self.nav_history_idx > 0 {
            self.nav_history_idx -= 1;
        }
        if let Some(target) = self.nav_history.get(self.nav_history_idx).cloned() {
            self.apply_tab_target(target, false);
        }
    }

    pub fn nav_forward(&mut self) {
        if !self.can_go_forward() {
            return;
        }
        self.cleanup_ephemeral_blank_page(None);
        if self.nav_history_idx + 1 < self.nav_history.len() {
            self.nav_history_idx += 1;
        }
        if let Some(target) = self.nav_history.get(self.nav_history_idx).cloned() {
            self.apply_tab_target(target, false);
        }
    }

    /// 自定义侧边栏：新增一个板块并持久化
    pub fn add_sidebar_section(&mut self) {
        let title = self.new_section_name.text.trim().to_string();
        let final_title = if title.is_empty() {
            format!("自定义板块 {}", self.sidebar_prefs.custom_sections.len() + 1)
        } else {
            title
        };
        let id = Id::new().as_str().to_string();
        self.new_section_name = TextEdit::new("");
        self.update_sidebar_prefs(|p| {
            p.custom_sections.push(CustomSidebarSection {
                id,
                title: final_title.clone(),
                collapsed: false,
                page_ids: Vec::new(),
            });
        });
        self.status_toast = Some(format!("已添加板块「{final_title}」"));
    }

    pub fn delete_sidebar_section(&mut self, section_id: &str) {
        let sid = section_id.to_string();
        self.update_sidebar_prefs(|p| {
            p.custom_sections.retain(|s| s.id != sid);
        });
        self.status_toast = Some("已删除自定义板块".to_string());
    }

    pub fn toggle_sidebar_section_collapse(&mut self, section_id: &str) {
        let sid = section_id.to_string();
        self.update_sidebar_prefs(|p| {
            if let Some(sec) = p.custom_sections.iter_mut().find(|s| s.id == sid) {
                sec.collapsed = !sec.collapsed;
            }
        });
    }

    pub fn toggle_page_in_section(&mut self, section_id: &str, page_id: &Id) {
        let sid = section_id.to_string();
        let pid_str = page_id.as_str().to_string();
        let mut added = false;
        self.update_sidebar_prefs(|p| {
            if let Some(sec) = p.custom_sections.iter_mut().find(|s| s.id == sid) {
                if let Some(pos) = sec.page_ids.iter().position(|x| x == &pid_str) {
                    sec.page_ids.remove(pos);
                } else {
                    sec.page_ids.push(pid_str.clone());
                    added = true;
                }
            }
        });
        self.status_toast = Some(if added {
            "已将页面添加到板块".to_string()
        } else {
            "已将页面移出板块".to_string()
        });
    }

}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn blank_cleanup_does_not_clear_first_page_title() {
        let mut st = AppState::new_in_memory().unwrap();
        let first_id = st.pages[0].id.clone();
        st.select_page(&first_id);
        st.title_edit = TextEdit::new("必须保留的标题");
        st.flush_edits_to_store();
        let orig_tabs = st.tabs.len();

        st.create_new_page(None);
        let blank = st.active_page_id.clone().unwrap();
        assert_eq!(st.ephemeral_blank_page_id.as_ref(), Some(&blank));
        assert_eq!(st.tabs.len(), orig_tabs + 1);

        // 打开空白新建页后按 Ctrl+T / 点 + 触发 open_in_new_tab(Home)
        st.open_in_new_tab(TabTarget::Home);
        st.flush_edits_to_store();
        assert_eq!(
            st.store.get_page(&first_id).unwrap().title,
            "必须保留的标题"
        );
        assert!(st.pages.iter().any(|p| p.id == first_id));
        assert!(!st.pages.iter().any(|p| p.id == blank));
        assert!(
            st.tabs
                .iter()
                .any(|t| t.target == TabTarget::Page(first_id.clone()))
        );
        assert_eq!(st.tabs.len(), orig_tabs + 1);
    }

    #[test]
    fn sidebar_open_after_blank_keeps_original_tab_page() {
        let mut st = AppState::new_in_memory().unwrap();
        let first_id = st.pages[0].id.clone();
        st.select_page(&first_id);
        st.title_edit = TextEdit::new("第一页标题");
        st.flush_edits_to_store();
        let orig_tabs = st.tabs.len();

        st.create_new_page(None);
        let blank = st.active_page_id.clone().unwrap();
        assert_eq!(st.tabs.len(), orig_tabs + 1);

        st.open_page_from_sidebar(&first_id);
        assert!(!st.pages.iter().any(|p| p.id == blank));
        assert_eq!(st.active_page_id.as_ref(), Some(&first_id));
        assert_eq!(st.title_edit.text, "第一页标题");
        assert_eq!(st.tabs.len(), orig_tabs);
        let active_tab = st
            .tabs
            .iter()
            .find(|t| Some(&t.id) == st.active_tab_id.as_ref())
            .unwrap();
        assert_eq!(active_tab.target, TabTarget::Page(first_id));
    }

    #[test]
    fn blank_detection_is_conservative_on_read_failure() {
        assert!(stored_blocks_are_blank(&[]));
        let busy: runotion_core::CoreResult<Vec<Block>> =
            Err(runotion_core::CoreError::Conflict("busy".into()));
        assert!(!stored_blocks_are_blank_result(busy));
        let non_empty = vec![Block {
            id: Id::new(),
            page_id: Id::new(),
            parent_block_id: None,
            kind: runotion_core::BlockKind::Paragraph,
            content: runotion_core::RichText::from_plain("有内容"),
            position: "a".into(),
            created_at: 0,
            updated_at: 0,
            hlc: String::new(),
        }];
        assert!(!stored_blocks_are_blank_result(Ok(non_empty)));
    }
}
