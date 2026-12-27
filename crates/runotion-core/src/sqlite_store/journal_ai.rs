//! `SqliteStore` 事务历史（`tx_journal`）、AI 对话持久化（`ai_threads` / `ai_messages`）与偏好键值（`app_prefs`）实现

use crate::error::{CoreError, CoreResult};
use crate::id::{Id, now_ms};
use crate::model::{AiMessageRecord, AiThread, Block, TxRecord, TxSource};
use crate::repo::SqliteStore;
use rusqlite::{OptionalExtension, params};

/// `tx_journal` 保留的最大事务条数（含 undo/redo 快照），防止历史表无限膨胀
const MAX_TX_JOURNAL_ROWS: i64 = 200;

/// 校验 undo/redo 载荷在翻转 `undone` 前是否可应用：
/// 拒绝截断/非法 JSON、空或跨页的旧版 `Vec<Block>`、以及未知 changeset 版本。
fn payload_is_applicable(payload_json: &str) -> bool {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(payload_json) else {
        return false;
    };
    match value {
        serde_json::Value::Array(_) => match serde_json::from_str::<Vec<Block>>(payload_json) {
            Ok(blocks) => {
                let Some(first) = blocks.first() else {
                    return false;
                };
                blocks.iter().all(|b| b.page_id == first.page_id)
            }
            Err(_) => false,
        },
        serde_json::Value::Object(map) => {
            if let Some(version) = map.get("changeset_version") {
                if version.as_u64() != Some(1) {
                    return false;
                }
                let Some(pages) = map.get("pages").and_then(|v| v.as_array()) else {
                    return false;
                };
                pages.iter().all(|snap| {
                    snap.get("page_id").and_then(|v| v.as_str()).is_some()
                        && snap.get("title").and_then(|v| v.as_str()).is_some()
                        && snap.get("blocks").and_then(|v| v.as_array()).is_some()
                })
            } else {
                // 兼容早期调用方/测试写入的任意 JSON 对象载荷
                true
            }
        }
        _ => false,
    }
}

fn peek_tx_conn(conn: &rusqlite::Connection, undone_from: i64) -> CoreResult<Option<(i64, TxRecord)>> {
    let select_sql = if undone_from == 1 {
        "SELECT seq, id, source_json, summary, undo_payload_json, redo_payload_json, created_at \
         FROM tx_journal WHERE undone = 1 ORDER BY seq ASC LIMIT 1"
    } else {
        "SELECT seq, id, source_json, summary, undo_payload_json, redo_payload_json, created_at \
         FROM tx_journal WHERE undone = 0 ORDER BY seq DESC LIMIT 1"
    };
    loop {
        let raw = conn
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
            return Ok(None);
        };
        let source: TxSource = serde_json::from_str(&source_json).unwrap_or(TxSource::User);
        let record = TxRecord {
            id: Id::from_raw(id),
            source,
            summary,
            undo_payload_json,
            redo_payload_json,
            created_at,
        };
        let payload = if undone_from == 1 {
            &record.redo_payload_json
        } else {
            &record.undo_payload_json
        };
        if payload_is_applicable(payload) {
            return Ok(Some((seq, record)));
        }
        // 坏载荷直接删除，既不阻塞后续撤销/重做，也不污染历史列表或被反向入栈
        conn.execute("DELETE FROM tx_journal WHERE seq = ?1", params![seq])?;
    }
}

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
        // 保留窗口内最新 N 条，避免整页快照长期无限累积
        tx.execute(
            "DELETE FROM tx_journal WHERE seq NOT IN ( \
                 SELECT seq FROM tx_journal ORDER BY seq DESC LIMIT ?1)",
            params![MAX_TX_JOURNAL_ROWS],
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

    /// 只读查看下一条可撤销/重做事务（不翻转 `undone`），供调用方应用载荷成功后再 `mark_tx`
    pub fn peek_tx(&self, undone_from: i64) -> CoreResult<Option<(i64, TxRecord)>> {
        let conn = self.lock_conn()?;
        peek_tx_conn(&conn, undone_from)
    }

    /// 在载荷成功应用后显式更新某条事务的 `undone` 状态
    pub fn mark_tx(&self, seq: i64, undone: bool) -> CoreResult<()> {
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE tx_journal SET undone = ?1 WHERE seq = ?2",
            params![if undone { 1_i64 } else { 0_i64 }, seq],
        )?;
        Ok(())
    }

    pub(super) fn pop_tx(&self, undone_from: i64) -> CoreResult<Option<TxRecord>> {
        let conn = self.lock_conn()?;
        let tx = conn.unchecked_transaction()?;
        let Some((seq, record)) = peek_tx_conn(&tx, undone_from)? else {
            tx.commit()?;
            return Ok(None);
        };
        let next_undone = if undone_from == 1 { 0_i64 } else { 1_i64 };
        tx.execute(
            "UPDATE tx_journal SET undone = ?1 WHERE seq = ?2",
            params![next_undone, seq],
        )?;
        tx.commit()?;
        Ok(Some(record))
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::repo::Store;

    #[test]
    fn tx_journal_is_bounded_to_max_rows() {
        let store = SqliteStore::open_in_memory("tx-bound").unwrap();
        for i in 0..220 {
            store
                .record_tx(
                    TxSource::User,
                    format!("tx-{i}"),
                    "{}".into(),
                    "{}".into(),
                )
                .unwrap();
        }
        let count: i64 = store
            .conn
            .lock()
            .unwrap()
            .query_row("SELECT COUNT(*) FROM tx_journal", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, MAX_TX_JOURNAL_ROWS);
        let oldest = store.list_recent_tx(100).unwrap();
        assert_eq!(oldest.len(), 100);
        assert_eq!(oldest[0].0.summary, "tx-219");
    }

    #[test]
    fn pop_tx_skips_corrupt_payload_and_peek_mark_is_two_phase() {
        let store = SqliteStore::open_in_memory("tx-corrupt").unwrap();
        let good = store
            .record_tx(TxSource::User, "good".into(), "{}".into(), "{}".into())
            .unwrap();
        let _bad = store
            .record_tx(TxSource::User, "bad".into(), "{broken".into(), "{}".into())
            .unwrap();
        // 最新坏载荷被跳过，继续弹出较早的合法事务
        let popped = store.pop_undo().unwrap().unwrap();
        assert_eq!(popped.id, good.id);

        // peek_tx 不翻转状态；mark_tx 后才生效
        let tx2 = store
            .record_tx(TxSource::User, "two".into(), "{}".into(), "{}".into())
            .unwrap();
        let (seq, peeked) = store.peek_tx(0).unwrap().unwrap();
        assert_eq!(peeked.id, tx2.id);
        assert_eq!(store.peek_tx(0).unwrap().unwrap().0, seq);
        store.mark_tx(seq, true).unwrap();
        assert!(store.peek_tx(0).unwrap().is_none());
    }

    #[test]
    fn peek_tx_skips_and_deletes_inapplicable_rows_without_flipping() {
        let store = SqliteStore::open_in_memory("tx-peek-corrupt").unwrap();
        let good = store
            .record_tx(TxSource::User, "good".into(), "{}".into(), "{}".into())
            .unwrap();
        let bad_undo = store
            .record_tx(TxSource::User, "bad-undo".into(), "{broken".into(), "{}".into())
            .unwrap();
        let (_, peeked) = store.peek_tx(0).unwrap().unwrap();
        assert_eq!(peeked.id, good.id);
        let bad_undo_left: i64 = store
            .conn
            .lock()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM tx_journal WHERE id = ?1",
                params![bad_undo.id.as_str()],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(bad_undo_left, 0);

        let bad_redo = store
            .record_tx(TxSource::User, "bad-redo".into(), "{}".into(), "{broken".into())
            .unwrap();
        let seq: i64 = store
            .conn
            .lock()
            .unwrap()
            .query_row(
                "SELECT seq FROM tx_journal WHERE id = ?1",
                params![bad_redo.id.as_str()],
                |r| r.get(0),
            )
            .unwrap();
        store.mark_tx(seq, true).unwrap();
        assert!(store.peek_tx(1).unwrap().is_none());
        let bad_redo_left: i64 = store
            .conn
            .lock()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM tx_journal WHERE id = ?1",
                params![bad_redo.id.as_str()],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(bad_redo_left, 0);
    }
}
