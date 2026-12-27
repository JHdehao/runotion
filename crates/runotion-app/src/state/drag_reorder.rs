//! 编辑器块拖拽排序 & 侧边栏页面树拖拽重排状态机

use super::AppState;
use crate::i18n::Locale;
use runotion_core::editor_ops::{DropPlacement, compute_reorder_block};
use runotion_core::{Id, Page, Store, TxSource, position};

/// 跨元素传递的块拖拽载荷
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockDragPayload {
    pub block_id: Id,
}

/// 当前悬停的拖拽落点（用于绘制 2.5px 主题蓝线指示器）
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockDropTarget {
    pub target_block_id: Id,
    pub placement: DropPlacement,
}

/// 侧边栏页面树拖拽载荷
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageDragPayload {
    pub page_id: Id,
}

/// 侧边栏页面拖拽落点（目标上方、嵌入成为子页面、目标下方）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageDropZone {
    Before,
    Inside,
    After,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageDropTarget {
    pub target_page_id: Id,
    pub zone: PageDropZone,
}

impl AppState {
    pub fn begin_page_drag(&mut self, page_id: &Id) {
        self.dragging_page_id = Some(page_id.clone());
        self.page_drop_target = None;
        self.page_menu = None;
    }

    pub fn update_page_drag_hover(&mut self, target_id: &Id, zone: PageDropZone) {
        if self.dragging_page_id.as_ref() == Some(target_id) {
            return;
        }
        self.page_drop_target = Some(PageDropTarget {
            target_page_id: target_id.clone(),
            zone,
        });
    }

    pub fn clear_page_drag_hover(&mut self, target_id: &Id) {
        if self
            .page_drop_target
            .as_ref()
            .is_some_and(|t| &t.target_page_id == target_id)
        {
            self.page_drop_target = None;
        }
    }

    pub fn end_page_drag(&mut self) {
        self.dragging_page_id = None;
        self.page_drop_target = None;
    }

    /// 放下侧栏页面：支持同级/跨级排序（Before / After）或拖入成为子页面（Inside），严格防止循环嵌套
    pub fn reorder_or_nest_page(
        &mut self,
        dragged_id: &Id,
        target_id: &Id,
        zone: PageDropZone,
    ) -> bool {
        self.dragging_page_id = None;
        self.page_drop_target = None;
        if dragged_id == target_id || self.is_self_or_descendant(dragged_id, target_id) {
            return false;
        }
        let Some(target_page) = self.pages.iter().find(|p| &p.id == target_id).cloned() else {
            return false;
        };

        let (new_parent, new_pos) = match zone {
            PageDropZone::Inside => {
                let mut kids: Vec<&Page> = self
                    .pages
                    .iter()
                    .filter(|p| p.parent_id.as_ref() == Some(target_id) && &p.id != dragged_id)
                    .collect();
                kids.sort_by(|a, b| a.position.cmp(&b.position).then_with(|| a.id.cmp(&b.id)));
                let last_pos = kids.last().map(|p| p.position.as_str());
                let pos = match last_pos {
                    Some(lp) => position::after(lp),
                    None => position::first(),
                };
                self.expanded_pages.insert(target_id.clone());
                (Some(target_id.clone()), pos)
            }
            PageDropZone::Before | PageDropZone::After => {
                let parent = target_page.parent_id.clone();
                let mut siblings: Vec<&Page> = self
                    .pages
                    .iter()
                    .filter(|p| p.parent_id == parent && &p.id != dragged_id)
                    .collect();
                siblings.sort_by(|a, b| a.position.cmp(&b.position).then_with(|| a.id.cmp(&b.id)));
                let Some(t_idx) = siblings.iter().position(|p| &p.id == target_id) else {
                    return false;
                };
                let pos = if zone == PageDropZone::Before {
                    let prev = if t_idx > 0 {
                        Some(siblings[t_idx - 1].position.as_str())
                    } else {
                        None
                    };
                    position::between(prev, Some(siblings[t_idx].position.as_str()))
                } else {
                    let next = siblings.get(t_idx + 1).map(|p| p.position.as_str());
                    position::between(Some(siblings[t_idx].position.as_str()), next)
                };
                (parent, pos)
            }
        };

        if self
            .store
            .move_page(dragged_id, new_parent.as_ref(), new_pos)
            .is_ok()
        {
            self.reload_sidebar();
            self.status_toast = Some(match (zone, self.locale) {
                (PageDropZone::Inside, Locale::ZhCn) => "已移入子页面".to_string(),
                (PageDropZone::Inside, Locale::EnUs) => "Moved inside page".to_string(),
                (_, Locale::ZhCn) => "已调整页面顺序".to_string(),
                (_, Locale::EnUs) => "Page reordered".to_string(),
            });
            return true;
        }
        false
    }

    pub fn begin_block_drag(&mut self, block_id: &Id) {
        self.dragging_block_id = Some(block_id.clone());
        self.drag_drop_target = None;
        self.block_menu_id = None;
        self.slash_menu = None;
    }

    pub fn update_block_drag_hover(&mut self, target_id: &Id, placement: DropPlacement) {
        if self.dragging_block_id.as_ref() == Some(target_id) {
            return;
        }
        self.drag_drop_target = Some(BlockDropTarget {
            target_block_id: target_id.clone(),
            placement,
        });
    }

    pub fn clear_block_drag_hover(&mut self, target_id: &Id) {
        if self
            .drag_drop_target
            .as_ref()
            .is_some_and(|t| &t.target_block_id == target_id)
        {
            self.drag_drop_target = None;
        }
    }

    pub fn end_block_drag(&mut self) {
        self.dragging_block_id = None;
        self.drag_drop_target = None;
    }

    /// 放下块后执行分数排序重排、写回 SQLite 并记录单步可撤销事务
    pub fn reorder_block_by_drop(
        &mut self,
        dragged_id: &Id,
        target_id: &Id,
        placement: DropPlacement,
    ) -> bool {
        self.dragging_block_id = None;
        self.drag_drop_target = None;
        self.flush_edits_to_store();

        let Some(page_id) = self.active_page_id.clone() else {
            return false;
        };
        let Some((new_parent, new_pos)) =
            compute_reorder_block(&self.active_blocks, dragged_id, target_id, placement)
        else {
            return false;
        };

        let before = self.active_blocks.clone();
        let Some(idx) = self
            .active_blocks
            .iter()
            .position(|b| &b.id == dragged_id)
        else {
            return false;
        };
        let mut updated = self.active_blocks[idx].clone();
        updated.parent_block_id = new_parent;
        updated.position = new_pos;
        updated.updated_at = runotion_core::now_ms();
        if let Ok(hlc) = self.store.next_hlc() {
            updated.hlc = hlc;
        }
        // 仅当存储写入成功后再更新内存视图；失败时保持原顺序并提示，避免 UI / DB 分叉
        if self.store.upsert_block(&updated).is_err() {
            self.active_blocks = before;
            self.status_toast = Some(match self.locale {
                Locale::ZhCn => "拖拽排序失败，已恢复原顺序".to_string(),
                Locale::EnUs => "Reorder failed; order restored".to_string(),
            });
            return false;
        }
        self.active_blocks[idx] = updated;
        if let Ok(blocks) = self.store.list_blocks(&page_id) {
            self.active_blocks = blocks;
        }
        self.push_blocks_tx("拖拽排序块", &before, &self.active_blocks, TxSource::User);
        true
    }
}
