//! `SqliteStore` 内部行映射、共享连接辅助与子模块声明

mod database_ops;
mod database_read;
mod fts_search;
mod journal_ai;
mod page_ops;
mod seed_welcome;
mod store_impl;
mod sync_apply;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod sync_apply_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;

use crate::error::{CoreError, CoreResult};
use crate::id::{Id, now_ms, position};
use crate::model::{Block, BlockKind, Page, PageCover, PageKind, PageStyle, RichText, SyncOpKind};
use crate::repo::SqliteStore;
use fts_search::refresh_block_fts;
use rusqlite::{Connection, OptionalExtension, Row, params};

pub(super) const PAGE_SELECT: &str = "SELECT id, parent_id, kind, title, icon, cover_json, style_json, \
     position, is_favorite, trashed_at, created_at, updated_at, hlc FROM pages";
const BLOCK_SELECT: &str = "SELECT id, page_id, parent_block_id, kind_json, content_json, \
     position, created_at, updated_at, hlc FROM blocks";

struct RawPage {
    id: String,
    parent_id: Option<String>,
    kind: String,
    title: String,
    icon: Option<String>,
    cover_json: Option<String>,
    style_json: String,
    position: String,
    is_favorite: i64,
    trashed_at: Option<i64>,
    created_at: i64,
    updated_at: i64,
    hlc: String,
}

struct RawBlock {
    id: String,
    page_id: String,
    parent_block_id: Option<String>,
    kind_json: String,
    content_json: String,
    position: String,
    created_at: i64,
    updated_at: i64,
    hlc: String,
}

fn raw_page(row: &Row<'_>) -> rusqlite::Result<RawPage> {
    Ok(RawPage {
        id: row.get(0)?,
        parent_id: row.get(1)?,
        kind: row.get(2)?,
        title: row.get(3)?,
        icon: row.get(4)?,
        cover_json: row.get(5)?,
        style_json: row.get(6)?,
        position: row.get(7)?,
        is_favorite: row.get(8)?,
        trashed_at: row.get(9)?,
        created_at: row.get(10)?,
        updated_at: row.get(11)?,
        hlc: row.get(12)?,
    })
}

fn raw_block(row: &Row<'_>) -> rusqlite::Result<RawBlock> {
    Ok(RawBlock {
        id: row.get(0)?,
        page_id: row.get(1)?,
        parent_block_id: row.get(2)?,
        kind_json: row.get(3)?,
        content_json: row.get(4)?,
        position: row.get(5)?,
        created_at: row.get(6)?,
        updated_at: row.get(7)?,
        hlc: row.get(8)?,
    })
}

fn page_from_raw(raw: RawPage) -> CoreResult<Page> {
    let kind = PageKind::parse(&raw.kind)
        .ok_or_else(|| CoreError::InvalidInput(format!("unknown page kind: {}", raw.kind)))?;
    let cover: Option<PageCover> = match raw.cover_json {
        Some(raw_cover) => Some(serde_json::from_str(&raw_cover)?),
        None => None,
    };
    let style: PageStyle = serde_json::from_str(&raw.style_json)?;
    Ok(Page {
        id: Id::from_raw(raw.id),
        parent_id: raw.parent_id.map(Id::from_raw),
        kind,
        title: raw.title,
        icon: raw.icon,
        cover,
        style,
        position: raw.position,
        is_favorite: raw.is_favorite != 0,
        trashed_at: raw.trashed_at,
        created_at: raw.created_at,
        updated_at: raw.updated_at,
        hlc: raw.hlc,
    })
}

fn block_from_raw(raw: RawBlock) -> CoreResult<Block> {
    let kind: BlockKind = serde_json::from_str(&raw.kind_json)?;
    let content: RichText = serde_json::from_str(&raw.content_json)?;
    Ok(Block {
        id: Id::from_raw(raw.id),
        page_id: Id::from_raw(raw.page_id),
        parent_block_id: raw.parent_block_id.map(Id::from_raw),
        kind,
        content,
        position: raw.position,
        created_at: raw.created_at,
        updated_at: raw.updated_at,
        hlc: raw.hlc,
    })
}

fn fetch_page(conn: &Connection, id: &Id) -> CoreResult<Page> {
    let sql = format!("{PAGE_SELECT} WHERE id = ?1");
    let raw = conn
        .query_row(&sql, params![id.as_str()], raw_page)
        .optional()?;
    match raw {
        Some(raw_page) => page_from_raw(raw_page),
        None => Err(CoreError::NotFound {
            entity: "page",
            id: id.to_string(),
        }),
    }
}

fn fetch_block(conn: &Connection, id: &Id) -> CoreResult<Block> {
    let sql = format!("{BLOCK_SELECT} WHERE id = ?1");
    let raw = conn
        .query_row(&sql, params![id.as_str()], raw_block)
        .optional()?;
    match raw {
        Some(raw_block) => block_from_raw(raw_block),
        None => Err(CoreError::NotFound {
            entity: "block",
            id: id.to_string(),
        }),
    }
}

pub(super) fn list_blocks_conn(conn: &Connection, page_id: &Id) -> CoreResult<Vec<Block>> {
    let sql = format!("{BLOCK_SELECT} WHERE page_id = ?1 ORDER BY position ASC, id ASC");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params![page_id.as_str()], raw_block)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(block_from_raw(row?)?);
    }
    Ok(out)
}

pub(super) fn query_pages_with_param(
    conn: &Connection,
    sql: &str,
    param: Option<&str>,
) -> CoreResult<Vec<Page>> {
    let mut stmt = conn.prepare(sql)?;
    let mapped = stmt.query_map(params![param], raw_page)?;
    let mut out = Vec::new();
    for row in mapped {
        out.push(page_from_raw(row?)?);
    }
    Ok(out)
}

fn query_pages_all(conn: &Connection, sql: &str) -> CoreResult<Vec<Page>> {
    let mut stmt = conn.prepare(sql)?;
    let mapped = stmt.query_map([], raw_page)?;
    let mut out = Vec::new();
    for row in mapped {
        out.push(page_from_raw(row?)?);
    }
    Ok(out)
}

pub(super) fn page_trashed(conn: &Connection, page_id: &Id) -> CoreResult<Option<bool>> {
    let trashed_at: Option<Option<i64>> = conn
        .query_row(
            "SELECT trashed_at FROM pages WHERE id = ?1",
            params![page_id.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    Ok(trashed_at.map(|value| value.is_some()))
}

pub(super) fn record_sync_tombstone(
    conn: &Connection,
    entity_type: &str,
    entity_id: &Id,
    hlc: &str,
) -> CoreResult<()> {
    conn.execute(
        "INSERT INTO sync_tombstones (entity_type, entity_id, hlc) VALUES (?1, ?2, ?3) \
         ON CONFLICT(entity_type, entity_id) DO UPDATE SET \
         hlc = CASE WHEN excluded.hlc > sync_tombstones.hlc THEN excluded.hlc ELSE sync_tombstones.hlc END",
        params![entity_type, entity_id.as_str(), hlc],
    )?;
    Ok(())
}

pub(super) fn sync_tombstone_hlc(
    conn: &Connection,
    entity_type: &str,
    entity_id: &str,
) -> CoreResult<Option<String>> {
    let hlc: Option<String> = conn
        .query_row(
            "SELECT hlc FROM sync_tombstones WHERE entity_type = ?1 AND entity_id = ?2",
            params![entity_type, entity_id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(hlc)
}

pub(super) fn insert_sync_op(
    conn: &Connection,
    entity_type: &str,
    entity_id: &Id,
    kind: SyncOpKind,
    payload: &str,
    hlc: &str,
    ts: i64,
) -> CoreResult<()> {
    conn.execute(
        "INSERT INTO sync_ops (id, entity_type, entity_id, op_kind, payload_json, hlc, created_at, synced) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0)",
        params![
            Id::new().as_str(),
            entity_type,
            entity_id.as_str(),
            kind.as_str(),
            payload,
            hlc,
            ts
        ],
    )?;
    if kind == SyncOpKind::Delete {
        record_sync_tombstone(conn, entity_type, entity_id, hlc)?;
    }
    Ok(())
}

pub(super) fn insert_block_row(conn: &Connection, block: &Block) -> CoreResult<()> {
    let kind_json = serde_json::to_string(&block.kind)?;
    let content_json = serde_json::to_string(&block.content)?;
    let plain_text = block.content.plain_text();
    conn.execute(
        "INSERT INTO blocks (id, page_id, parent_block_id, kind_json, content_json, plain_text, \
         position, created_at, updated_at, hlc) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) \
         ON CONFLICT(id) DO UPDATE SET \
         page_id = excluded.page_id, parent_block_id = excluded.parent_block_id, \
         kind_json = excluded.kind_json, content_json = excluded.content_json, \
         plain_text = excluded.plain_text, position = excluded.position, \
         created_at = excluded.created_at, updated_at = excluded.updated_at, hlc = excluded.hlc",
        params![
            block.id.as_str(),
            block.page_id.as_str(),
            block.parent_block_id.as_ref().map(Id::as_str),
            kind_json,
            content_json,
            plain_text,
            block.position,
            block.created_at,
            block.updated_at,
            block.hlc
        ],
    )?;
    Ok(())
}

/// 写入块行 + 刷新 FTS + 记录 sync_op（不自行开启事务，供外层事务复用）
pub(super) fn write_block(conn: &Connection, block: &Block) -> CoreResult<()> {
    insert_block_row(conn, block)?;
    let page_active = page_trashed(conn, &block.page_id)? == Some(false);
    refresh_block_fts(conn, block, page_active)?;
    let payload = serde_json::to_string(block)?;
    insert_sync_op(
        conn,
        "block",
        &block.id,
        SyncOpKind::Upsert,
        &payload,
        &block.hlc,
        now_ms(),
    )
}

fn compute_page_position(
    conn: &Connection,
    parent_id: Option<&Id>,
    after_id: Option<&Id>,
) -> CoreResult<String> {
    let mut stmt = conn.prepare(
        "SELECT id, position FROM pages WHERE trashed_at IS NULL AND parent_id IS ?1 \
         ORDER BY position ASC, id ASC",
    )?;
    let rows = stmt.query_map(params![parent_id.map(Id::as_str)], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut siblings = Vec::new();
    for row in rows {
        siblings.push(row?);
    }

    if let Some(aid) = after_id
        && let Some(idx) = siblings.iter().position(|(id, _)| id == aid.as_str())
    {
        let prev = siblings[idx].1.as_str();
        let next = siblings.get(idx + 1).map(|(_, pos)| pos.as_str());
        return Ok(position::between(Some(prev), next));
    }

    match siblings.last() {
        Some((_, last_pos)) => Ok(position::after(last_pos)),
        None => Ok(position::first()),
    }
}

pub(super) fn descendant_block_ids(conn: &Connection, root: &Id) -> CoreResult<Vec<Id>> {
    let mut stmt = conn.prepare(
        "WITH RECURSIVE sub(id) AS ( \
            SELECT id FROM blocks WHERE id = ?1 \
            UNION \
            SELECT b.id FROM blocks b JOIN sub ON b.parent_block_id = sub.id \
         ) SELECT id FROM sub",
    )?;
    let rows = stmt.query_map(params![root.as_str()], |row| row.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(Id::from_raw(row?));
    }
    Ok(out)
}
