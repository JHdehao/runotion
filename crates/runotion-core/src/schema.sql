-- Runotion SQLite WAL + FTS5 Schema (Local-First, Day 1 多端同步基因)
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;
PRAGMA synchronous = NORMAL;

CREATE TABLE IF NOT EXISTS pages (
    id          TEXT PRIMARY KEY,
    parent_id   TEXT REFERENCES pages(id) ON DELETE SET NULL
                CHECK (parent_id IS NULL OR parent_id <> id),
    kind        TEXT NOT NULL CHECK (kind IN ('page', 'database', 'row')),
    title       TEXT NOT NULL DEFAULT '',
    icon        TEXT,
    cover_json  TEXT,
    style_json  TEXT NOT NULL DEFAULT '{"font":"default","small_text":false,"full_width":false}',
    position    TEXT NOT NULL,
    is_favorite INTEGER NOT NULL DEFAULT 0,
    trashed_at  INTEGER,
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL,
    hlc         TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_pages_parent_pos ON pages(parent_id, position) WHERE trashed_at IS NULL;
CREATE INDEX IF NOT EXISTS idx_pages_fav ON pages(is_favorite, updated_at DESC) WHERE trashed_at IS NULL;
CREATE INDEX IF NOT EXISTS idx_pages_trash ON pages(trashed_at DESC) WHERE trashed_at IS NOT NULL;

CREATE TABLE IF NOT EXISTS blocks (
    id              TEXT PRIMARY KEY,
    page_id         TEXT NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
    parent_block_id TEXT REFERENCES blocks(id) ON DELETE CASCADE
                    CHECK (parent_block_id IS NULL OR parent_block_id <> id),
    kind_json       TEXT NOT NULL,
    content_json    TEXT NOT NULL,
    plain_text      TEXT NOT NULL DEFAULT '',
    position        TEXT NOT NULL,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL,
    hlc             TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_blocks_page_parent_pos ON blocks(page_id, parent_block_id, position);
CREATE INDEX IF NOT EXISTS idx_blocks_parent ON blocks(parent_block_id);

-- Phase 3 数据库引擎预留表（Day 1 统一落 Schema 避免迁移碎裂）
CREATE TABLE IF NOT EXISTS db_properties (
    id               TEXT PRIMARY KEY,
    database_id      TEXT NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
    name             TEXT NOT NULL,
    prop_type        TEXT NOT NULL,
    config_json      TEXT NOT NULL DEFAULT '{}',
    ai_autofill_json TEXT,
    position         TEXT NOT NULL,
    updated_at       INTEGER NOT NULL,
    hlc              TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_db_properties_database ON db_properties(database_id);

CREATE TABLE IF NOT EXISTS row_values (
    row_id      TEXT NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
    property_id TEXT NOT NULL REFERENCES db_properties(id) ON DELETE CASCADE,
    value_json  TEXT NOT NULL,
    updated_at  INTEGER NOT NULL,
    hlc         TEXT NOT NULL,
    PRIMARY KEY (row_id, property_id)
);
CREATE INDEX IF NOT EXISTS idx_row_values_property ON row_values(property_id);

CREATE TABLE IF NOT EXISTS db_views (
    id          TEXT PRIMARY KEY,
    database_id TEXT NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    view_type   TEXT NOT NULL CHECK (view_type IN ('table', 'board', 'calendar', 'list', 'gallery')),
    config_json TEXT NOT NULL DEFAULT '{}',
    position    TEXT NOT NULL,
    updated_at  INTEGER NOT NULL,
    hlc         TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_db_views_database ON db_views(database_id);

-- SHA-256 内容寻址本地附件表
CREATE TABLE IF NOT EXISTS files (
    id         TEXT PRIMARY KEY,
    sha256     TEXT NOT NULL,
    page_id    TEXT REFERENCES pages(id) ON DELETE SET NULL,
    filename   TEXT NOT NULL,
    mime       TEXT NOT NULL,
    size_bytes INTEGER NOT NULL,
    rel_path   TEXT NOT NULL,
    created_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_files_sha256 ON files(sha256);
CREATE INDEX IF NOT EXISTS idx_files_page ON files(page_id);

-- Phase 2 内置 AI 会话持久化
CREATE TABLE IF NOT EXISTS ai_threads (
    id         TEXT PRIMARY KEY,
    title      TEXT NOT NULL DEFAULT '',
    scope_json TEXT NOT NULL DEFAULT '{"kind":"workspace"}',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS ai_messages (
    id         TEXT PRIMARY KEY,
    thread_id  TEXT NOT NULL REFERENCES ai_threads(id) ON DELETE CASCADE,
    role       TEXT NOT NULL CHECK (role IN ('user', 'assistant', 'tool')),
    content    TEXT NOT NULL,
    meta_json  TEXT NOT NULL DEFAULT '{}',
    tx_id      TEXT,
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_ai_messages_thread ON ai_messages(thread_id);

-- 事务历史日志（Undo/Redo 与 AI 一键回滚）
CREATE TABLE IF NOT EXISTS tx_journal (
    seq               INTEGER PRIMARY KEY AUTOINCREMENT,
    id                TEXT NOT NULL UNIQUE,
    source_json       TEXT NOT NULL,
    summary           TEXT NOT NULL,
    undo_payload_json TEXT NOT NULL,
    redo_payload_json TEXT NOT NULL,
    undone            INTEGER NOT NULL DEFAULT 0,
    created_at        INTEGER NOT NULL
);

-- Local-First 增量同步日志（Phase 4 消费）
CREATE TABLE IF NOT EXISTS sync_ops (
    seq          INTEGER PRIMARY KEY AUTOINCREMENT,
    id           TEXT NOT NULL UNIQUE,
    entity_type  TEXT NOT NULL,
    entity_id    TEXT NOT NULL,
    op_kind      TEXT NOT NULL CHECK (op_kind IN ('upsert', 'delete')),
    payload_json TEXT NOT NULL,
    hlc          TEXT NOT NULL,
    created_at   INTEGER NOT NULL,
    synced       INTEGER NOT NULL DEFAULT 0
);

-- 远端同步操作中因依赖（父页面/父块/数据库/属性/行）尚未到达而暂缓应用的操作，
-- 待依赖补齐后自动重试，不阻塞后续同步游标
CREATE TABLE IF NOT EXISTS deferred_sync_ops (
    id           TEXT PRIMARY KEY,
    entity_type  TEXT NOT NULL,
    entity_id    TEXT NOT NULL,
    op_kind      TEXT NOT NULL CHECK (op_kind IN ('upsert', 'delete')),
    payload_json TEXT NOT NULL,
    hlc          TEXT NOT NULL,
    created_at   INTEGER NOT NULL
);

-- 已删除实体的最高 HLC 墓碑，防止迟到/暂缓的旧 Upsert 复活已删除实体
CREATE TABLE IF NOT EXISTS sync_tombstones (
    entity_type TEXT NOT NULL,
    entity_id   TEXT NOT NULL,
    hlc         TEXT NOT NULL,
    PRIMARY KEY (entity_type, entity_id)
);

CREATE INDEX IF NOT EXISTS idx_sync_ops_pending ON sync_ops(synced, seq);

-- 本地偏好与 AI 模型配置
CREATE TABLE IF NOT EXISTS app_prefs (
    key        TEXT PRIMARY KEY,
    value_json TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);

-- 块级 + 页面标题毫秒级全文检索（FTS5）
CREATE VIRTUAL TABLE IF NOT EXISTS search_fts USING fts5(
    page_id UNINDEXED,
    block_id UNINDEXED,
    title,
    body,
    tokenize = 'unicode61 remove_diacritics 2'
);

-- FTS5 逻辑键 → rowid 映射表：让按 block/page 的刷新与删除降为 O(1) rowid 定位
CREATE TABLE IF NOT EXISTS search_entity_rowid (
    entity_key TEXT PRIMARY KEY,
    page_id    TEXT NOT NULL,
    fts_rowid  INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_search_entity_page ON search_entity_rowid(page_id);
