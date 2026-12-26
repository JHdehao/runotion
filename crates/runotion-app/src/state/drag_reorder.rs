//! 编辑器块拖拽排序状态机：配合 Rune `drag_payload` / `on_payload_hover` / `on_payload_drop_as` 实现 Notion 同款手感

use super::AppState;
use runotion_core::editor_ops::{DropPlacement, compute_reorder_block};
use runotion_core::{Id, Store, TxSource};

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

impl AppState {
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
        if let Some(b) = self.active_blocks.iter_mut().find(|b| &b.id == dragged_id) {
            b.parent_block_id = new_parent;
            b.position = new_pos;
            let updated = b.clone();
            if self.store.upsert_block(&updated).is_ok() {
                self.active_blocks = self.store.list_blocks(&page_id).unwrap_or_default();
                self.push_blocks_tx("拖拽排序块", &before, &self.active_blocks, TxSource::User);
                return true;
            }
        }
        false
    }
}
