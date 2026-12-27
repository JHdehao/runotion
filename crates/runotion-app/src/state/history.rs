//! Undo/Redo 事务历史与快照恢复（从 `state/mod.rs` 拆出）

use super::*;

impl AppState {
    /// 记录当前页块列表快照到 Undo 栈
    pub(super) fn push_blocks_tx(&self, summary: &str, before: &[Block], after: &[Block], source: TxSource) {
        if let (Ok(u), Ok(r)) = (serde_json::to_string(before), serde_json::to_string(after)) {
            let _ = self.store.record_tx(source, summary.to_string(), u, r);
        }
    }

    pub fn undo(&mut self) {
        self.flush_edits_to_store();
        match self.store.peek_tx(0) {
            Ok(Some((seq, tx))) => {
                self.apply_tx_and_refresh(
                    seq,
                    &tx.undo_payload_json,
                    true,
                    &format!("已撤销：{}", tx.summary),
                );
            }
            Ok(None) => {}
            Err(e) => self.status_toast = Some(format!("撤销失败：{e}")),
        }
    }

    pub fn redo(&mut self) {
        self.flush_edits_to_store();
        match self.store.peek_tx(1) {
            Ok(Some((seq, tx))) => {
                self.apply_tx_and_refresh(
                    seq,
                    &tx.redo_payload_json,
                    false,
                    &format!("已重做：{}", tx.summary),
                );
            }
            Ok(None) => {}
            Err(e) => self.status_toast = Some(format!("重做失败：{e}")),
        }
    }

    /// 应用撤销/重做载荷（兼容用户编辑 `Vec<Block>` 与 AI 多页原子 Changeset）并刷新视图。
    /// 仅在载荷成功应用后才翻转 `tx_journal.undone`，避免应用失败时永久消耗该条事务。
    pub(super) fn apply_tx_and_refresh(
        &mut self,
        seq: i64,
        payload: &str,
        undone_after: bool,
        toast: &str,
    ) {
        let fallback = self.active_page_id.clone();
        match runotion_agent::apply_tx_payload(self.store.as_ref(), payload, fallback.as_ref()) {
            Ok(_) => {
                let mark_result = self.store.mark_tx(seq, undone_after);
                self.refresh_from_store();
                self.status_toast = Some(match mark_result {
                    Ok(()) => toast.to_string(),
                    Err(e) => format!("事务状态更新失败：{e}"),
                });
            }
            Err(e) => self.status_toast = Some(format!("撤销失败：{e}")),
        }
    }

    /// 聚焦到当前页指定标题块（供目录大纲 TOC 与页内目录块一键跳转）
    pub fn focus_heading_block(&mut self, block_id: &Id) {
        self.flush_edits_to_store();
        self.toc_open = false;
        for (id, ed) in &mut self.block_edits {
            ed.focused = id == block_id;
        }
        self.title_edit.focused = false;
        self.focused_block_id = Some(block_id.clone());
    }

    /// 打开可视化版本历史回溯面板（读取最近 30 条 `tx_journal` 事务快照）
    pub fn open_history_panel(&mut self) {
        self.flush_edits_to_store();
        self.style_popover_open = false;
        self.recent_tx_records = self.store.list_recent_tx(30).unwrap_or_default();
        self.history_open = true;
    }

    /// 一键回滚到某条历史事务变更之前的状态，并刷新视图与历史列表
    pub fn restore_tx_record(&mut self, tx_id: &Id) -> bool {
        self.flush_edits_to_store();
        let target = self
            .recent_tx_records
            .iter()
            .find(|(rec, _)| &rec.id == tx_id)
            .map(|(rec, _)| rec.clone());
        let Some(rec) = target else {
            return false;
        };
        let fallback = self.active_page_id.clone();
        match runotion_agent::apply_tx_payload(
            self.store.as_ref(),
            &rec.undo_payload_json,
            fallback.as_ref(),
        ) {
            Ok(_) => {
                self.refresh_from_store();
                self.recent_tx_records = self.store.list_recent_tx(30).unwrap_or_default();
                let toast = match self.locale {
                    Locale::ZhCn => format!("已回滚至变更前：{}", rec.summary),
                    Locale::EnUs => format!("Restored state before: {}", rec.summary),
                };
                self.status_toast = Some(toast);
                true
            }
            Err(e) => {
                let toast = match self.locale {
                    Locale::ZhCn => format!("历史回滚失败：{e}"),
                    Locale::EnUs => format!("History restore failed: {e}"),
                };
                self.status_toast = Some(toast);
                false
            }
        }
    }

}
