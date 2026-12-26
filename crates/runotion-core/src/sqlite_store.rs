//! `SqliteStore` 对 `Store` Trait 的完整实现（由 P1-2 任务单填充）

use crate::database::{
    AiAutofillConfig, DatabaseQueryResult, DbProperty, DbRow, DbView, DbViewConfig, DbViewType,
    PropertyConfig, PropertyType, PropertyValue, SelectOption, execute_database_query,
};
use crate::editor_ops::make_block_after;
use crate::error::{CoreError, CoreResult};
use crate::id::{Id, now_ms, position};
use crate::model::{
    AiMessageRecord, AiThread, Block, BlockKind, Page, PageCover, PageKind, PageStyle, RichText,
    SearchHit, SyncOp, SyncOpKind, TxRecord, TxSource,
};
use crate::repo::{CreatePageInput, SqliteStore, Store, UpdatePagePatch};
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::collections::HashMap;
use std::sync::MutexGuard;

const PAGE_SELECT: &str = "SELECT id, parent_id, kind, title, icon, cover_json, style_json, \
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

fn list_blocks_conn(conn: &Connection, page_id: &Id) -> CoreResult<Vec<Block>> {
    let sql = format!("{BLOCK_SELECT} WHERE page_id = ?1 ORDER BY position ASC, id ASC");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params![page_id.as_str()], raw_block)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(block_from_raw(row?)?);
    }
    Ok(out)
}

fn query_pages_with_param(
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

fn page_trashed(conn: &Connection, page_id: &Id) -> CoreResult<Option<bool>> {
    let trashed_at: Option<Option<i64>> = conn
        .query_row(
            "SELECT trashed_at FROM pages WHERE id = ?1",
            params![page_id.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    Ok(trashed_at.map(|value| value.is_some()))
}

fn insert_sync_op(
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
    Ok(())
}

fn insert_page_fts(conn: &Connection, page_id: &Id, title: &str) -> CoreResult<()> {
    conn.execute(
        "INSERT INTO search_fts (page_id, block_id, title, body) VALUES (?1, '', ?2, '')",
        params![page_id.as_str(), title],
    )?;
    Ok(())
}

fn delete_page_fts(conn: &Connection, page_id: &Id) -> CoreResult<()> {
    conn.execute(
        "DELETE FROM search_fts WHERE page_id = ?1",
        params![page_id.as_str()],
    )?;
    Ok(())
}

fn refresh_block_fts(conn: &Connection, block: &Block, page_active: bool) -> CoreResult<()> {
    conn.execute(
        "DELETE FROM search_fts WHERE block_id = ?1",
        params![block.id.as_str()],
    )?;
    if page_active {
        conn.execute(
            "INSERT INTO search_fts (page_id, block_id, title, body) VALUES (?1, ?2, '', ?3)",
            params![
                block.page_id.as_str(),
                block.id.as_str(),
                block.content.plain_text()
            ],
        )?;
    }
    Ok(())
}

fn rebuild_page_fts(conn: &Connection, page: &Page) -> CoreResult<()> {
    delete_page_fts(conn, &page.id)?;
    if page.trashed_at.is_some() {
        return Ok(());
    }
    insert_page_fts(conn, &page.id, &page.title)?;
    for block in list_blocks_conn(conn, &page.id)? {
        conn.execute(
            "INSERT INTO search_fts (page_id, block_id, title, body) VALUES (?1, ?2, '', ?3)",
            params![
                block.page_id.as_str(),
                block.id.as_str(),
                block.content.plain_text()
            ],
        )?;
    }
    Ok(())
}

fn insert_block_row(conn: &Connection, block: &Block) -> CoreResult<()> {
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
fn write_block(conn: &Connection, block: &Block) -> CoreResult<()> {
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

fn descendant_block_ids(conn: &Connection, root: &Id) -> CoreResult<Vec<Id>> {
    let mut stmt = conn.prepare(
        "WITH RECURSIVE sub(id) AS ( \
            SELECT id FROM blocks WHERE id = ?1 \
            UNION ALL \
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

fn build_fts_query(raw: &str) -> Option<String> {
    let tokens: Vec<String> = raw
        .split_whitespace()
        .map(|token| token.replace('"', " "))
        .map(|token| token.trim().to_string())
        .filter(|token| !token.is_empty())
        .map(|token| format!("\"{token}\""))
        .collect();
    if tokens.is_empty() {
        None
    } else {
        Some(tokens.join(" "))
    }
}

fn like_pattern(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('%');
    for ch in raw.chars() {
        if matches!(ch, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push('%');
    out
}

fn make_snippet(text: &str) -> String {
    const MAX_CHARS: usize = 160;
    if text.chars().count() <= MAX_CHARS {
        text.to_string()
    } else {
        let mut out: String = text.chars().take(MAX_CHARS).collect();
        out.push('…');
        out
    }
}

fn search_fts(conn: &Connection, fts_query: &str, limit: usize) -> CoreResult<Vec<SearchHit>> {
    let mut stmt = conn.prepare(
        "SELECT search_fts.page_id, search_fts.block_id, search_fts.title, search_fts.body, \
                p.kind, p.title, p.icon, bm25(search_fts) AS rank \
         FROM search_fts JOIN pages p ON p.id = search_fts.page_id \
         WHERE search_fts MATCH ?1 AND p.trashed_at IS NULL \
         ORDER BY rank ASC LIMIT ?2",
    )?;
    let limit_i64 = i64::try_from(limit).unwrap_or(i64::MAX);
    let rows = stmt.query_map(params![fts_query, limit_i64], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, String>(5)?,
            row.get::<_, Option<String>>(6)?,
            row.get::<_, f64>(7)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (page_id, block_id, title_col, body_col, kind, title, icon, rank) = row?;
        let Some(page_kind) = PageKind::parse(&kind) else {
            continue;
        };
        let block_id = if block_id.is_empty() {
            None
        } else {
            Some(Id::from_raw(block_id))
        };
        let snippet_src = if title_col.is_empty() {
            body_col.as_str()
        } else {
            title_col.as_str()
        };
        out.push(SearchHit {
            page_id: Id::from_raw(page_id),
            block_id,
            page_kind,
            title,
            icon,
            snippet: make_snippet(snippet_src),
            rank,
        });
    }
    Ok(out)
}

fn search_like(conn: &Connection, query: &str, limit: usize) -> CoreResult<Vec<SearchHit>> {
    let pattern = like_pattern(query);
    let limit_i64 = i64::try_from(limit).unwrap_or(i64::MAX);
    let mut out = Vec::new();

    let mut stmt = conn.prepare(
        "SELECT p.id, p.kind, p.title, p.icon FROM pages p \
         WHERE p.trashed_at IS NULL AND p.title LIKE ?1 ESCAPE '\\' \
         ORDER BY p.updated_at DESC, p.id ASC LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![&pattern, limit_i64], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, Option<String>>(3)?,
        ))
    })?;
    for row in rows {
        let (page_id, kind, title, icon) = row?;
        let Some(page_kind) = PageKind::parse(&kind) else {
            continue;
        };
        let snippet = make_snippet(&title);
        out.push(SearchHit {
            page_id: Id::from_raw(page_id),
            block_id: None,
            page_kind,
            title,
            icon,
            snippet,
            rank: 0.0,
        });
        if out.len() >= limit {
            return Ok(out);
        }
    }

    let remaining = limit.saturating_sub(out.len());
    if remaining == 0 {
        return Ok(out);
    }
    let remaining_i64 = i64::try_from(remaining).unwrap_or(i64::MAX);
    let mut stmt = conn.prepare(
        "SELECT b.page_id, b.id, b.plain_text, p.kind, p.title, p.icon \
         FROM blocks b JOIN pages p ON p.id = b.page_id \
         WHERE p.trashed_at IS NULL AND b.plain_text LIKE ?1 ESCAPE '\\' \
         ORDER BY p.updated_at DESC, b.page_id ASC, b.position ASC, b.id ASC LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![&pattern, remaining_i64], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, Option<String>>(5)?,
        ))
    })?;
    for row in rows {
        let (page_id, block_id, plain_text, kind, title, icon) = row?;
        let Some(page_kind) = PageKind::parse(&kind) else {
            continue;
        };
        out.push(SearchHit {
            page_id: Id::from_raw(page_id),
            block_id: Some(Id::from_raw(block_id)),
            page_kind,
            title,
            icon,
            snippet: make_snippet(&plain_text),
            rank: 0.0,
        });
    }
    Ok(out)
}

impl SqliteStore {
    fn lock_conn(&self) -> CoreResult<MutexGuard<'_, Connection>> {
        self.conn
            .lock()
            .map_err(|_| CoreError::Conflict("connection lock poisoned".to_string()))
    }

    fn pop_tx(&self, undone_from: i64) -> CoreResult<Option<TxRecord>> {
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
}

fn append_seed_block(
    store: &SqliteStore,
    page_id: &Id,
    last: &mut Option<Id>,
    kind: BlockKind,
    text: &str,
) -> CoreResult<()> {
    let block = store.create_block(
        page_id,
        None,
        last.as_ref(),
        kind,
        RichText::from_plain(text),
    )?;
    *last = Some(block.id);
    Ok(())
}

impl Store for SqliteStore {
    fn create_page(&self, input: CreatePageInput) -> CoreResult<Page> {
        let conn = self.lock_conn()?;
        let ts = now_ms();
        let hlc = self.next_hlc()?;
        let pos = compute_page_position(&conn, input.parent_id.as_ref(), input.after_id.as_ref())?;
        let page = Page {
            id: Id::new(),
            parent_id: input.parent_id,
            kind: input.kind,
            title: input.title,
            icon: input.icon,
            cover: input.cover,
            style: input.style,
            position: pos,
            is_favorite: false,
            trashed_at: None,
            created_at: ts,
            updated_at: ts,
            hlc,
        };
        let cover_json = match &page.cover {
            Some(cover) => Some(serde_json::to_string(cover)?),
            None => None,
        };
        let style_json = serde_json::to_string(&page.style)?;
        let payload = serde_json::to_string(&page)?;

        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO pages (id, parent_id, kind, title, icon, cover_json, style_json, \
             position, is_favorite, trashed_at, created_at, updated_at, hlc) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, NULL, ?9, ?10, ?11)",
            params![
                page.id.as_str(),
                page.parent_id.as_ref().map(Id::as_str),
                page.kind.as_str(),
                page.title,
                page.icon,
                cover_json,
                style_json,
                page.position,
                page.created_at,
                page.updated_at,
                page.hlc
            ],
        )?;
        insert_page_fts(&tx, &page.id, &page.title)?;
        insert_sync_op(
            &tx,
            "page",
            &page.id,
            SyncOpKind::Upsert,
            &payload,
            &page.hlc,
            ts,
        )?;
        tx.commit()?;
        Ok(page)
    }

    fn get_page(&self, id: &Id) -> CoreResult<Page> {
        let conn = self.lock_conn()?;
        fetch_page(&conn, id)
    }

    fn update_page(&self, id: &Id, patch: UpdatePagePatch) -> CoreResult<Page> {
        let conn = self.lock_conn()?;
        let mut page = fetch_page(&conn, id)?;
        let old_title = page.title.clone();
        if let Some(title) = patch.title {
            page.title = title;
        }
        if let Some(icon) = patch.icon {
            page.icon = icon;
        }
        if let Some(cover) = patch.cover {
            page.cover = cover;
        }
        if let Some(style) = patch.style {
            page.style = style;
        }
        if let Some(is_favorite) = patch.is_favorite {
            page.is_favorite = is_favorite;
        }
        let title_changed = page.title != old_title;
        let ts = now_ms();
        let hlc = self.next_hlc()?;
        page.updated_at = ts;
        page.hlc = hlc;

        let cover_json = match &page.cover {
            Some(cover) => Some(serde_json::to_string(cover)?),
            None => None,
        };
        let style_json = serde_json::to_string(&page.style)?;
        let payload = serde_json::to_string(&page)?;

        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE pages SET title = ?1, icon = ?2, cover_json = ?3, style_json = ?4, \
             is_favorite = ?5, updated_at = ?6, hlc = ?7 WHERE id = ?8",
            params![
                page.title,
                page.icon,
                cover_json,
                style_json,
                if page.is_favorite { 1_i64 } else { 0_i64 },
                ts,
                page.hlc,
                id.as_str()
            ],
        )?;
        if title_changed {
            tx.execute(
                "UPDATE search_fts SET title = ?1 WHERE page_id = ?2 AND block_id = ''",
                params![page.title, id.as_str()],
            )?;
        }
        insert_sync_op(&tx, "page", id, SyncOpKind::Upsert, &payload, &page.hlc, ts)?;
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
        // 防多级祖先循环（禁止把页面移动到自己或任意后代之下）
        if let Some(mut cursor) = new_parent_id.cloned() {
            let mut depth = 0usize;
            while depth < 256 {
                if &cursor == id {
                    return Err(CoreError::InvalidInput(
                        "moving a page under its own descendant creates a cycle".to_string(),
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
                    Some(pid) => cursor = Id::from_raw(pid),
                    None => break,
                }
                depth += 1;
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
        let tx = conn.unchecked_transaction()?;
        write_block(&tx, block)?;
        tx.commit()?;
        Ok(block.clone())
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
        let blocks = list_blocks_conn(&conn, page_id)?;
        let hlc = self.next_hlc()?;
        let block = make_block_after(
            &blocks,
            page_id,
            parent_block_id,
            after_block_id,
            kind,
            content,
            hlc,
        );
        let tx = conn.unchecked_transaction()?;
        write_block(&tx, &block)?;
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
            tx.execute(
                "DELETE FROM search_fts WHERE block_id = ?1",
                params![bid.as_str()],
            )?;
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
            write_block(&tx, block)?;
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

    fn search(&self, query: &str, limit: usize) -> CoreResult<Vec<SearchHit>> {
        let trimmed = query.trim();
        if trimmed.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let conn = self.lock_conn()?;
        if let Some(fts_query) = build_fts_query(trimmed)
            && let Ok(hits) = search_fts(&conn, &fts_query, limit)
            && !hits.is_empty()
        {
            return Ok(hits);
        }
        // CJK 子串等 FTS5 未命中场景优雅回退到 LIKE 检索
        search_like(&conn, trimmed, limit)
    }

    fn record_tx(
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
        let has_pages = {
            let conn = self.lock_conn()?;
            let existing: Option<i64> = conn
                .query_row(
                    "SELECT 1 FROM pages WHERE trashed_at IS NULL LIMIT 1",
                    [],
                    |row| row.get(0),
                )
                .optional()?;
            existing.is_some()
        };
        if has_pages {
            return self.list_all_active_pages();
        }

        // 1. 欢迎页
        let welcome = self.create_page(CreatePageInput {
            parent_id: None,
            kind: PageKind::Page,
            title: "欢迎使用 Runotion".to_string(),
            icon: Some("👋".to_string()),
            cover: None,
            style: PageStyle::default(),
            after_id: None,
        })?;
        let mut last = None;
        append_seed_block(
            self,
            &welcome.id,
            &mut last,
            BlockKind::Heading { level: 1 },
            "欢迎使用 Runotion",
        )?;
        append_seed_block(
            self,
            &welcome.id,
            &mut last,
            BlockKind::Callout {
                icon: "✨".to_string(),
                color: "blue".to_string(),
            },
            "Runotion 是本地优先、AI 原生、可离线使用的 Notion 风格工作空间。所有数据保存在本机 SQLite，并支持多端增量同步。",
        )?;
        append_seed_block(
            self,
            &welcome.id,
            &mut last,
            BlockKind::Paragraph,
            "从这里开始，试试用 Markdown 快捷输入创建内容：按 Tab 缩进列表，按 Enter 拆分新块，按 Ctrl/Cmd + K 搜索全文。",
        )?;
        append_seed_block(
            self,
            &welcome.id,
            &mut last,
            BlockKind::Todo { checked: true },
            "浏览这篇欢迎页，熟悉各种块类型",
        )?;
        append_seed_block(
            self,
            &welcome.id,
            &mut last,
            BlockKind::Todo { checked: false },
            "写下今天最重要的一件事",
        )?;
        append_seed_block(
            self,
            &welcome.id,
            &mut last,
            BlockKind::Quote,
            "把注意力留给真正重要的事情。",
        )?;
        append_seed_block(
            self,
            &welcome.id,
            &mut last,
            BlockKind::Code {
                language: "rust".to_string(),
            },
            "let store = SqliteStore::open_in_memory(\"my-device\")?;",
        )?;
        append_seed_block(
            self,
            &welcome.id,
            &mut last,
            BlockKind::Paragraph,
            "点击右上角 ★ 收藏重要页面，所有内容都会自动保存。",
        )?;
        self.update_page(
            &welcome.id,
            UpdatePagePatch {
                is_favorite: Some(true),
                ..Default::default()
            },
        )?;

        // 2. 个人工作台与目标
        let workspace = self.create_page(CreatePageInput {
            parent_id: None,
            kind: PageKind::Page,
            title: "个人工作台与目标".to_string(),
            icon: Some("🎯".to_string()),
            cover: None,
            style: PageStyle::default(),
            after_id: None,
        })?;
        let mut last = None;
        append_seed_block(
            self,
            &workspace.id,
            &mut last,
            BlockKind::Heading { level: 1 },
            "个人工作台与目标",
        )?;
        append_seed_block(
            self,
            &workspace.id,
            &mut last,
            BlockKind::Paragraph,
            "用一个页面收拢近期目标与每周重点，保持专注与节奏。",
        )?;
        append_seed_block(
            self,
            &workspace.id,
            &mut last,
            BlockKind::Heading { level: 2 },
            "本周重点",
        )?;
        append_seed_block(
            self,
            &workspace.id,
            &mut last,
            BlockKind::BulletedList,
            "完成最重要的一件长期任务",
        )?;
        append_seed_block(
            self,
            &workspace.id,
            &mut last,
            BlockKind::BulletedList,
            "每天留出两小时深度工作",
        )?;
        append_seed_block(
            self,
            &workspace.id,
            &mut last,
            BlockKind::BulletedList,
            "周末复盘并更新下周计划",
        )?;
        append_seed_block(
            self,
            &workspace.id,
            &mut last,
            BlockKind::Heading { level: 2 },
            "待办",
        )?;
        append_seed_block(
            self,
            &workspace.id,
            &mut last,
            BlockKind::Todo { checked: false },
            "整理收件箱里的零散想法",
        )?;
        append_seed_block(
            self,
            &workspace.id,
            &mut last,
            BlockKind::Todo { checked: false },
            "为下周安排一次复盘",
        )?;

        // 3. 阅读与灵感笔记
        let reading = self.create_page(CreatePageInput {
            parent_id: None,
            kind: PageKind::Page,
            title: "阅读与灵感笔记".to_string(),
            icon: Some("📚".to_string()),
            cover: None,
            style: PageStyle::default(),
            after_id: None,
        })?;
        let mut last = None;
        append_seed_block(
            self,
            &reading.id,
            &mut last,
            BlockKind::Heading { level: 1 },
            "阅读与灵感笔记",
        )?;
        append_seed_block(
            self,
            &reading.id,
            &mut last,
            BlockKind::Quote,
            "读得慢一点，想得深一点。",
        )?;
        append_seed_block(
            self,
            &reading.id,
            &mut last,
            BlockKind::Paragraph,
            "把书中的金句、文章里的观点与忽然闪现的灵感统一记在这里，定期整理成自己的知识体系。",
        )?;
        append_seed_block(
            self,
            &reading.id,
            &mut last,
            BlockKind::Heading { level: 2 },
            "灵感收集",
        )?;
        append_seed_block(
            self,
            &reading.id,
            &mut last,
            BlockKind::BulletedList,
            "今天读到的一句话：专注是一种选择。",
        )?;
        append_seed_block(
            self,
            &reading.id,
            &mut last,
            BlockKind::BulletedList,
            "可以尝试用 Runotion 写周记与读书笔记。",
        )?;

        self.list_all_active_pages()
    }

    fn upsert_ai_thread(&self, thread: &AiThread) -> CoreResult<AiThread> {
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

    fn list_ai_threads(&self, limit: usize) -> CoreResult<Vec<AiThread>> {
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

    fn delete_ai_thread(&self, thread_id: &Id) -> CoreResult<()> {
        let conn = self.lock_conn()?;
        conn.execute(
            "DELETE FROM ai_threads WHERE id = ?1",
            params![thread_id.as_str()],
        )?;
        Ok(())
    }

    fn append_ai_message(&self, msg: &AiMessageRecord) -> CoreResult<AiMessageRecord> {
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

    fn list_ai_messages(&self, thread_id: &Id) -> CoreResult<Vec<AiMessageRecord>> {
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

    fn get_pref(&self, key: &str) -> CoreResult<Option<String>> {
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

    fn set_pref(&self, key: &str, value_json: &str) -> CoreResult<()> {
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO app_prefs (key, value_json, updated_at) VALUES (?1, ?2, ?3) \
             ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
            params![key, value_json, now_ms()],
        )?;
        Ok(())
    }

    fn list_sync_ops_since(&self, after_hlc: &str, limit: usize) -> CoreResult<Vec<SyncOp>> {
        let conn = self.lock_conn()?;
        let limit_i64 = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut stmt = conn.prepare(
            "SELECT id, entity_type, entity_id, op_kind, payload_json, hlc, created_at, synced \
             FROM sync_ops WHERE hlc > ?1 ORDER BY hlc ASC, seq ASC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![after_hlc, limit_i64], |row| {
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
        let tx = conn.unchecked_transaction()?;
        // 幂等去重：已经入账过的同 id sync_op 直接跳过
        let seen: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM sync_ops WHERE id = ?1",
                params![op.id.as_str()],
                |r| r.get(0),
            )
            .optional()?;
        if seen.is_some() {
            tx.commit()?;
            return Ok(false);
        }

        let applied = match op.entity_type.as_str() {
            "page" => apply_remote_page(&tx, op)?,
            "block" => apply_remote_block(&tx, op)?,
            "db_property" => apply_remote_db_property(&tx, op)?,
            "db_view" => apply_remote_db_view(&tx, op)?,
            "row_value" => apply_remote_row_value(&tx, op)?,
            _ => false,
        };

        // 记入 sync_ops 且标为 synced = 1，供中继转发但不触发客户端重复回推
        tx.execute(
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
        tx.commit()?;
        Ok(applied)
    }

    fn create_default_database(
        &self,
        parent_id: Option<Id>,
        title: String,
        icon: Option<String>,
    ) -> CoreResult<Page> {
        let db = self.create_page(CreatePageInput {
            parent_id,
            kind: PageKind::Database,
            title,
            icon: icon.or_else(|| Some("🗂️".to_string())),
            cover: None,
            style: PageStyle {
                full_width: true,
                ..Default::default()
            },
            after_id: None,
        })?;

        let ts = now_ms();
        let p_title = self.upsert_db_property(&DbProperty {
            id: Id::new(),
            database_id: db.id.clone(),
            name: "名称".to_string(),
            prop_type: PropertyType::Title,
            config: PropertyConfig::default(),
            ai_autofill: None,
            position: "a0".to_string(),
            updated_at: ts,
            hlc: self.next_hlc()?,
        })?;
        let p_status = self.upsert_db_property(&DbProperty {
            id: Id::new(),
            database_id: db.id.clone(),
            name: "状态".to_string(),
            prop_type: PropertyType::Status,
            config: PropertyConfig {
                options: vec![
                    SelectOption::new("未开始", "gray"),
                    SelectOption::new("进行中", "blue"),
                    SelectOption::new("已完成", "green"),
                ],
                ..Default::default()
            },
            ai_autofill: None,
            position: "a1".to_string(),
            updated_at: ts,
            hlc: self.next_hlc()?,
        })?;
        let p_priority = self.upsert_db_property(&DbProperty {
            id: Id::new(),
            database_id: db.id.clone(),
            name: "优先级".to_string(),
            prop_type: PropertyType::Select,
            config: PropertyConfig {
                options: vec![
                    SelectOption::new("P0 高", "red"),
                    SelectOption::new("P1 中", "yellow"),
                    SelectOption::new("P2 低", "blue"),
                ],
                ..Default::default()
            },
            ai_autofill: None,
            position: "a2".to_string(),
            updated_at: ts,
            hlc: self.next_hlc()?,
        })?;
        let p_date = self.upsert_db_property(&DbProperty {
            id: Id::new(),
            database_id: db.id.clone(),
            name: "截止日期".to_string(),
            prop_type: PropertyType::Date,
            config: PropertyConfig::default(),
            ai_autofill: None,
            position: "a3".to_string(),
            updated_at: ts,
            hlc: self.next_hlc()?,
        })?;
        let p_ai = self.upsert_db_property(&DbProperty {
            id: Id::new(),
            database_id: db.id.clone(),
            name: "AI 摘要".to_string(),
            prop_type: PropertyType::Text,
            config: PropertyConfig::default(),
            ai_autofill: Some(AiAutofillConfig {
                prompt: "用一句话总结该条目的核心目标与下一步行动".to_string(),
                auto_on_new_row: false,
            }),
            position: "a4".to_string(),
            updated_at: ts,
            hlc: self.next_hlc()?,
        })?;

        // 预置 5 视图（Table / Board / Calendar / List / Gallery）
        let views = [
            (
                "全部表格",
                DbViewType::Table,
                DbViewConfig::default(),
                "a0",
            ),
            (
                "状态看板",
                DbViewType::Board,
                DbViewConfig {
                    group_by_property_id: Some(p_status.id.clone()),
                    ..Default::default()
                },
                "a1",
            ),
            (
                "排期日历",
                DbViewType::Calendar,
                DbViewConfig {
                    date_property_id: Some(p_date.id.clone()),
                    ..Default::default()
                },
                "a2",
            ),
            (
                "精简列表",
                DbViewType::List,
                DbViewConfig::default(),
                "a3",
            ),
            (
                "卡片画廊",
                DbViewType::Gallery,
                DbViewConfig::default(),
                "a4",
            ),
        ];
        for (name, vt, cfg, pos) in views {
            self.upsert_db_view(&DbView {
                id: Id::new(),
                database_id: db.id.clone(),
                name: name.to_string(),
                view_type: vt,
                config: cfg,
                position: pos.to_string(),
                updated_at: ts,
                hlc: self.next_hlc()?,
            })?;
        }

        // 写入 3 条示范行，开箱即见 Notion 质感
        let _ = p_title;
        let _ = self.create_db_row(
            &db.id,
            "搭建本地优先知识库".to_string(),
            &[
                (
                    p_status.id.clone(),
                    PropertyValue::Status {
                        value: "已完成".into(),
                    },
                ),
                (
                    p_priority.id.clone(),
                    PropertyValue::Select {
                        value: "P0 高".into(),
                    },
                ),
                (
                    p_date.id.clone(),
                    PropertyValue::Date {
                        start: "2026-12-24".into(),
                        end: None,
                    },
                ),
                (
                    p_ai.id.clone(),
                    PropertyValue::Text {
                        value: "完成 SQLite WAL/FTS5 存储与双主题逐块编辑器。".into(),
                    },
                ),
            ],
        )?;
        let _ = self.create_db_row(
            &db.id,
            "打通多视图数据库与 AI 自动填充".to_string(),
            &[
                (
                    p_status.id.clone(),
                    PropertyValue::Status {
                        value: "进行中".into(),
                    },
                ),
                (
                    p_priority.id.clone(),
                    PropertyValue::Select {
                        value: "P0 高".into(),
                    },
                ),
                (
                    p_date.id.clone(),
                    PropertyValue::Date {
                        start: "2026-12-26".into(),
                        end: None,
                    },
                ),
                (
                    p_ai.id.clone(),
                    PropertyValue::Text {
                        value: "支持表格/看板/日历/列表/画廊与 Side Peek。".into(),
                    },
                ),
            ],
        )?;
        let _ = self.create_db_row(
            &db.id,
            "配置 Tailscale 多端实时同步".to_string(),
            &[
                (
                    p_status.id,
                    PropertyValue::Status {
                        value: "未开始".into(),
                    },
                ),
                (
                    p_priority.id,
                    PropertyValue::Select {
                        value: "P1 中".into(),
                    },
                ),
                (
                    p_date.id,
                    PropertyValue::Date {
                        start: "2026-12-28".into(),
                        end: None,
                    },
                ),
            ],
        )?;

        Ok(db)
    }

    fn list_db_properties(&self, database_id: &Id) -> CoreResult<Vec<DbProperty>> {
        let conn = self.lock_conn()?;
        list_db_properties_conn(&conn, database_id)
    }

    fn upsert_db_property(&self, prop: &DbProperty) -> CoreResult<DbProperty> {
        let conn = self.lock_conn()?;
        let mut out = prop.clone();
        out.updated_at = now_ms();
        out.hlc = self.next_hlc()?;
        let config_json = serde_json::to_string(&out.config)?;
        let ai_json = match &out.ai_autofill {
            Some(a) => Some(serde_json::to_string(a)?),
            None => None,
        };
        let payload = serde_json::to_string(&out)?;
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO db_properties (id, database_id, name, prop_type, config_json, ai_autofill_json, position, updated_at, hlc) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) \
             ON CONFLICT(id) DO UPDATE SET \
             name = excluded.name, prop_type = excluded.prop_type, config_json = excluded.config_json, \
             ai_autofill_json = excluded.ai_autofill_json, position = excluded.position, \
             updated_at = excluded.updated_at, hlc = excluded.hlc",
            params![
                out.id.as_str(),
                out.database_id.as_str(),
                out.name,
                out.prop_type.as_str(),
                config_json,
                ai_json,
                out.position,
                out.updated_at,
                out.hlc
            ],
        )?;
        insert_sync_op(
            &tx,
            "db_property",
            &out.id,
            SyncOpKind::Upsert,
            &payload,
            &out.hlc,
            out.updated_at,
        )?;
        tx.commit()?;
        Ok(out)
    }

    fn delete_db_property(&self, property_id: &Id) -> CoreResult<()> {
        let conn = self.lock_conn()?;
        let hlc = self.next_hlc()?;
        let ts = now_ms();
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM db_properties WHERE id = ?1",
            params![property_id.as_str()],
        )?;
        insert_sync_op(
            &tx,
            "db_property",
            property_id,
            SyncOpKind::Delete,
            "{}",
            &hlc,
            ts,
        )?;
        tx.commit()?;
        Ok(())
    }

    fn list_db_views(&self, database_id: &Id) -> CoreResult<Vec<DbView>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, database_id, name, view_type, config_json, position, updated_at, hlc \
             FROM db_views WHERE database_id = ?1 ORDER BY position ASC, id ASC",
        )?;
        let rows = stmt.query_map(params![database_id.as_str()], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, i64>(6)?,
                row.get::<_, String>(7)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, db_id, name, vt, cfg_json, pos, updated_at, hlc) = row?;
            let view_type = DbViewType::parse(&vt).unwrap_or(DbViewType::Table);
            let config: DbViewConfig = serde_json::from_str(&cfg_json).unwrap_or_default();
            out.push(DbView {
                id: Id::from_raw(id),
                database_id: Id::from_raw(db_id),
                name,
                view_type,
                config,
                position: pos,
                updated_at,
                hlc,
            });
        }
        Ok(out)
    }

    fn upsert_db_view(&self, view: &DbView) -> CoreResult<DbView> {
        let conn = self.lock_conn()?;
        let mut out = view.clone();
        out.updated_at = now_ms();
        out.hlc = self.next_hlc()?;
        let cfg_json = serde_json::to_string(&out.config)?;
        let payload = serde_json::to_string(&out)?;
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO db_views (id, database_id, name, view_type, config_json, position, updated_at, hlc) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) \
             ON CONFLICT(id) DO UPDATE SET \
             name = excluded.name, view_type = excluded.view_type, config_json = excluded.config_json, \
             position = excluded.position, updated_at = excluded.updated_at, hlc = excluded.hlc",
            params![
                out.id.as_str(),
                out.database_id.as_str(),
                out.name,
                out.view_type.as_str(),
                cfg_json,
                out.position,
                out.updated_at,
                out.hlc
            ],
        )?;
        insert_sync_op(
            &tx,
            "db_view",
            &out.id,
            SyncOpKind::Upsert,
            &payload,
            &out.hlc,
            out.updated_at,
        )?;
        tx.commit()?;
        Ok(out)
    }

    fn delete_db_view(&self, view_id: &Id) -> CoreResult<()> {
        let conn = self.lock_conn()?;
        let hlc = self.next_hlc()?;
        let ts = now_ms();
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM db_views WHERE id = ?1",
            params![view_id.as_str()],
        )?;
        insert_sync_op(&tx, "db_view", view_id, SyncOpKind::Delete, "{}", &hlc, ts)?;
        tx.commit()?;
        Ok(())
    }

    fn create_db_row(
        &self,
        database_id: &Id,
        title: String,
        initial_values: &[(Id, PropertyValue)],
    ) -> CoreResult<DbRow> {
        let page = self.create_page(CreatePageInput {
            parent_id: Some(database_id.clone()),
            kind: PageKind::Row,
            title,
            icon: None,
            cover: None,
            style: PageStyle::default(),
            after_id: None,
        })?;
        let mut values = HashMap::new();
        for (prop_id, val) in initial_values {
            self.set_row_value(&page.id, prop_id, val)?;
            values.insert(prop_id.clone(), val.clone());
        }
        Ok(DbRow { page, values })
    }

    fn list_db_rows(&self, database_id: &Id) -> CoreResult<Vec<DbRow>> {
        let conn = self.lock_conn()?;
        list_db_rows_conn(&conn, database_id)
    }

    fn set_row_value(
        &self,
        row_id: &Id,
        property_id: &Id,
        value: &PropertyValue,
    ) -> CoreResult<()> {
        let conn = self.lock_conn()?;
        let ts = now_ms();
        let hlc = self.next_hlc()?;
        let value_json = serde_json::to_string(value)?;
        let sync_payload = serde_json::json!({
            "row_id": row_id,
            "property_id": property_id,
            "value": value,
            "updated_at": ts,
            "hlc": &hlc
        })
        .to_string();
        let composite_id = Id::from_raw(format!("{}:{}", row_id.as_str(), property_id.as_str()));

        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO row_values (row_id, property_id, value_json, updated_at, hlc) \
             VALUES (?1, ?2, ?3, ?4, ?5) \
             ON CONFLICT(row_id, property_id) DO UPDATE SET \
             value_json = excluded.value_json, updated_at = excluded.updated_at, hlc = excluded.hlc",
            params![row_id.as_str(), property_id.as_str(), value_json, ts, hlc],
        )?;
        insert_sync_op(
            &tx,
            "row_value",
            &composite_id,
            SyncOpKind::Upsert,
            &sync_payload,
            &hlc,
            ts,
        )?;
        tx.commit()?;
        Ok(())
    }

    fn query_database(
        &self,
        database_id: &Id,
        config: &DbViewConfig,
        quick_search: Option<&str>,
    ) -> CoreResult<DatabaseQueryResult> {
        let conn = self.lock_conn()?;
        let properties = list_db_properties_conn(&conn, database_id)?;
        let raw_rows = list_db_rows_conn(&conn, database_id)?;

        // 收集所有 Relation 引用到的外部行，供 Rollup 聚合
        let mut related_rows: HashMap<Id, DbRow> = HashMap::new();
        for prop in &properties {
            if prop.prop_type == PropertyType::Relation
                && let Some(target_db_id) = &prop.config.relation_database_id
            {
                for r in list_db_rows_conn(&conn, target_db_id)? {
                    related_rows.insert(r.page.id.clone(), r);
                }
            }
        }
        // 同时允许同行库内自关联
        for r in &raw_rows {
            related_rows
                .entry(r.page.id.clone())
                .or_insert_with(|| r.clone());
        }

        Ok(execute_database_query(
            &properties,
            &raw_rows,
            &related_rows,
            config,
            quick_search,
        ))
    }
}

fn list_db_properties_conn(conn: &Connection, database_id: &Id) -> CoreResult<Vec<DbProperty>> {
    let mut stmt = conn.prepare(
        "SELECT id, database_id, name, prop_type, config_json, ai_autofill_json, position, updated_at, hlc \
         FROM db_properties WHERE database_id = ?1 ORDER BY position ASC, id ASC",
    )?;
    let rows = stmt.query_map(params![database_id.as_str()], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, Option<String>>(5)?,
            row.get::<_, String>(6)?,
            row.get::<_, i64>(7)?,
            row.get::<_, String>(8)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, db_id, name, pt, cfg_json, ai_json, pos, updated_at, hlc) = row?;
        let prop_type = PropertyType::parse(&pt).unwrap_or(PropertyType::Text);
        let config: PropertyConfig = serde_json::from_str(&cfg_json).unwrap_or_default();
        let ai_autofill: Option<AiAutofillConfig> =
            ai_json.and_then(|s| serde_json::from_str(&s).ok());
        out.push(DbProperty {
            id: Id::from_raw(id),
            database_id: Id::from_raw(db_id),
            name,
            prop_type,
            config,
            ai_autofill,
            position: pos,
            updated_at,
            hlc,
        });
    }
    Ok(out)
}

fn list_db_rows_conn(conn: &Connection, database_id: &Id) -> CoreResult<Vec<DbRow>> {
    let sql = format!(
        "{PAGE_SELECT} WHERE trashed_at IS NULL AND kind = 'row' AND parent_id = ?1 \
         ORDER BY position ASC, id ASC"
    );
    let pages = query_pages_with_param(conn, &sql, Some(database_id.as_str()))?;
    let mut out = Vec::with_capacity(pages.len());
    for page in pages {
        let mut stmt = conn.prepare(
            "SELECT property_id, value_json FROM row_values WHERE row_id = ?1",
        )?;
        let rows = stmt.query_map(params![page.id.as_str()], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut values = HashMap::new();
        for r in rows {
            let (pid, vjson) = r?;
            if let Ok(val) = serde_json::from_str::<PropertyValue>(&vjson) {
                values.insert(Id::from_raw(pid), val);
            }
        }
        out.push(DbRow { page, values });
    }
    Ok(out)
}

fn apply_remote_page(conn: &Connection, op: &SyncOp) -> CoreResult<bool> {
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

fn apply_remote_block(conn: &Connection, op: &SyncOp) -> CoreResult<bool> {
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

fn apply_remote_db_property(conn: &Connection, op: &SyncOp) -> CoreResult<bool> {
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

fn apply_remote_db_view(conn: &Connection, op: &SyncOp) -> CoreResult<bool> {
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

fn apply_remote_row_value(conn: &Connection, op: &SyncOp) -> CoreResult<bool> {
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn fts_query_escapes_special_tokens() {
        assert_eq!(build_fts_query("   "), None);
        assert_eq!(
            build_fts_query("rust -* OR \"x\""),
            Some("\"rust\" \"-*\" \"OR\" \"x\"".to_string())
        );
    }

    #[test]
    fn search_cjk_fallback_and_trash_filter() {
        let store = SqliteStore::open_in_memory("test-device-cjk").unwrap();
        let page = store
            .create_page(CreatePageInput {
                parent_id: None,
                kind: PageKind::Page,
                title: "机器学习笔记".to_string(),
                icon: None,
                cover: None,
                style: PageStyle::default(),
                after_id: None,
            })
            .unwrap();
        store
            .create_block(
                &page.id,
                None,
                None,
                BlockKind::Paragraph,
                RichText::from_plain("向量数据库与检索增强生成"),
            )
            .unwrap();

        let by_title = store.search("学习", 10).unwrap();
        assert_eq!(by_title.len(), 1);
        assert_eq!(by_title[0].page_id, page.id);
        let by_body = store.search("检索", 10).unwrap();
        assert!(!by_body.is_empty());
        assert!(by_body[0].block_id.is_some());

        // 特殊字符不触发 FTS5 语法报错
        assert!(store.search("- * \" OR", 10).is_ok());
        assert!(store.search("%", 10).is_ok());

        store.trash_page(&page.id).unwrap();
        assert!(store.search("学习", 10).unwrap().is_empty());
    }
}
