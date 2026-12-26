//! 远端 HLC 增量同步操作幂等应用（Pages / Blocks / DbProperties / DbViews / RowValues）

use super::fts_search::{delete_page_fts, rebuild_page_fts, refresh_block_fts};
use super::{insert_block_row, page_trashed};
use crate::database::{DbProperty, DbView};
use crate::error::CoreResult;
use crate::model::{Block, Page, SyncOp, SyncOpKind};
use rusqlite::{Connection, OptionalExtension, params};

pub(super) fn apply_remote_page(conn: &Connection, op: &SyncOp) -> CoreResult<bool> {
    let existing_hlc: Option<String> = conn
        .query_row(
            "SELECT hlc FROM pages WHERE id = ?1",
            params![op.entity_id.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    if existing_hlc.as_deref().is_some_and(|h| h >= op.hlc.as_str()) {
        return Ok(false);
    }
    match op.op_kind {
        SyncOpKind::Delete => {
            delete_page_fts(conn, &op.entity_id)?;
            conn.execute(
                "DELETE FROM pages WHERE id = ?1",
                params![op.entity_id.as_str()],
            )?;
            Ok(true)
        }
        SyncOpKind::Upsert => {
            let page: Page = serde_json::from_str(&op.payload_json)?;
            let cover_json = match &page.cover {
                Some(c) => Some(serde_json::to_string(c)?),
                None => None,
            };
            let style_json = serde_json::to_string(&page.style)?;
            // 若父页面尚未同步到本机，暂置 NULL 防止外键阻断，待后续同步补齐
            let parent_id = match &page.parent_id {
                Some(pid) => {
                    let exists: Option<i64> = conn
                        .query_row(
                            "SELECT 1 FROM pages WHERE id = ?1",
                            params![pid.as_str()],
                            |r| r.get(0),
                        )
                        .optional()?;
                    exists.map(|_| pid.as_str())
                }
                None => None,
            };
            conn.execute(
                "INSERT INTO pages (id, parent_id, kind, title, icon, cover_json, style_json, \
                 position, is_favorite, trashed_at, created_at, updated_at, hlc) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13) \
                 ON CONFLICT(id) DO UPDATE SET \
                 parent_id = COALESCE(excluded.parent_id, pages.parent_id), \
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
            Ok(true)
        }
    }
}

pub(super) fn apply_remote_block(conn: &Connection, op: &SyncOp) -> CoreResult<bool> {
    let existing_hlc: Option<String> = conn
        .query_row(
            "SELECT hlc FROM blocks WHERE id = ?1",
            params![op.entity_id.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    if existing_hlc.as_deref().is_some_and(|h| h >= op.hlc.as_str()) {
        return Ok(false);
    }
    match op.op_kind {
        SyncOpKind::Delete => {
            conn.execute(
                "DELETE FROM search_fts WHERE block_id = ?1",
                params![op.entity_id.as_str()],
            )?;
            conn.execute(
                "DELETE FROM blocks WHERE id = ?1",
                params![op.entity_id.as_str()],
            )?;
            Ok(true)
        }
        SyncOpKind::Upsert => {
            let block: Block = serde_json::from_str(&op.payload_json)?;
            let page_exists: Option<i64> = conn
                .query_row(
                    "SELECT 1 FROM pages WHERE id = ?1",
                    params![block.page_id.as_str()],
                    |r| r.get(0),
                )
                .optional()?;
            if page_exists.is_none() {
                return Ok(false);
            }
            insert_block_row(conn, &block)?;
            let page_active = page_trashed(conn, &block.page_id)? == Some(false);
            refresh_block_fts(conn, &block, page_active)?;
            Ok(true)
        }
    }
}

pub(super) fn apply_remote_db_property(conn: &Connection, op: &SyncOp) -> CoreResult<bool> {
    let existing_hlc: Option<String> = conn
        .query_row(
            "SELECT hlc FROM db_properties WHERE id = ?1",
            params![op.entity_id.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    if existing_hlc.as_deref().is_some_and(|h| h >= op.hlc.as_str()) {
        return Ok(false);
    }
    match op.op_kind {
        SyncOpKind::Delete => {
            conn.execute(
                "DELETE FROM db_properties WHERE id = ?1",
                params![op.entity_id.as_str()],
            )?;
            Ok(true)
        }
        SyncOpKind::Upsert => {
            let prop: DbProperty = serde_json::from_str(&op.payload_json)?;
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
            Ok(true)
        }
    }
}

pub(super) fn apply_remote_db_view(conn: &Connection, op: &SyncOp) -> CoreResult<bool> {
    let existing_hlc: Option<String> = conn
        .query_row(
            "SELECT hlc FROM db_views WHERE id = ?1",
            params![op.entity_id.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    if existing_hlc.as_deref().is_some_and(|h| h >= op.hlc.as_str()) {
        return Ok(false);
    }
    match op.op_kind {
        SyncOpKind::Delete => {
            conn.execute(
                "DELETE FROM db_views WHERE id = ?1",
                params![op.entity_id.as_str()],
            )?;
            Ok(true)
        }
        SyncOpKind::Upsert => {
            let view: DbView = serde_json::from_str(&op.payload_json)?;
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
            Ok(true)
        }
    }
}

pub(super) fn apply_remote_row_value(conn: &Connection, op: &SyncOp) -> CoreResult<bool> {
    let v: serde_json::Value = serde_json::from_str(&op.payload_json)?;
    let Some(row_id) = v.get("row_id").and_then(|x| x.as_str()) else {
        return Ok(false);
    };
    let Some(prop_id) = v.get("property_id").and_then(|x| x.as_str()) else {
        return Ok(false);
    };
    let existing_hlc: Option<String> = conn
        .query_row(
            "SELECT hlc FROM row_values WHERE row_id = ?1 AND property_id = ?2",
            params![row_id, prop_id],
            |r| r.get(0),
        )
        .optional()?;
    if existing_hlc.as_deref().is_some_and(|h| h >= op.hlc.as_str()) {
        return Ok(false);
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
        params![row_id, prop_id, val_json, updated_at, op.hlc],
    )?;
    Ok(true)
}

