//! Undo/Redo 事务历史与快照恢复（从 `state/mod.rs` 拆出）

use super::*;

/// 判断撤销/重做载荷错误是否为永久不可应用（坏载荷或目标页已被永久删除）
fn tx_payload_error_is_permanent(err: &runotion_agent::AgentError) -> bool {
    use runotion_agent::AgentError;
    use runotion_core::CoreError;
    match err {
        AgentError::Protocol(_)
        | AgentError::Serialization(_)
        | AgentError::Config(_)
        | AgentError::Tool(_) => true,
        AgentError::Core(ce) => matches!(
            ce,
            CoreError::NotFound { .. } | CoreError::InvalidInput(_) | CoreError::Serialization(_)
        ),
        AgentError::Http(_) | AgentError::Cancelled | AgentError::MaxSteps(_) => false,
    }
}

impl AppState {
    /// 记录当前页块列表快照到 Undo 栈
    pub(super) fn push_blocks_tx(
        &self,
        summary: &str,
        before: &[Block],
        after: &[Block],
        source: TxSource,
    ) {
        if let (Ok(u), Ok(r)) = (serde_json::to_string(before), serde_json::to_string(after)) {
            let _ = self.store.record_tx(source, summary.to_string(), u, r);
        }
    }

    pub fn undo(&mut self) {
        self.flush_edits_to_store();
        loop {
            match self.store.peek_tx(0) {
                Ok(Some((seq, tx))) => {
                    if self.discarded_tx_ids.contains(&tx.id) {
                        // 已判定不可应用的旧事务：推进到 redo 侧并跳过，避免阻塞后续撤销
                        if let Err(e) = self.store.mark_tx(seq, true) {
                            self.status_toast = Some(format!("事务状态更新失败：{e}"));
                            return;
                        }
                        continue;
                    }
                    self.apply_tx_and_refresh(
                        seq,
                        &tx.id,
                        &tx.undo_payload_json,
                        true,
                        &format!("已撤销：{}", tx.summary),
                    );
                    return;
                }
                Ok(None) => return,
                Err(e) => {
                    self.status_toast = Some(format!("撤销失败：{e}"));
                    return;
                }
            }
        }
    }

    pub fn redo(&mut self) {
        self.flush_edits_to_store();
        loop {
            match self.store.peek_tx(1) {
                Ok(Some((seq, tx))) => {
                    if self.discarded_tx_ids.contains(&tx.id) {
                        if let Err(e) = self.store.mark_tx(seq, false) {
                            self.status_toast = Some(format!("事务状态更新失败：{e}"));
                            return;
                        }
                        continue;
                    }
                    self.apply_tx_and_refresh(
                        seq,
                        &tx.id,
                        &tx.redo_payload_json,
                        false,
                        &format!("已重做：{}", tx.summary),
                    );
                    return;
                }
                Ok(None) => return,
                Err(e) => {
                    self.status_toast = Some(format!("重做失败：{e}"));
                    return;
                }
            }
        }
    }

    /// 应用撤销/重做载荷（兼容用户编辑 `Vec<Block>` 与 AI 多页原子 Changeset）并刷新视图。
    /// 成功才翻转 `tx_journal.undone`；永久性损坏/目标已删除的载荷会标记丢弃并推进游标，
    /// 避免同一坏事务长期卡在栈顶阻塞全部历史；瞬时错误则保留余额供重试。
    pub(super) fn apply_tx_and_refresh(
        &mut self,
        seq: i64,
        tx_id: &Id,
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
            Err(e) if tx_payload_error_is_permanent(&e) => {
                self.discarded_tx_ids.insert(tx_id.clone());
                match self.store.mark_tx(seq, undone_after) {
                    Ok(()) => {
                        self.status_toast = Some(format!("该操作无法撤销/重做，已跳过：{e}"));
                    }
                    Err(mark_err) => {
                        self.status_toast =
                            Some(format!("该操作无法应用（{e}），且事务状态更新失败：{mark_err}"));
                    }
                }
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
