//! 远端 HLC 增量同步操作幂等应用（Pages / Blocks / DbProperties / DbViews / RowValues）
//!
//! 容错语义：
//! - `Applied`：已应用并记入 `sync_ops`（synced = 1）
//! - `Skipped`：HLC 过期/重复/未知类型，记入 `sync_ops` 后跳过
//! - `Deferred`：依赖（父页面 / 父块 / 数据库 / 属性 / 行）尚未到达，暂存到
//!   `deferred_sync_ops` 且不写 `sync_ops`，待依赖补齐后自动重试
//! - 解析失败或外键/环等毒丸操作：回滚局部改动并记入 `sync_ops`（synced = 1），
//!   避免单条坏操作永久阻塞整个同步游标

use super::fts_search::{
    delete_block_fts_by_block, delete_page_fts, rebuild_page_fts, refresh_block_fts,
};
use super::{
    descendant_block_ids, insert_block_row, page_trashed, record_sync_tombstone,
    sync_tombstone_hlc,
};
use crate::database::{DbProperty, DbView};
use crate::error::{CoreError, CoreResult};
use crate::id::Id;
use crate::model::{Block, Page, SyncOp, SyncOpKind};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

pub(super) enum ApplyOutcome {
    Applied,
    Skipped,
    Deferred,
}

fn ensure_payload_identity(entity: &str, expected: &Id, actual: &Id) -> CoreResult<()> {
    if expected != actual {
        return Err(CoreError::InvalidInput(format!(
            "{entity} payload id {actual} does not match op entity_id {expected}"
        )));
    }
    Ok(())
}

fn entity_hlc_is_newer_or_equal(
    conn: &Connection,
    entity_type: &str,
    entity_id: &str,
    existing_hlc: Option<String>,
    op_hlc: &str,
) -> CoreResult<bool> {
    let tombstone_hlc = sync_tombstone_hlc(conn, entity_type, entity_id)?;
    Ok(existing_hlc
        .iter()
        .chain(tombstone_hlc.iter())
        .any(|hlc| hlc.as_str() >= op_hlc))
}

fn is_poison_error(err: &CoreError) -> bool {
    matches!(err, CoreError::Serialization(_) | CoreError::InvalidInput(_))
}

fn page_exists(conn: &Connection, page_id: &str) -> CoreResult<bool> {
    let exists: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM pages WHERE id = ?1",
            params![page_id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(exists.is_some())
}

fn block_exists(conn: &Connection, block_id: &str) -> CoreResult<bool> {
    let exists: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM blocks WHERE id = ?1",
            params![block_id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(exists.is_some())
}

fn db_property_exists(conn: &Connection, property_id: &str) -> CoreResult<bool> {
    let exists: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM db_properties WHERE id = ?1",
            params![property_id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(exists.is_some())
}

/// 检查把 `block_id` 挂到 `parent_id` 之下是否会造成父子环（含自引用）
fn block_parent_would_cycle(
    conn: &Connection,
    block_id: &str,
    parent_id: &str,
) -> CoreResult<bool> {
    if block_id == parent_id {
        return Ok(true);
    }
    let mut cursor = Some(parent_id.to_string());
    let mut hops = 0usize;
    while let Some(pid) = cursor {
        if pid == block_id {
            return Ok(true);
        }
        hops += 1;
        if hops > 1024 {
            return Ok(true);
        }
        let next: Option<Option<String>> = conn
            .query_row(
                "SELECT parent_block_id FROM blocks WHERE id = ?1",
                params![pid],
                |r| r.get(0),
            )
            .optional()?;
        cursor = next.flatten();
    }
    Ok(false)
}

/// 检查把 `page_id` 挂到 `parent_id` 之下是否会造成页面父子环（含自引用）
fn page_parent_would_cycle(
    conn: &Connection,
    page_id: &str,
    parent_id: &str,
) -> CoreResult<bool> {
    if page_id == parent_id {
        return Ok(true);
    }
    let mut cursor = Some(parent_id.to_string());
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut hops = 0usize;
    while let Some(pid) = cursor {
        if pid == page_id {
            return Ok(true);
        }
        if !seen.insert(pid.clone()) {
            return Ok(true);
        }
        hops += 1;
        if hops > 1024 {
            return Ok(true);
        }
        let next: Option<Option<String>> = conn
            .query_row(
                "SELECT parent_id FROM pages WHERE id = ?1",
                params![pid],
                |r| r.get(0),
            )
            .optional()?;
        cursor = next.flatten();
    }
    Ok(false)
}

pub(super) fn apply_remote_page(conn: &Connection, op: &SyncOp) -> CoreResult<ApplyOutcome> {
    let existing_hlc: Option<String> = conn
        .query_row(
            "SELECT hlc FROM pages WHERE id = ?1",
            params![op.entity_id.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    if entity_hlc_is_newer_or_equal(conn, "page", op.entity_id.as_str(), existing_hlc, &op.hlc)? {
        return Ok(ApplyOutcome::Skipped);
    }
    match op.op_kind {
        SyncOpKind::Delete => {
            delete_page_fts(conn, &op.entity_id)?;
            conn.execute(
                "DELETE FROM pages WHERE id = ?1",
                params![op.entity_id.as_str()],
            )?;
            record_sync_tombstone(conn, "page", &op.entity_id, &op.hlc)?;
            Ok(ApplyOutcome::Applied)
        }
        SyncOpKind::Upsert => {
            let page: Page = serde_json::from_str(&op.payload_json)?;
            ensure_payload_identity("page", &op.entity_id, &page.id)?;
            let cover_json = match &page.cover {
                Some(c) => Some(serde_json::to_string(c)?),
                None => None,
            };
            let style_json = serde_json::to_string(&page.style)?;
            // 父页面尚未到达（或远端父链成环/过深）时暂缓，待依赖补齐后重试，
            // 避免把父 id 永久写成 NULL 且再也无法回填。
            let parent_id = match &page.parent_id {
                Some(pid) => {
                    if !page_exists(conn, pid.as_str())? {
                        return Ok(ApplyOutcome::Deferred);
                    }
                    if page_parent_would_cycle(conn, page.id.as_str(), pid.as_str())? {
                        return Err(CoreError::InvalidInput(format!(
                            "page {} parent {} would create a cycle",
                            page.id, pid
                        )));
                    }
                    Some(pid.as_str())
                }
                None => None,
            };
            conn.execute(
                "INSERT INTO pages (id, parent_id, kind, title, icon, cover_json, style_json, \
                 position, is_favorite, trashed_at, created_at, updated_at, hlc) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13) \
                 ON CONFLICT(id) DO UPDATE SET \
                 parent_id = excluded.parent_id, \
                 kind = excluded.kind, title = excluded.title, icon = excluded.icon, \
                 cover_json = excluded.cover_json, style_json = excluded.style_json, \
                 position = excluded.position, is_favorite = excluded.is_favorite, \
                 trashed_at = excluded.trashed_at, updated_at = excluded.updated_at, hlc = excluded.hlc",
                params![
                    page.id.as_str(),
                    parent_id,
                    page.kind.as_str(),
                    page.title,
                    page.icon,
                    cover_json,
                    style_json,
                    page.position,
                    if page.is_favorite { 1_i64 } else { 0_i64 },
                    page.trashed_at,
                    page.created_at,
                    page.updated_at,
                    page.hlc
                ],
            )?;
            rebuild_page_fts(conn, &page)?;
            Ok(ApplyOutcome::Applied)
        }
    }
}

pub(super) fn apply_remote_block(conn: &Connection, op: &SyncOp) -> CoreResult<ApplyOutcome> {
    let existing_hlc: Option<String> = conn
        .query_row(
            "SELECT hlc FROM blocks WHERE id = ?1",
            params![op.entity_id.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    if entity_hlc_is_newer_or_equal(conn, "block", op.entity_id.as_str(), existing_hlc, &op.hlc)? {
        return Ok(ApplyOutcome::Skipped);
    }
    match op.op_kind {
        SyncOpKind::Delete => {
            // 级联删除会带走全部子孙块，必须同步清理它们的 FTS 映射，避免幽灵搜索命中
            delete_block_fts_by_block(conn, &op.entity_id)?;
            let ids = descendant_block_ids(conn, &op.entity_id)?;
            for bid in &ids {
                delete_block_fts_by_block(conn, bid)?;
                record_sync_tombstone(conn, "block", bid, &op.hlc)?;
            }
            conn.execute(
                "DELETE FROM blocks WHERE id = ?1",
                params![op.entity_id.as_str()],
            )?;
            record_sync_tombstone(conn, "block", &op.entity_id, &op.hlc)?;
            Ok(ApplyOutcome::Applied)
        }
        SyncOpKind::Upsert => {
            let block: Block = serde_json::from_str(&op.payload_json)?;
            ensure_payload_identity("block", &op.entity_id, &block.id)?;
            if !page_exists(conn, block.page_id.as_str())? {
                // 所属页面尚未到达：暂缓而非丢弃，避免永久丢失该块
                return Ok(ApplyOutcome::Deferred);
            }
            if let Some(pid) = block.parent_block_id.as_ref() {
                if !block_exists(conn, pid.as_str())? {
                    // 父块尚未到达（分页拆分/时钟偏移）：暂缓等待重试
                    return Ok(ApplyOutcome::Deferred);
                }
                if block_parent_would_cycle(conn, block.id.as_str(), pid.as_str())? {
                    return Err(CoreError::InvalidInput(format!(
                        "block {} parent {} would create a cycle",
                        block.id, pid
                    )));
                }
            }
            insert_block_row(conn, &block)?;
            let page_active = page_trashed(conn, &block.page_id)? == Some(false);
            refresh_block_fts(conn, &block, page_active)?;
            Ok(ApplyOutcome::Applied)
        }
    }
}

pub(super) fn apply_remote_db_property(conn: &Connection, op: &SyncOp) -> CoreResult<ApplyOutcome> {
    let existing_hlc: Option<String> = conn
        .query_row(
            "SELECT hlc FROM db_properties WHERE id = ?1",
            params![op.entity_id.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    if entity_hlc_is_newer_or_equal(
        conn,
        "db_property",
        op.entity_id.as_str(),
        existing_hlc,
        &op.hlc,
    )? {
        return Ok(ApplyOutcome::Skipped);
    }
    match op.op_kind {
        SyncOpKind::Delete => {
            conn.execute(
                "DELETE FROM db_properties WHERE id = ?1",
                params![op.entity_id.as_str()],
            )?;
            record_sync_tombstone(conn, "db_property", &op.entity_id, &op.hlc)?;
            Ok(ApplyOutcome::Applied)
        }
        SyncOpKind::Upsert => {
            let prop: DbProperty = serde_json::from_str(&op.payload_json)?;
            ensure_payload_identity("db_property", &op.entity_id, &prop.id)?;
            if !page_exists(conn, prop.database_id.as_str())? {
                return Ok(ApplyOutcome::Deferred);
            }
            let cfg = serde_json::to_string(&prop.config)?;
            let ai = prop
                .ai_autofill
                .as_ref()
                .map(serde_json::to_string)
                .transpose()?;
            conn.execute(
                "INSERT INTO db_properties (id, database_id, name, prop_type, config_json, ai_autofill_json, position, updated_at, hlc) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) \
                 ON CONFLICT(id) DO UPDATE SET \
                 name = excluded.name, prop_type = excluded.prop_type, config_json = excluded.config_json, \
                 ai_autofill_json = excluded.ai_autofill_json, position = excluded.position, \
                 updated_at = excluded.updated_at, hlc = excluded.hlc",
                params![
                    prop.id.as_str(),
                    prop.database_id.as_str(),
                    prop.name,
                    prop.prop_type.as_str(),
                    cfg,
                    ai,
                    prop.position,
                    prop.updated_at,
                    prop.hlc
                ],
            )?;
            Ok(ApplyOutcome::Applied)
        }
    }
}

pub(super) fn apply_remote_db_view(conn: &Connection, op: &SyncOp) -> CoreResult<ApplyOutcome> {
    let existing_hlc: Option<String> = conn
        .query_row(
            "SELECT hlc FROM db_views WHERE id = ?1",
            params![op.entity_id.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    if entity_hlc_is_newer_or_equal(
        conn,
        "db_view",
        op.entity_id.as_str(),
        existing_hlc,
        &op.hlc,
    )? {
        return Ok(ApplyOutcome::Skipped);
    }
    match op.op_kind {
        SyncOpKind::Delete => {
            conn.execute(
                "DELETE FROM db_views WHERE id = ?1",
                params![op.entity_id.as_str()],
            )?;
            record_sync_tombstone(conn, "db_view", &op.entity_id, &op.hlc)?;
            Ok(ApplyOutcome::Applied)
        }
        SyncOpKind::Upsert => {
            let view: DbView = serde_json::from_str(&op.payload_json)?;
            ensure_payload_identity("db_view", &op.entity_id, &view.id)?;
            if !page_exists(conn, view.database_id.as_str())? {
                return Ok(ApplyOutcome::Deferred);
            }
            let cfg = serde_json::to_string(&view.config)?;
            conn.execute(
                "INSERT INTO db_views (id, database_id, name, view_type, config_json, position, updated_at, hlc) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) \
                 ON CONFLICT(id) DO UPDATE SET \
                 name = excluded.name, view_type = excluded.view_type, config_json = excluded.config_json, \
                 position = excluded.position, updated_at = excluded.updated_at, hlc = excluded.hlc",
                params![
                    view.id.as_str(),
                    view.database_id.as_str(),
                    view.name,
                    view.view_type.as_str(),
                    cfg,
                    view.position,
                    view.updated_at,
                    view.hlc
                ],
            )?;
            Ok(ApplyOutcome::Applied)
        }
    }
}

pub(super) fn apply_remote_row_value(conn: &Connection, op: &SyncOp) -> CoreResult<ApplyOutcome> {
    let v: serde_json::Value = serde_json::from_str(&op.payload_json)?;
    let payload_row_id = v.get("row_id").and_then(|x| x.as_str());
    let payload_prop_id = v.get("property_id").and_then(|x| x.as_str());
    let (row_id, prop_id) = match (payload_row_id, payload_prop_id) {
        (Some(row_id), Some(prop_id)) => (row_id.to_string(), prop_id.to_string()),
        _ if op.op_kind == SyncOpKind::Delete => {
            let Some((row_id, prop_id)) = op.entity_id.as_str().split_once(':') else {
                return Ok(ApplyOutcome::Skipped);
            };
            (row_id.to_string(), prop_id.to_string())
        }
        _ => return Ok(ApplyOutcome::Skipped),
    };
    let expected_entity_id = format!("{row_id}:{prop_id}");
    if expected_entity_id != op.entity_id.as_str() {
        return Err(CoreError::InvalidInput(format!(
            "row_value payload id {expected_entity_id} does not match op entity_id {}",
            op.entity_id
        )));
    }
    let existing_hlc: Option<String> = conn
        .query_row(
            "SELECT hlc FROM row_values WHERE row_id = ?1 AND property_id = ?2",
            params![row_id.as_str(), prop_id.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    if entity_hlc_is_newer_or_equal(
        conn,
        "row_value",
        op.entity_id.as_str(),
        existing_hlc,
        &op.hlc,
    )? {
        return Ok(ApplyOutcome::Skipped);
    }
    if op.op_kind == SyncOpKind::Delete {
        conn.execute(
            "DELETE FROM row_values WHERE row_id = ?1 AND property_id = ?2",
            params![row_id.as_str(), prop_id.as_str()],
        )?;
        record_sync_tombstone(conn, "row_value", &op.entity_id, &op.hlc)?;
        return Ok(ApplyOutcome::Applied);
    }
    // 行页面或属性尚未到达时先暂缓，避免外键约束失败阻断整批同步
    if !page_exists(conn, &row_id)? || !db_property_exists(conn, &prop_id)? {
        return Ok(ApplyOutcome::Deferred);
    }
    let val_json = serde_json::to_string(v.get("value").unwrap_or(&serde_json::Value::Null))?;
    let updated_at = v
        .get("updated_at")
        .and_then(|x| x.as_i64())
        .unwrap_or(op.created_at);
    conn.execute(
        "INSERT INTO row_values (row_id, property_id, value_json, updated_at, hlc) \
         VALUES (?1, ?2, ?3, ?4, ?5) \
         ON CONFLICT(row_id, property_id) DO UPDATE SET \
         value_json = excluded.value_json, updated_at = excluded.updated_at, hlc = excluded.hlc",
        params![row_id.as_str(), prop_id.as_str(), val_json, updated_at, op.hlc],
    )?;
    Ok(ApplyOutcome::Applied)
}

fn dispatch_apply(conn: &Connection, op: &SyncOp) -> CoreResult<ApplyOutcome> {
    match op.entity_type.as_str() {
        "page" => apply_remote_page(conn, op),
        "block" => apply_remote_block(conn, op),
        "db_property" => apply_remote_db_property(conn, op),
        "db_view" => apply_remote_db_view(conn, op),
        "row_value" => apply_remote_row_value(conn, op),
        _ => Ok(ApplyOutcome::Skipped),
    }
}

pub(super) fn is_remote_op_seen(conn: &Connection, op_id: &Id) -> CoreResult<bool> {
    let seen: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM sync_ops WHERE id = ?1",
            params![op_id.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    Ok(seen.is_some())
}

fn record_remote_op(conn: &Connection, op: &SyncOp) -> CoreResult<()> {
    // 记入 sync_ops 且标为 synced = 1，供中继转发但不触发客户端重复回推
    conn.execute(
        "INSERT OR IGNORE INTO sync_ops (id, entity_type, entity_id, op_kind, payload_json, hlc, created_at, synced) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1)",
        params![
            op.id.as_str(),
            op.entity_type,
            op.entity_id.as_str(),
            op.op_kind.as_str(),
            op.payload_json,
            op.hlc,
            op.created_at
        ],
    )?;
    Ok(())
}

fn defer_op(conn: &Connection, op: &SyncOp) -> CoreResult<()> {
    conn.execute(
        "INSERT INTO deferred_sync_ops (id, entity_type, entity_id, op_kind, payload_json, hlc, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
         ON CONFLICT(id) DO UPDATE SET \
         entity_type = excluded.entity_type, entity_id = excluded.entity_id, \
         op_kind = excluded.op_kind, payload_json = excluded.payload_json, \
         hlc = excluded.hlc, created_at = excluded.created_at",
        params![
            op.id.as_str(),
            op.entity_type,
            op.entity_id.as_str(),
            op.op_kind.as_str(),
            op.payload_json,
            op.hlc,
            op.created_at
        ],
    )?;
    Ok(())
}

fn list_deferred_ops(conn: &Connection) -> CoreResult<Vec<SyncOp>> {
    let mut stmt = conn.prepare(
        "SELECT id, entity_type, entity_id, op_kind, payload_json, hlc, created_at \
         FROM deferred_sync_ops ORDER BY hlc ASC, id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, String>(5)?,
            row.get::<_, i64>(6)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, entity_type, entity_id, op_kind, payload_json, hlc, created_at) = row?;
        if let Some(kind) = SyncOpKind::parse(&op_kind) {
            out.push(SyncOp {
                id: Id::from_raw(id),
                entity_type,
                entity_id: Id::from_raw(entity_id),
                op_kind: kind,
                payload_json,
                hlc,
                created_at,
                synced: false,
            });
        }
    }
    Ok(out)
}

/// 在事务内应用单条远端操作：依赖缺失则暂存，坏操作隔离记录，正常则写 `sync_ops`
pub(super) fn apply_or_defer_op(tx: &mut Transaction<'_>, op: &SyncOp) -> CoreResult<bool> {
    let sp = tx.savepoint()?;
    match dispatch_apply(&sp, op) {
        Ok(ApplyOutcome::Applied) => {
            sp.commit()?;
            record_remote_op(tx, op)?;
            Ok(true)
        }
        Ok(ApplyOutcome::Skipped) => {
            sp.commit()?;
            record_remote_op(tx, op)?;
            Ok(false)
        }
        Ok(ApplyOutcome::Deferred) => {
            drop(sp);
            defer_op(tx, op)?;
            Ok(false)
        }
        Err(e) => {
            drop(sp);
            if !is_poison_error(&e) {
                return Err(e);
            }
            eprintln!(
                "runotion-sync: 跳过无法应用的远端操作 {} ({}): {e}",
                op.id, op.entity_type
            );
            record_remote_op(tx, op)?;
            Ok(false)
        }
    }
}

/// 重试此前因依赖缺失而暂缓的远端操作；依赖刚补齐的操作会在同一事务内落地
pub(super) fn retry_deferred_ops(tx: &mut Transaction<'_>) -> CoreResult<()> {
    loop {
        let deferred = list_deferred_ops(tx)?;
        if deferred.is_empty() {
            break;
        }
        let mut applied_any = false;
        for op in deferred {
            tx.execute(
                "DELETE FROM deferred_sync_ops WHERE id = ?1",
                params![op.id.as_str()],
            )?;
            let sp = tx.savepoint()?;
            match dispatch_apply(&sp, &op) {
                Ok(ApplyOutcome::Applied) => {
                    sp.commit()?;
                    record_remote_op(tx, &op)?;
                    applied_any = true;
                }
                Ok(ApplyOutcome::Skipped) => {
                    sp.commit()?;
                    record_remote_op(tx, &op)?;
                }
                Ok(ApplyOutcome::Deferred) => {
                    drop(sp);
                    defer_op(tx, &op)?;
                }
                Err(e) => {
                    drop(sp);
                    if !is_poison_error(&e) {
                        return Err(e);
                    }
                    eprintln!(
                        "runotion-sync: 丢弃无法应用的暂缓操作 {} ({}): {e}",
                        op.id, op.entity_type
                    );
                    record_remote_op(tx, &op)?;
                }
            }
        }
        if !applied_any {
            break;
        }
    }
    Ok(())
}
