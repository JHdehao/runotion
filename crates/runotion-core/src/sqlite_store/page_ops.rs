//! 页面与块的基础写入操作（连接级辅助：创建/更新/批量追加）

use super::fts_search::{insert_page_fts, update_page_title_fts};
use super::{compute_page_position, fetch_page, insert_sync_op, list_blocks_conn, write_block};
use crate::editor_ops::make_block_after;
use crate::error::{CoreError, CoreResult};
use crate::id::{Id, now_ms, position};
use crate::model::{Block, BlockKind, Page, RichText, SyncOpKind};
use crate::repo::{CreatePageInput, SqliteStore, UpdatePagePatch};
use rusqlite::{Connection, params};
use std::sync::MutexGuard;

impl SqliteStore {
    pub(super) fn lock_conn(&self) -> CoreResult<MutexGuard<'_, Connection>> {
        self.conn
            .lock()
            .map_err(|_| CoreError::Conflict("connection lock poisoned".to_string()))
    }

    /// 在已持有的连接/事务上创建页面（不自行加锁或开启事务，供种子数据单事务复用）
    pub(super) fn create_page_conn(
        &self,
        conn: &Connection,
        input: CreatePageInput,
    ) -> CoreResult<Page> {
        let pos = compute_page_position(conn, input.parent_id.as_ref(), input.after_id.as_ref())?;
        self.create_page_row_conn(conn, input, pos)
    }

    /// 使用调用方预计算的 position 写入页面（批量导入时避免逐行扫描兄弟节点）
    pub(super) fn create_page_row_conn(
        &self,
        conn: &Connection,
        input: CreatePageInput,
        pos: String,
    ) -> CoreResult<Page> {
        let ts = now_ms();
        let hlc = self.next_hlc()?;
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

        conn.execute(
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
        insert_page_fts(conn, &page.id, &page.title)?;
        insert_sync_op(
            conn,
            "page",
            &page.id,
            SyncOpKind::Upsert,
            &payload,
            &page.hlc,
            ts,
        )?;
        Ok(page)
    }

    /// 批量追加顶层块：单连接锁 + 单事务 + 一次性读取现有块，避免 O(N^2) 扫描
    pub(super) fn create_blocks_append_impl(
        &self,
        page_id: &Id,
        blocks: &[(BlockKind, RichText)],
    ) -> CoreResult<Vec<Block>> {
        if blocks.is_empty() {
            return Ok(Vec::new());
        }
        let conn = self.lock_conn()?;
        let tx = conn.unchecked_transaction()?;
        let existing = list_blocks_conn(&tx, page_id)?;
        let mut next_pos = existing
            .iter()
            .filter(|b| b.parent_block_id.is_none())
            .max_by(|a, b| {
                a.position
                    .cmp(&b.position)
                    .then_with(|| a.id.cmp(&b.id))
            })
            .map(|b| position::after(&b.position))
            .unwrap_or_else(position::first);
        let mut out = Vec::with_capacity(blocks.len());
        for (kind, content) in blocks {
            let ts = now_ms();
            let hlc = self.next_hlc()?;
            let block = Block {
                id: Id::new(),
                page_id: page_id.clone(),
                parent_block_id: None,
                kind: kind.clone(),
                content: content.clone(),
                position: next_pos.clone(),
                created_at: ts,
                updated_at: ts,
                hlc,
            };
            write_block(&tx, &block)?;
            next_pos = position::after(&block.position);
            out.push(block);
        }
        tx.commit()?;
        Ok(out)
    }

    /// 在已持有的连接/事务上更新页面（不自行加锁或开启事务）
    pub(super) fn update_page_conn(
        &self,
        conn: &Connection,
        id: &Id,
        patch: UpdatePagePatch,
    ) -> CoreResult<Page> {
        let mut page = fetch_page(conn, id)?;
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

        conn.execute(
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
            update_page_title_fts(conn, id, &page.title)?;
        }
        insert_sync_op(conn, "page", id, SyncOpKind::Upsert, &payload, &page.hlc, ts)?;
        Ok(page)
    }

    /// 在已持有的连接/事务上追加块（不自行加锁或开启事务）
    pub(super) fn create_block_conn(
        &self,
        conn: &Connection,
        page_id: &Id,
        parent_block_id: Option<Id>,
        after_block_id: Option<&Id>,
        kind: BlockKind,
        content: RichText,
    ) -> CoreResult<Block> {
        let blocks = list_blocks_conn(conn, page_id)?;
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
        write_block(conn, &block)?;
        Ok(block)
    }
}
