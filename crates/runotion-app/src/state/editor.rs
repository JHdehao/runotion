//! 页面视图加载、保存刷新与页面级操作（从 `state/mod.rs` 拆出）

use super::*;

impl AppState {
    /// 从存储重载页面视图（不回写编辑缓冲，供 AI 改库 / Undo 之后刷新，避免旧缓冲覆盖新内容）
    pub fn load_page_view(&mut self, page_id: &Id) {
        self.backlink_index = None;
        self.active_page_id = Some(page_id.clone());
        if self.ephemeral_blank_page_id.as_ref() != Some(page_id) {
            self.record_recent_page(page_id);
        }
        self.nav_view = NavView::Page;
        self.mobile_drawer_open = false;
        self.hovered_block_id = None;
        self.dragging_block_id = None;
        self.drag_drop_target = None;
        self.wikilink_menu = None;
        self.slash_menu = None;
        self.block_menu_id = None;
        self.style_popover_open = false;
        self.inline_ai = None;
        self.db_add_prop_open = false;
        self.row_peek = None;

        // 先清空上一页残留编辑状态，再按目标页读取，避免读失败时把旧标题/旧块写回新页
        self.title_edit = TextEdit::new("");
        self.active_blocks.clear();
        self.block_edits.clear();
        self.image_path_edits.clear();
        self.table_cell_edits.clear();
        self.focused_block_id = None;

        let page = match self.store.get_page(page_id) {
            Ok(page) => page,
            Err(e) => {
                // 回退到侧栏缓存标题（若有），保证 flush 不会把空标题写到该页
                self.title_edit = TextEdit::new(
                    self.pages
                        .iter()
                        .find(|p| &p.id == page_id)
                        .map(|p| p.title.as_str())
                        .unwrap_or(""),
                );
                self.status_toast = Some(match self.locale {
                    Locale::ZhCn => format!("加载页面失败：{e}"),
                    Locale::EnUs => format!("Failed to load page: {e}"),
                });
                return;
            }
        };
        self.title_edit = TextEdit::new(&page.title);
        let is_database = page.kind == PageKind::Database;
        if is_database {
            self.active_blocks.clear();
            self.block_edits.clear();
            self.focused_block_id = None;
            self.inline_db_queries.clear();
            self.db_table_row_limit = 100;
            self.db_search = TextEdit::new("");
            self.db_filter_status = None;
            self.db_sort_asc = None;
            self.db_views = self.store.list_db_views(page_id).unwrap_or_default();
            self.active_db_view_id = self.db_views.first().map(|v| v.id.clone());
            self.sync_db_toolbar_from_active_view();
            self.reload_active_database();
            return;
        }
        self.db_views.clear();
        self.active_db_view_id = None;
        self.db_query = None;

        let mut blocks = match self.store.list_blocks(page_id) {
            Ok(blocks) => blocks,
            Err(e) => {
                // 读失败不能当成空页去创建占位段落，否则恢复后页面会凭空多一个块
                self.status_toast = Some(match self.locale {
                    Locale::ZhCn => format!("加载页面块失败：{e}"),
                    Locale::EnUs => format!("Failed to load page blocks: {e}"),
                });
                return;
            }
        };
        if blocks.is_empty() {
            match self.store.create_block(
                page_id,
                None,
                None,
                BlockKind::Paragraph,
                RichText::empty(),
            ) {
                Ok(b) => blocks.push(b),
                Err(e) => {
                    self.status_toast = Some(match self.locale {
                        Locale::ZhCn => format!("初始化页面块失败：{e}"),
                        Locale::EnUs => format!("Failed to initialize page block: {e}"),
                    });
                    return;
                }
            }
        }
        self.block_edits.clear();
        self.image_path_edits.clear();
        self.table_cell_edits.clear();
        for b in &blocks {
            match &b.kind {
                BlockKind::SimpleTable { rows, .. } => {
                    for (r_idx, r) in rows.iter().enumerate() {
                        for (c_idx, cell) in r.iter().enumerate() {
                            let mut te = TextEdit::new(cell);
                            te.set_single_line(true);
                            self.table_cell_edits
                                .insert((b.id.clone(), r_idx, c_idx), te);
                        }
                    }
                    let mut edit = TextEdit::new("");
                    edit.set_single_line(true);
                    self.block_edits.insert(b.id.clone(), edit);
                }
                BlockKind::Math { expression } => {
                    let mut edit = TextEdit::new(expression);
                    edit.set_single_line(false);
                    self.block_edits.insert(b.id.clone(), edit);
                }
                BlockKind::Mermaid { source } => {
                    let mut edit = TextEdit::new(source);
                    edit.set_single_line(false);
                    self.block_edits.insert(b.id.clone(), edit);
                }
                BlockKind::Image { caption, .. } => {
                    let mut edit = TextEdit::new(caption);
                    edit.set_single_line(true);
                    self.block_edits.insert(b.id.clone(), edit);
                }
                _ => {
                    let mut edit = TextEdit::new(b.content.plain_text());
                    edit.set_single_line(false);
                    self.block_edits.insert(b.id.clone(), edit);
                }
            }
        }
        self.focused_block_id = blocks.first().map(|b| b.id.clone());
        self.active_blocks = blocks;
        self.rebuild_inline_db_cache();
        self.preload_active_page_images();
        self.refresh_active_backlinks();
    }

    /// 把所有脏 `TextEdit` 同步写回内存 `Block` 和 SQLite（并检测行首 Markdown 瞬转与 `/` 斜杠菜单）
    pub fn flush_edits_to_store(&mut self) {
        let Some(page_id) = self.active_page_id.clone() else {
            return;
        };

        // 1. 标题同步
        let new_title = self.title_edit.text.clone();
        let mut title_changed = false;
        if let Some(cur) = self.pages.iter().find(|p| p.id == page_id)
            && cur.title != new_title
        {
            match self.store.update_page(
                &page_id,
                UpdatePagePatch {
                    title: Some(new_title),
                    ..Default::default()
                },
            ) {
                Ok(updated) => {
                    if let Some(slot) = self.pages.iter_mut().find(|p| p.id == page_id) {
                        *slot = updated.clone();
                    }
                    if let Some(slot) = self.favorites.iter_mut().find(|p| p.id == page_id) {
                        *slot = updated;
                    }
                    title_changed = true;
                }
                Err(e) => {
                    self.status_toast = Some(match self.locale {
                        Locale::ZhCn => format!("保存标题失败：{e}"),
                        Locale::EnUs => format!("Failed to save title: {e}"),
                    });
                }
            }
        }

        // 2. 块正文同步 + Markdown 行首瞬转 + `/` 与 `[[` 触发检测
        // (修改前快照, 修改后快照)：写入失败时回滚内存块，让下次 flush 能再次检测到差异并重试
        let mut changed_blocks: Vec<(Block, Block)> = Vec::new();
        let mut newly_opened_slash: Option<SlashMenuState> = None;
        let mut close_slash = false;
        let mut newly_opened_wiki: Option<wikilinks::WikiLinkMenuState> = None;
        let mut close_wiki = false;

        for block in &mut self.active_blocks {
            let prev_snapshot = block.clone();
            if let BlockKind::SimpleTable { ref mut rows, .. } = block.kind {
                let mut table_dirty = false;
                for (r_idx, r) in rows.iter_mut().enumerate() {
                    // 外部/同步产生的参差表格：用户在可视多余列中输入时按需扩展该行，避免编辑被静默丢弃
                    let grow_to = self
                        .table_cell_edits
                        .iter()
                        .filter(|((bid, rr, cc), te)| {
                            bid == &block.id && *rr == r_idx && *cc >= r.len() && !te.text.is_empty()
                        })
                        .map(|((_, _, cc), _)| cc + 1)
                        .max();
                    if let Some(new_len) = grow_to {
                        r.resize(new_len, String::new());
                        table_dirty = true;
                    }
                    for (c_idx, cell) in r.iter_mut().enumerate() {
                        if let Some(te) = self.table_cell_edits.get(&(block.id.clone(), r_idx, c_idx))
                            && te.text != *cell
                        {
                            *cell = te.text.clone();
                            table_dirty = true;
                        }
                    }
                }
                if table_dirty {
                    block.updated_at = now_ms();
                    changed_blocks.push((prev_snapshot, block.clone()));
                }
                continue;
            }
            let Some(edit) = self.block_edits.get_mut(&block.id) else {
                continue;
            };
            if edit.focused {
                self.focused_block_id = Some(block.id.clone());
            }
            if let BlockKind::File { .. } | BlockKind::ColumnList | BlockKind::Column { .. } =
                block.kind
            {
                continue;
            }
            if let BlockKind::Image {
                ref mut caption, ..
            } = block.kind
            {
                if *caption != edit.text {
                    *caption = edit.text.clone();
                    changed_blocks.push((prev_snapshot, block.clone()));
                }
                continue;
            }
            if let BlockKind::Math {
                ref mut expression,
            } = block.kind
            {
                if *expression != edit.text {
                    *expression = edit.text.clone();
                    block.content = RichText::from_plain(&edit.text);
                    block.updated_at = now_ms();
                    changed_blocks.push((prev_snapshot, block.clone()));
                }
                continue;
            }
            if let BlockKind::Mermaid { ref mut source } = block.kind {
                if *source != edit.text {
                    *source = edit.text.clone();
                    block.content = RichText::from_plain(&edit.text);
                    block.updated_at = now_ms();
                    changed_blocks.push((prev_snapshot, block.clone()));
                }
                continue;
            }
            let current_text = edit.text.clone();
            let old_text = block.content.plain_text();
            if current_text == old_text {
                continue;
            }

            // 检测 `[[` 双向链接自动补全
            if let Some(query) = wikilinks::detect_open_wikilink_query(&current_text) {
                newly_opened_wiki = Some(wikilinks::WikiLinkMenuState {
                    block_id: block.id.clone(),
                    query: query.to_string(),
                    selected_idx: 0,
                });
            } else if self
                .wikilink_menu
                .as_ref()
                .is_some_and(|m| m.block_id == block.id)
            {
                close_wiki = true;
            }

            // 检测 `/` 斜杠菜单
            if let Some(query) = current_text.strip_prefix('/')
                && !query.contains(' ')
            {
                newly_opened_slash = Some(SlashMenuState {
                    block_id: block.id.clone(),
                    query: query.to_string(),
                    selected_idx: 0,
                });
            } else if self
                .slash_menu
                .as_ref()
                .is_some_and(|m| m.block_id == block.id)
            {
                close_slash = true;
            }

            // 段落行首 Markdown 瞬转
            if matches!(block.kind, BlockKind::Paragraph)
                && let Some((new_kind, rest)) = detect_markdown_shortcut(&current_text)
            {
                let mut prev = block.clone();
                block.kind = new_kind;
                block.content = RichText::from_plain(&rest);
                // 写入失败回滚时保留新块类型，下次 flush 依据旧正文差异重试写入新内容
                prev.kind = block.kind.clone();
                let mut next_edit = TextEdit::new(&rest);
                next_edit.focused = true;
                next_edit.set_caret(rest.len());
                *edit = next_edit;
                block.updated_at = now_ms();
                changed_blocks.push((prev, block.clone()));
                continue;
            }

            let prev = block.clone();
            block.content = RichText::from_plain(&current_text);
            block.updated_at = now_ms();
            changed_blocks.push((prev, block.clone()));
        }

        // 斜杠菜单与双向链接菜单互斥（如 `/[[` 同时命中时优先 wikilink，避免斜杠菜单常显却不可导航）
        if newly_opened_wiki.is_some() {
            newly_opened_slash = None;
            close_slash = true;
        }
        if let Some(menu) = newly_opened_slash {
            self.slash_menu = Some(menu);
        } else if close_slash {
            self.slash_menu = None;
        }
        if let Some(wmenu) = newly_opened_wiki {
            self.wikilink_menu = Some(wmenu);
        } else if close_wiki {
            self.wikilink_menu = None;
        }

        let had_changes = !changed_blocks.is_empty();
        let mut any_saved = false;
        let mut save_error: Option<String> = None;
        for (prev, b) in changed_blocks {
            match self.store.upsert_block(&b) {
                Ok(_) => any_saved = true,
                Err(e) => {
                    // 回滚内存块到修改前状态，保留编辑缓冲使下一次 flush 能再次检测并重试写入
                    if let Some(slot) = self.active_blocks.iter_mut().find(|cur| cur.id == b.id) {
                        *slot = prev.clone();
                    }
                    if save_error.is_none() {
                        save_error = Some(e.to_string());
                    }
                }
            }
        }
        if let Some(err) = save_error {
            self.status_toast = Some(match self.locale {
                Locale::ZhCn => format!("保存内容失败（将自动重试）：{err}"),
                Locale::EnUs => format!("Failed to save changes (will retry): {err}"),
            });
        }
        if title_changed {
            self.backlink_index = None;
            self.refresh_active_backlinks();
        }
        if had_changes && any_saved {
            self.refresh_active_backlinks();
        }
        self.promote_ephemeral_if_edited();
    }

    pub fn create_new_page(&mut self, parent_id: Option<Id>) {
        self.flush_edits_to_store();
        // 若已有同父级且未写入任何内容的空白新建页，直接复用聚焦，不重复堆叠空页/空标签
        if let Some(existing_blank) = self.ephemeral_blank_page_id.clone()
            && self.is_page_unedited_blank(&existing_blank)
        {
            let same_parent = self
                .pages
                .iter()
                .find(|p| p.id == existing_blank)
                .is_some_and(|p| p.parent_id == parent_id);
            if same_parent {
                self.load_page_view(&existing_blank);
                self.title_edit.focused = true;
                return;
            }
            self.cleanup_ephemeral_blank_page(None);
        }

        if let Some(pid) = &parent_id {
            self.expanded_pages.insert(pid.clone());
        }
        if let Ok(page) = self.store.create_page(CreatePageInput {
            parent_id,
            kind: PageKind::Page,
            title: String::new(),
            icon: None,
            cover: None,
            style: PageStyle::default(),
            after_id: None,
        }) {
            self.ephemeral_blank_page_id = Some(page.id.clone());
            self.reload_sidebar();
            let active_is_home = self.active_tab_id.as_ref().is_some_and(|aid| {
                self.tabs
                    .iter()
                    .any(|t| &t.id == aid && t.target == TabTarget::Home)
            });
            if active_is_home {
                self.select_page(&page.id);
            } else {
                self.open_in_new_tab(TabTarget::Page(page.id.clone()));
            }
            self.title_edit.focused = true;
        }
    }

    pub fn toggle_favorite_active(&mut self) {
        let Some(page) = self.active_page().cloned() else {
            return;
        };
        if self
            .store
            .update_page(
                &page.id,
                UpdatePagePatch {
                    is_favorite: Some(!page.is_favorite),
                    ..Default::default()
                },
            )
            .is_ok()
        {
            self.reload_sidebar();
            self.promote_ephemeral_if_edited();
        }
    }

    pub fn update_active_style(&mut self, mutate: impl FnOnce(&mut PageStyle)) {
        let Some(page) = self.active_page().cloned() else {
            return;
        };
        let mut style = page.style;
        mutate(&mut style);
        if self
            .store
            .update_page(
                &page.id,
                UpdatePagePatch {
                    style: Some(style),
                    ..Default::default()
                },
            )
            .is_ok()
        {
            self.reload_sidebar();
        }
    }

    pub fn set_active_icon(&mut self, icon: Option<String>) {
        let Some(id) = self.active_page_id.clone() else {
            return;
        };
        if self
            .store
            .update_page(
                &id,
                UpdatePagePatch {
                    icon: Some(icon),
                    ..Default::default()
                },
            )
            .is_ok()
        {
            self.reload_sidebar();
            self.promote_ephemeral_if_edited();
        }
    }

    pub fn set_active_cover(&mut self, cover: Option<PageCover>) {
        let Some(id) = self.active_page_id.clone() else {
            return;
        };
        if self
            .store
            .update_page(
                &id,
                UpdatePagePatch {
                    cover: Some(cover),
                    ..Default::default()
                },
            )
            .is_ok()
        {
            self.reload_sidebar();
            self.promote_ephemeral_if_edited();
        }
    }

}
