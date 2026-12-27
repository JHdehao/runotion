use super::fts_search::{
    build_fts_query, delete_block_fts_by_block, delete_page_fts, insert_page_fts,
    rebuild_page_fts, search_fts, search_like,
};
use super::sync_apply::{apply_or_defer_op, is_remote_op_seen, retry_deferred_ops};
use super::*;
use crate::database::{
    DatabaseQueryResult, DbProperty, DbRow, DbView, DbViewConfig, PropertyValue,
};
use crate::model::{AiMessageRecord, AiThread, SearchHit, SyncOp, TxRecord, TxSource};
use crate::repo::{CreatePageInput, Store, UpdatePagePatch};
use rusqlite::params;
use std::collections::HashSet;

impl Store for SqliteStore {
    fn create_page(&self, input: CreatePageInput) -> CoreResult<Page> {
        let conn = self.lock_conn()?;
        let tx = conn.unchecked_transaction()?;
        let page = self.create_page_conn(&tx, input)?;
        tx.commit()?;
        Ok(page)
    }

    fn get_page(&self, id: &Id) -> CoreResult<Page> {
        let conn = self.lock_conn()?;
        fetch_page(&conn, id)
    }

    fn update_page(&self, id: &Id, patch: UpdatePagePatch) -> CoreResult<Page> {
        let conn = self.lock_conn()?;
        let tx = conn.unchecked_transaction()?;
        let page = self.update_page_conn(&tx, id, patch)?;
        tx.commit()?;
        Ok(page)
    }

    fn list_children(&self, parent_id: Option<&Id>) -> CoreResult<Vec<Page>> {
        let conn = self.lock_conn()?;
        let sql = format!(
            "{PAGE_SELECT} WHERE trashed_at IS NULL AND kind != 'row' AND parent_id IS ?1 \
             ORDER BY position ASC, id ASC"
        );
        query_pages_with_param(&conn, &sql, parent_id.map(Id::as_str))
    }

    fn list_all_active_pages(&self) -> CoreResult<Vec<Page>> {
        let conn = self.lock_conn()?;
        let sql = format!(
            "{PAGE_SELECT} WHERE trashed_at IS NULL AND kind != 'row' ORDER BY position ASC, id ASC"
        );
        query_pages_all(&conn, &sql)
    }

    fn list_favorites(&self) -> CoreResult<Vec<Page>> {
        let conn = self.lock_conn()?;
        let sql = format!(
            "{PAGE_SELECT} WHERE is_favorite = 1 AND trashed_at IS NULL \
             ORDER BY updated_at DESC, id ASC"
        );
        query_pages_all(&conn, &sql)
    }

    fn list_trash(&self) -> CoreResult<Vec<Page>> {
        let conn = self.lock_conn()?;
        let sql =
            format!("{PAGE_SELECT} WHERE trashed_at IS NOT NULL ORDER BY trashed_at DESC, id ASC");
        query_pages_all(&conn, &sql)
    }

    fn move_page(
        &self,
        id: &Id,
        new_parent_id: Option<&Id>,
        new_position: String,
    ) -> CoreResult<Page> {
        if new_parent_id == Some(id) {
            return Err(CoreError::InvalidInput(
                "a page cannot be its own parent".to_string(),
            ));
        }
        let conn = self.lock_conn()?;
        // 防多级祖先循环（禁止把页面移动到自己或任意后代之下）；
        // 超过深度上限或遇到既有环时拒绝移动，不能跳过校验直接 UPDATE。
        if let Some(mut cursor) = new_parent_id.cloned() {
            let mut depth = 0usize;
            let mut seen: HashSet<Id> = HashSet::new();
            loop {
                if &cursor == id {
                    return Err(CoreError::InvalidInput(
                        "moving a page under its own descendant creates a cycle".to_string(),
                    ));
                }
                if !seen.insert(cursor.clone()) {
                    return Err(CoreError::InvalidInput(
                        "existing page hierarchy contains a cycle".to_string(),
                    ));
                }
                let next: Option<Option<String>> = conn
                    .query_row(
                        "SELECT parent_id FROM pages WHERE id = ?1",
                        params![cursor.as_str()],
                        |r| r.get(0),
                    )
                    .optional()?;
                match next.flatten() {
                    Some(pid) => {
                        if depth >= 255 {
                            return Err(CoreError::InvalidInput(
                                "page hierarchy exceeds maximum depth".to_string(),
                            ));
                        }
                        cursor = Id::from_raw(pid);
                        depth += 1;
                    }
                    None => break,
                }
            }
        }
        let mut page = fetch_page(&conn, id)?;
        let ts = now_ms();
        let hlc = self.next_hlc()?;
        page.parent_id = new_parent_id.cloned();
        page.position = new_position;
        page.updated_at = ts;
        page.hlc = hlc;
        let payload = serde_json::to_string(&page)?;

        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE pages SET parent_id = ?1, position = ?2, updated_at = ?3, hlc = ?4 \
             WHERE id = ?5",
            params![
                page.parent_id.as_ref().map(Id::as_str),
                page.position,
                ts,
                page.hlc,
                id.as_str()
            ],
        )?;
        insert_sync_op(&tx, "page", id, SyncOpKind::Upsert, &payload, &page.hlc, ts)?;
        tx.commit()?;
        Ok(page)
    }

    fn trash_page(&self, id: &Id) -> CoreResult<()> {
        let conn = self.lock_conn()?;
        let mut page = fetch_page(&conn, id)?;
        let ts = now_ms();
        let hlc = self.next_hlc()?;
        page.trashed_at = Some(ts);
        page.updated_at = ts;
        page.hlc = hlc;
        let payload = serde_json::to_string(&page)?;

        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE pages SET trashed_at = ?1, updated_at = ?1, hlc = ?2 WHERE id = ?3",
            params![ts, page.hlc, id.as_str()],
        )?;
        delete_page_fts(&tx, id)?;
        insert_sync_op(&tx, "page", id, SyncOpKind::Upsert, &payload, &page.hlc, ts)?;
        tx.commit()?;
        Ok(())
    }

    fn restore_page(&self, id: &Id) -> CoreResult<Page> {
        let conn = self.lock_conn()?;
        let mut page = fetch_page(&conn, id)?;
        let ts = now_ms();
        let hlc = self.next_hlc()?;
        page.trashed_at = None;
        page.updated_at = ts;
        page.hlc = hlc;
        let payload = serde_json::to_string(&page)?;

        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE pages SET trashed_at = NULL, updated_at = ?1, hlc = ?2 WHERE id = ?3",
            params![ts, page.hlc, id.as_str()],
        )?;
        rebuild_page_fts(&tx, &page)?;
        insert_sync_op(&tx, "page", id, SyncOpKind::Upsert, &payload, &page.hlc, ts)?;
        tx.commit()?;
        Ok(page)
    }

    fn purge_page(&self, id: &Id) -> CoreResult<()> {
        let conn = self.lock_conn()?;
        let page = fetch_page(&conn, id)?;
        let ts = now_ms();
        let hlc = self.next_hlc()?;
        let payload = serde_json::json!({ "id": page.id.as_str() }).to_string();

        let tx = conn.unchecked_transaction()?;
        delete_page_fts(&tx, &page.id)?;
        tx.execute("DELETE FROM pages WHERE id = ?1", params![page.id.as_str()])?;
        insert_sync_op(
            &tx,
            "page",
            &page.id,
            SyncOpKind::Delete,
            &payload,
            &hlc,
            ts,
        )?;
        tx.commit()?;
        Ok(())
    }

    fn list_blocks(&self, page_id: &Id) -> CoreResult<Vec<Block>> {
        let conn = self.lock_conn()?;
        list_blocks_conn(&conn, page_id)
    }

    fn upsert_block(&self, block: &Block) -> CoreResult<Block> {
        let conn = self.lock_conn()?;
        let mut out = block.clone();
        out.updated_at = now_ms();
        out.hlc = self.next_hlc()?;
        let tx = conn.unchecked_transaction()?;
        write_block(&tx, &out)?;
        tx.commit()?;
        Ok(out)
    }

    fn create_block(
        &self,
        page_id: &Id,
        parent_block_id: Option<Id>,
        after_block_id: Option<&Id>,
        kind: BlockKind,
        content: RichText,
    ) -> CoreResult<Block> {
        let conn = self.lock_conn()?;
        let tx = conn.unchecked_transaction()?;
        let block = self.create_block_conn(&tx, page_id, parent_block_id, after_block_id, kind, content)?;
        tx.commit()?;
        Ok(block)
    }

    fn delete_block(&self, block_id: &Id) -> CoreResult<()> {
        let conn = self.lock_conn()?;
        fetch_block(&conn, block_id)?;
        let ts = now_ms();
        let hlc = self.next_hlc()?;
        let ids = descendant_block_ids(&conn, block_id)?;

        let tx = conn.unchecked_transaction()?;
        for bid in &ids {
            delete_block_fts_by_block(&tx, bid)?;
        }
        tx.execute(
            "DELETE FROM blocks WHERE id = ?1",
            params![block_id.as_str()],
        )?;
        for bid in &ids {
            let payload = serde_json::json!({ "id": bid.as_str() }).to_string();
            insert_sync_op(&tx, "block", bid, SyncOpKind::Delete, &payload, &hlc, ts)?;
        }
        tx.commit()?;
        Ok(())
    }

    fn replace_page_blocks(&self, page_id: &Id, blocks: &[Block]) -> CoreResult<()> {
        let conn = self.lock_conn()?;
        let mut page = fetch_page(&conn, page_id)?;
        let ts = now_ms();
        let hlc = self.next_hlc()?;
        page.updated_at = ts;
        page.hlc = hlc;
        let active = page.trashed_at.is_none();
        let page_payload = serde_json::to_string(&page)?;

        let old_blocks = list_blocks_conn(&conn, page_id)?;
        let new_ids: std::collections::HashSet<&str> =
            blocks.iter().map(|b| b.id.as_str()).collect();
        let removed_ids: Vec<Id> = old_blocks
            .iter()
            .filter(|b| !new_ids.contains(b.id.as_str()))
            .map(|b| b.id.clone())
            .collect();

        // 按父子拓扑序插入，避免子块早于父块写入触发外键约束失败
        let mut ordered: Vec<&Block> = Vec::with_capacity(blocks.len());
        let mut remaining: Vec<&Block> = blocks.iter().collect();
        let mut inserted: std::collections::HashSet<&str> = std::collections::HashSet::new();
        while !remaining.is_empty() {
            let before = remaining.len();
            remaining.retain(|b| {
                let ready = match &b.parent_block_id {
                    None => true,
                    Some(pid) => !new_ids.contains(pid.as_str()) || inserted.contains(pid.as_str()),
                };
                if ready {
                    ordered.push(b);
                    inserted.insert(b.id.as_str());
                    false
                } else {
                    true
                }
            });
            if remaining.len() == before {
                ordered.append(&mut remaining);
            }
        }

        let tx = conn.unchecked_transaction()?;
        delete_page_fts(&tx, page_id)?;
        tx.execute(
            "DELETE FROM blocks WHERE page_id = ?1",
            params![page_id.as_str()],
        )?;
        for rid in &removed_ids {
            let del_payload = serde_json::json!({ "id": rid.as_str() }).to_string();
            insert_sync_op(
                &tx,
                "block",
                rid,
                SyncOpKind::Delete,
                &del_payload,
                &page.hlc,
                ts,
            )?;
        }
        if active {
            insert_page_fts(&tx, page_id, &page.title)?;
        }
        for block in ordered {
            let mut refreshed = block.clone();
            refreshed.updated_at = ts;
            refreshed.hlc = self.next_hlc()?;
            write_block(&tx, &refreshed)?;
        }
        tx.execute(
            "UPDATE pages SET updated_at = ?1, hlc = ?2 WHERE id = ?3",
            params![ts, page.hlc, page_id.as_str()],
        )?;
        insert_sync_op(
            &tx,
            "page",
            page_id,
            SyncOpKind::Upsert,
            &page_payload,
            &page.hlc,
            ts,
        )?;
        tx.commit()?;
        Ok(())
    }

    fn create_blocks_append(
        &self,
        page_id: &Id,
        blocks: &[(BlockKind, RichText)],
    ) -> CoreResult<Vec<Block>> {
        self.create_blocks_append_impl(page_id, blocks)
    }

    fn create_db_rows(
        &self,
        database_id: &Id,
        rows: &[(String, Vec<(Id, PropertyValue)>)],
    ) -> CoreResult<usize> {
        self.create_db_rows_impl(database_id, rows)
    }

    fn search(&self, query: &str, limit: usize) -> CoreResult<Vec<SearchHit>> {
        let trimmed = query.trim();
        if trimmed.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let conn = self.lock_conn()?;
        let mut out = if let Some(fts_query) = build_fts_query(trimmed) {
            search_fts(&conn, &fts_query, limit)?
        } else {
            Vec::new()
        };
        if out.len() >= limit {
            return Ok(out);
        }
        // CJK/混合脚本等 FTS5 子串未命中场景与 FTS 结果合并去重（不再因任意命中跳过回退）
        let mut seen: HashSet<(Id, Option<Id>)> = out
            .iter()
            .map(|h| (h.page_id.clone(), h.block_id.clone()))
            .collect();
        for hit in search_like(&conn, trimmed, limit)? {
            if out.len() >= limit {
                break;
            }
            if seen.insert((hit.page_id.clone(), hit.block_id.clone())) {
                out.push(hit);
            }
        }
        Ok(out)
    }

    fn record_tx(
        &self,
        source: TxSource,
        summary: String,
        undo_payload_json: String,
        redo_payload_json: String,
    ) -> CoreResult<TxRecord> {
        self.record_tx_impl(source, summary, undo_payload_json, redo_payload_json)
    }

    fn pop_undo(&self) -> CoreResult<Option<TxRecord>> {
        self.pop_tx(0)
    }

    fn pop_redo(&self) -> CoreResult<Option<TxRecord>> {
        self.pop_tx(1)
    }

    fn list_pending_sync_ops(&self, limit: usize) -> CoreResult<Vec<SyncOp>> {
        let conn = self.lock_conn()?;
        let limit_i64 = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut stmt = conn.prepare(
            "SELECT id, entity_type, entity_id, op_kind, payload_json, hlc, created_at, synced \
             FROM sync_ops WHERE synced = 0 ORDER BY seq ASC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit_i64], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, i64>(6)?,
                row.get::<_, i64>(7)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, entity_type, entity_id, op_kind, payload_json, hlc, created_at, synced) = row?;
            let kind = SyncOpKind::parse(&op_kind)
                .ok_or_else(|| CoreError::InvalidInput(format!("unknown op_kind: {op_kind}")))?;
            out.push(SyncOp {
                id: Id::from_raw(id),
                entity_type,
                entity_id: Id::from_raw(entity_id),
                op_kind: kind,
                payload_json,
                hlc,
                created_at,
                synced: synced != 0,
            });
        }
        Ok(out)
    }

    fn seed_welcome_if_empty(&self) -> CoreResult<Vec<Page>> {
        self.seed_welcome_if_empty_impl()
    }

    fn upsert_ai_thread(&self, thread: &AiThread) -> CoreResult<AiThread> {
        self.upsert_ai_thread_impl(thread)
    }

    fn list_ai_threads(&self, limit: usize) -> CoreResult<Vec<AiThread>> {
        self.list_ai_threads_impl(limit)
    }

    fn delete_ai_thread(&self, thread_id: &Id) -> CoreResult<()> {
        self.delete_ai_thread_impl(thread_id)
    }

    fn append_ai_message(&self, msg: &AiMessageRecord) -> CoreResult<AiMessageRecord> {
        self.append_ai_message_impl(msg)
    }

    fn list_ai_messages(&self, thread_id: &Id) -> CoreResult<Vec<AiMessageRecord>> {
        self.list_ai_messages_impl(thread_id)
    }

    fn get_pref(&self, key: &str) -> CoreResult<Option<String>> {
        self.get_pref_impl(key)
    }

    fn set_pref(&self, key: &str, value_json: &str) -> CoreResult<()> {
        self.set_pref_impl(key, value_json)
    }

    fn list_sync_ops_since(&self, after_hlc: &str, limit: usize) -> CoreResult<Vec<SyncOp>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let conn = self.lock_conn()?;
        let limit_i64 = i64::try_from(limit).unwrap_or(i64::MAX);
        let offset = limit_i64.saturating_sub(1);
        // keyset 分页按 (hlc, seq) 定位边界，并完整返回边界 HLC 上的所有操作，
        // 避免同一 HLC 的多条操作（如级联删除）被分页截断后永久漏同步。
        let mut stmt = conn.prepare(
            "SELECT id, entity_type, entity_id, op_kind, payload_json, hlc, created_at, synced \
             FROM sync_ops WHERE hlc > ?1 AND hlc <= COALESCE( \
                 (SELECT hlc FROM sync_ops WHERE hlc > ?1 ORDER BY hlc ASC, seq ASC LIMIT 1 OFFSET ?2), \
                 (SELECT MAX(hlc) FROM sync_ops WHERE hlc > ?1) \
             ) ORDER BY hlc ASC, seq ASC",
        )?;
        let rows = stmt.query_map(params![after_hlc, offset], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, i64>(6)?,
                row.get::<_, i64>(7)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, entity_type, entity_id, op_kind, payload_json, hlc, created_at, synced) =
                row?;
            let Some(kind) = SyncOpKind::parse(&op_kind) else {
                continue;
            };
            out.push(SyncOp {
                id: Id::from_raw(id),
                entity_type,
                entity_id: Id::from_raw(entity_id),
                op_kind: kind,
                payload_json,
                hlc,
                created_at,
                synced: synced != 0,
            });
        }
        Ok(out)
    }

    fn mark_sync_ops_synced(&self, op_ids: &[Id]) -> CoreResult<()> {
        if op_ids.is_empty() {
            return Ok(());
        }
        let conn = self.lock_conn()?;
        let tx = conn.unchecked_transaction()?;
        for id in op_ids {
            tx.execute(
                "UPDATE sync_ops SET synced = 1 WHERE id = ?1",
                params![id.as_str()],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    fn apply_remote_sync_op(&self, op: &SyncOp) -> CoreResult<bool> {
        let conn = self.lock_conn()?;
        // 融合远端 HLC，避免本地时钟滞后于远端设备导致后续编辑持续输掉 LWW
        self.observe_hlc(&op.hlc);
        let mut tx = conn.unchecked_transaction()?;
        if is_remote_op_seen(&tx, &op.id)? {
            tx.commit()?;
            return Ok(false);
        }
        let applied = apply_or_defer_op(&mut tx, op)?;
        if applied {
            // 依赖刚就位，尝试补应用此前暂缓的操作（如先到 block 后到 page）
            retry_deferred_ops(&mut tx)?;
        }
        tx.commit()?;
        Ok(applied)
    }

    fn create_default_database(
        &self,
        parent_id: Option<Id>,
        title: String,
        icon: Option<String>,
    ) -> CoreResult<Page> {
        self.create_default_database_impl(parent_id, title, icon)
    }

    fn list_db_properties(&self, database_id: &Id) -> CoreResult<Vec<DbProperty>> {
        self.list_db_properties_impl(database_id)
    }

    fn upsert_db_property(&self, prop: &DbProperty) -> CoreResult<DbProperty> {
        self.upsert_db_property_impl(prop)
    }

    fn delete_db_property(&self, property_id: &Id) -> CoreResult<()> {
        self.delete_db_property_impl(property_id)
    }

    fn list_db_views(&self, database_id: &Id) -> CoreResult<Vec<DbView>> {
        self.list_db_views_impl(database_id)
    }

    fn upsert_db_view(&self, view: &DbView) -> CoreResult<DbView> {
        self.upsert_db_view_impl(view)
    }

    fn delete_db_view(&self, view_id: &Id) -> CoreResult<()> {
        self.delete_db_view_impl(view_id)
    }

    fn create_db_row(
        &self,
        database_id: &Id,
        title: String,
        initial_values: &[(Id, PropertyValue)],
    ) -> CoreResult<DbRow> {
        self.create_db_row_impl(database_id, title, initial_values)
    }

    fn list_db_rows(&self, database_id: &Id) -> CoreResult<Vec<DbRow>> {
        self.list_db_rows_impl(database_id)
    }

    fn set_row_value(
        &self,
        row_id: &Id,
        property_id: &Id,
        value: &PropertyValue,
    ) -> CoreResult<()> {
        self.set_row_value_impl(row_id, property_id, value)
    }

    fn query_database(
        &self,
        database_id: &Id,
        config: &DbViewConfig,
        quick_search: Option<&str>,
    ) -> CoreResult<DatabaseQueryResult> {
        self.query_database_impl(database_id, config, quick_search)
    }
}
