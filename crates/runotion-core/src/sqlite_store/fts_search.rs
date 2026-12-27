//! SQLite FTS5 全文检索索引维护与 CJK LIKE 回退查询

use super::list_blocks_conn;
use crate::error::CoreResult;
use crate::id::Id;
use crate::model::{Block, Page, PageKind, SearchHit};
use rusqlite::{Connection, OptionalExtension, params};

fn entity_key(page_id: &Id, block_id: &str) -> String {
    if block_id.is_empty() {
        format!("page:{}", page_id.as_str())
    } else {
        format!("block:{block_id}")
    }
}

/// 写入或原地更新 FTS 行，并通过 `search_entity_rowid` 映射实现 O(1) 定位与删除
fn upsert_fts_row(
    conn: &Connection,
    page_id: &Id,
    block_id: &str,
    title: &str,
    body: &str,
) -> CoreResult<()> {
    let key = entity_key(page_id, block_id);
    let existing: Option<i64> = conn
        .query_row(
            "SELECT fts_rowid FROM search_entity_rowid WHERE entity_key = ?1",
            params![key],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(rowid) = existing {
        conn.execute(
            "UPDATE search_fts SET page_id = ?2, block_id = ?3, title = ?4, body = ?5 WHERE rowid = ?1",
            params![rowid, page_id.as_str(), block_id, title, body],
        )?;
        return Ok(());
    }
    conn.execute(
        "INSERT INTO search_fts (page_id, block_id, title, body) VALUES (?1, ?2, ?3, ?4)",
        params![page_id.as_str(), block_id, title, body],
    )?;
    let rowid = conn.last_insert_rowid();
    conn.execute(
        "INSERT OR REPLACE INTO search_entity_rowid (entity_key, page_id, fts_rowid) \
         VALUES (?1, ?2, ?3)",
        params![key, page_id.as_str(), rowid],
    )?;
    Ok(())
}

pub(super) fn insert_page_fts(conn: &Connection, page_id: &Id, title: &str) -> CoreResult<()> {
    upsert_fts_row(conn, page_id, "", title, "")
}

pub(super) fn update_page_title_fts(conn: &Connection, page_id: &Id, title: &str) -> CoreResult<()> {
    upsert_fts_row(conn, page_id, "", title, "")
}

pub(super) fn delete_page_fts(conn: &Connection, page_id: &Id) -> CoreResult<()> {
    let rowids: Vec<i64> = {
        let mut stmt = conn.prepare(
            "SELECT fts_rowid FROM search_entity_rowid WHERE page_id = ?1",
        )?;
        let mapped = stmt.query_map(params![page_id.as_str()], |row| row.get(0))?;
        let mut ids = Vec::new();
        for row in mapped {
            ids.push(row?);
        }
        ids
    };
    for rowid in rowids {
        conn.execute("DELETE FROM search_fts WHERE rowid = ?1", params![rowid])?;
    }
    conn.execute(
        "DELETE FROM search_entity_rowid WHERE page_id = ?1",
        params![page_id.as_str()],
    )?;
    Ok(())
}

pub(super) fn refresh_block_fts(conn: &Connection, block: &Block, page_active: bool) -> CoreResult<()> {
    delete_block_fts_by_block(conn, &block.id)?;
    if page_active {
        upsert_fts_row(
            conn,
            &block.page_id,
            block.id.as_str(),
            "",
            &block.content.plain_text(),
        )?;
    }
    Ok(())
}

pub(super) fn delete_block_fts_by_block(
    conn: &Connection,
    block_id: &Id,
) -> CoreResult<()> {
    let key = format!("block:{}", block_id.as_str());
    let existing: Option<i64> = conn
        .query_row(
            "SELECT fts_rowid FROM search_entity_rowid WHERE entity_key = ?1",
            params![key],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(rowid) = existing {
        conn.execute("DELETE FROM search_fts WHERE rowid = ?1", params![rowid])?;
        conn.execute(
            "DELETE FROM search_entity_rowid WHERE entity_key = ?1",
            params![key],
        )?;
    }
    Ok(())
}

pub(super) fn rebuild_page_fts(conn: &Connection, page: &Page) -> CoreResult<()> {
    delete_page_fts(conn, &page.id)?;
    if page.trashed_at.is_some() {
        return Ok(());
    }
    insert_page_fts(conn, &page.id, &page.title)?;
    for block in list_blocks_conn(conn, &page.id)? {
        upsert_fts_row(
            conn,
            &block.page_id,
            block.id.as_str(),
            "",
            &block.content.plain_text(),
        )?;
    }
    Ok(())
}


pub(super) fn build_fts_query(raw: &str) -> Option<String> {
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

pub(super) fn search_fts(conn: &Connection, fts_query: &str, limit: usize) -> CoreResult<Vec<SearchHit>> {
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

pub(super) fn search_like(conn: &Connection, query: &str, limit: usize) -> CoreResult<Vec<SearchHit>> {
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

