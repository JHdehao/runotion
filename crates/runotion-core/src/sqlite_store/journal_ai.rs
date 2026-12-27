//! `SqliteStore` 事务历史（`tx_journal`）、AI 对话持久化（`ai_threads` / `ai_messages`）与偏好键值（`app_prefs`）实现

use crate::error::{CoreError, CoreResult};
use crate::id::{Id, now_ms};
use crate::model::{AiMessageRecord, AiThread, TxRecord, TxSource};
use crate::repo::SqliteStore;
use rusqlite::{OptionalExtension, params};

impl SqliteStore {
    /// 列出最近的事务历史记录（最新在前，返回 `(TxRecord, undone)`），供可视化历史回溯面板使用
    pub fn list_recent_tx(&self, limit: usize) -> CoreResult<Vec<(TxRecord, bool)>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, source_json, summary, undo_payload_json, redo_payload_json, created_at, undone \
             FROM tx_journal ORDER BY seq DESC LIMIT ?1",
        )?;
        let rows = stmt
            .query_map(params![limit.clamp(1, 100) as i64], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, i64>(6)? != 0,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut out = Vec::with_capacity(rows.len());
        for (id, src_json, summary, undo_json, redo_json, created_at, undone) in rows {
            let source: TxSource = serde_json::from_str(&src_json).unwrap_or(TxSource::User);
            out.push((
                TxRecord {
                    id: Id::from_raw(id),
                    source,
                    summary,
                    undo_payload_json: undo_json,
                    redo_payload_json: redo_json,
                    created_at,
                },
                undone,
            ));
        }
        Ok(out)
    }

    pub(super) fn record_tx_impl(
        &self,
        source: TxSource,
        summary: String,
        undo_payload_json: String,
        redo_payload_json: String,
    ) -> CoreResult<TxRecord> {
        let conn = self.lock_conn()?;
        let id = Id::new();
        let ts = now_ms();
        let source_json = serde_json::to_string(&source)?;

        let tx = conn.unchecked_transaction()?;
        tx.execute("DELETE FROM tx_journal WHERE undone = 1", [])?;
        tx.execute(
            "INSERT INTO tx_journal (id, source_json, summary, undo_payload_json, \
             redo_payload_json, undone, created_at) VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6)",
            params![
                id.as_str(),
                source_json,
                summary,
                undo_payload_json,
                redo_payload_json,
                ts
            ],
        )?;
        tx.commit()?;
        Ok(TxRecord {
            id,
            source,
            summary,
            undo_payload_json,
            redo_payload_json,
            created_at: ts,
        })
    }

    pub(super) fn pop_tx(&self, undone_from: i64) -> CoreResult<Option<TxRecord>> {
        let conn = self.lock_conn()?;
        let select_sql = if undone_from == 1 {
            "SELECT seq, id, source_json, summary, undo_payload_json, redo_payload_json, created_at \
             FROM tx_journal WHERE undone = 1 ORDER BY seq ASC LIMIT 1"
        } else {
            "SELECT seq, id, source_json, summary, undo_payload_json, redo_payload_json, created_at \
             FROM tx_journal WHERE undone = 0 ORDER BY seq DESC LIMIT 1"
        };
        let tx = conn.unchecked_transaction()?;
        let raw = tx
            .query_row(select_sql, [], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, i64>(6)?,
                ))
            })
            .optional()?;
        let Some((seq, id, source_json, summary, undo_payload_json, redo_payload_json, created_at)) =
            raw
        else {
            tx.commit()?;
            return Ok(None);
        };
        let source: TxSource = serde_json::from_str(&source_json)?;
        let next_undone = if undone_from == 1 { 0_i64 } else { 1_i64 };
        tx.execute(
            "UPDATE tx_journal SET undone = ?1 WHERE seq = ?2",
            params![next_undone, seq],
        )?;
        tx.commit()?;
        Ok(Some(TxRecord {
            id: Id::from_raw(id),
            source,
            summary,
            undo_payload_json,
            redo_payload_json,
            created_at,
        }))
    }

    pub(super) fn upsert_ai_thread_impl(&self, thread: &AiThread) -> CoreResult<AiThread> {
        let conn = self.lock_conn()?;
        let ts = now_ms();
        let created_at = if thread.created_at > 0 {
            thread.created_at
        } else {
            ts
        };
        let updated_at = if thread.updated_at > 0 {
            thread.updated_at
        } else {
            ts
        };
        let scope_json = if thread.scope_json.is_empty() {
            r#"{"kind":"workspace"}"#.to_string()
        } else {
            thread.scope_json.clone()
        };
        conn.execute(
            "INSERT INTO ai_threads (id, title, scope_json, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5) \
             ON CONFLICT(id) DO UPDATE SET \
             title = excluded.title, scope_json = excluded.scope_json, updated_at = excluded.updated_at",
            params![
                thread.id.as_str(),
                thread.title,
                scope_json,
                created_at,
                updated_at
            ],
        )?;
        Ok(AiThread {
            id: thread.id.clone(),
            title: thread.title.clone(),
            scope_json,
            created_at,
            updated_at,
        })
    }

    pub(super) fn list_ai_threads_impl(&self, limit: usize) -> CoreResult<Vec<AiThread>> {
        let conn = self.lock_conn()?;
        let limit_i64 = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut stmt = conn.prepare(
            "SELECT id, title, scope_json, created_at, updated_at \
             FROM ai_threads ORDER BY updated_at DESC, id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit_i64], |row| {
            Ok(AiThread {
                id: Id::from_raw(row.get::<_, String>(0)?),
                title: row.get(1)?,
                scope_json: row.get(2)?,
                created_at: row.get(3)?,
                updated_at: row.get(4)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub(super) fn delete_ai_thread_impl(&self, thread_id: &Id) -> CoreResult<()> {
        let conn = self.lock_conn()?;
        conn.execute(
            "DELETE FROM ai_threads WHERE id = ?1",
            params![thread_id.as_str()],
        )?;
        Ok(())
    }

    pub(super) fn append_ai_message_impl(
        &self,
        msg: &AiMessageRecord,
    ) -> CoreResult<AiMessageRecord> {
        if !matches!(msg.role.as_str(), "user" | "assistant" | "tool") {
            return Err(CoreError::InvalidInput(format!(
                "invalid ai message role: {}",
                msg.role
            )));
        }
        let conn = self.lock_conn()?;
        let ts = if msg.created_at > 0 {
            msg.created_at
        } else {
            now_ms()
        };
        let meta_json = if msg.meta_json.is_empty() {
            "{}".to_string()
        } else {
            msg.meta_json.clone()
        };
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO ai_messages (id, thread_id, role, content, meta_json, tx_id, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                msg.id.as_str(),
                msg.thread_id.as_str(),
                msg.role,
                msg.content,
                meta_json,
                msg.tx_id.as_ref().map(Id::as_str),
                ts
            ],
        )?;
        tx.execute(
            "UPDATE ai_threads SET updated_at = CASE WHEN updated_at < ?1 THEN ?1 ELSE updated_at END \
             WHERE id = ?2",
            params![ts, msg.thread_id.as_str()],
        )?;
        tx.commit()?;
        Ok(AiMessageRecord {
            id: msg.id.clone(),
            thread_id: msg.thread_id.clone(),
            role: msg.role.clone(),
            content: msg.content.clone(),
            meta_json,
            tx_id: msg.tx_id.clone(),
            created_at: ts,
        })
    }

    pub(super) fn list_ai_messages_impl(&self, thread_id: &Id) -> CoreResult<Vec<AiMessageRecord>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, thread_id, role, content, meta_json, tx_id, created_at \
             FROM ai_messages WHERE thread_id = ?1 ORDER BY created_at ASC, id ASC",
        )?;
        let rows = stmt.query_map(params![thread_id.as_str()], |row| {
            Ok(AiMessageRecord {
                id: Id::from_raw(row.get::<_, String>(0)?),
                thread_id: Id::from_raw(row.get::<_, String>(1)?),
                role: row.get(2)?,
                content: row.get(3)?,
                meta_json: row.get(4)?,
                tx_id: row.get::<_, Option<String>>(5)?.map(Id::from_raw),
                created_at: row.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub(super) fn get_pref_impl(&self, key: &str) -> CoreResult<Option<String>> {
        let conn = self.lock_conn()?;
        let val = conn
            .query_row(
                "SELECT value_json FROM app_prefs WHERE key = ?1",
                params![key],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        Ok(val)
    }

    pub(super) fn set_pref_impl(&self, key: &str, value_json: &str) -> CoreResult<()> {
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO app_prefs (key, value_json, updated_at) VALUES (?1, ?2, ?3) \
             ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
            params![key, value_json, now_ms()],
        )?;
        Ok(())
    }
}
