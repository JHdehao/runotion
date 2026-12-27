//! Phase 3：Notion 多视图数据库引擎与 Row Peek 侧边编辑状态
//!
//! 按职责拆分：`views` 视图/筛选/排序/看板，`rows` 属性/行/日历/CSV，`peek` 行 Peek 编辑态。

mod peek;
mod rows;
mod views;

pub(crate) use rows::property_type_label;

/// 看板卡片跨列拖拽载荷
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DbCardDragPayload {
    pub database_id: Id,
    pub row_id: Id,
}

/// 看板合成泳道键（未分类/全部等）统一视为「清空分组属性」而非字面量选项值
pub(super) fn is_ungrouped_group_key(group_key: &str) -> bool {
    group_key.is_empty()
        || group_key == "未分类"
        || group_key == "未分组"
        || group_key == "全部"
        || group_key == "No Status"
}

use super::{AppState, PeekMode, RowPeekState};
use runotion_core::Id;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
