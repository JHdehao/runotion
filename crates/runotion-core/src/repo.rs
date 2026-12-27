use crate::database::{
    DatabaseQueryResult, DbProperty, DbRow, DbView, DbViewConfig, PropertyValue,
};
use crate::error::CoreResult;
use crate::id::{Hlc, Id};
use crate::model::{
    AiMessageRecord, AiThread, Block, BlockKind, Page, PageCover, PageKind, PageStyle, RichText,
    SearchHit, SyncOp, TxRecord, TxSource,
};
use rusqlite::Connection;
use std::path::Path;
use std::sync::Mutex;

pub const SCHEMA_SQL: &str = include_str!("schema.sql");

/// 创建页面参数
#[derive(Clone, Debug)]
pub struct CreatePageInput {
    pub parent_id: Option<Id>,
    pub kind: PageKind,
    pub title: String,
    pub icon: Option<String>,
    pub cover: Option<PageCover>,
    pub style: PageStyle,
    /// 可选插入在哪个兄弟之后（None 表示追加到末尾）
    pub after_id: Option<Id>,
}

/// 局部更新页面参数
#[derive(Clone, Debug, Default)]
pub struct UpdatePagePatch {
    pub title: Option<String>,
    pub icon: Option<Option<String>>,
    pub cover: Option<Option<PageCover>>,
    pub style: Option<PageStyle>,
    pub is_favorite: Option<bool>,
}

/// 统一存储契约（所有 UI / Agent / Sync 均通过本 Trait 操作领域数据）
pub trait Store {
    fn create_page(&self, input: CreatePageInput) -> CoreResult<Page>;
    fn get_page(&self, id: &Id) -> CoreResult<Page>;
    fn update_page(&self, id: &Id, patch: UpdatePagePatch) -> CoreResult<Page>;
    /// 列出同一父节点下的活跃页面（按 position 升序）
    fn list_children(&self, parent_id: Option<&Id>) -> CoreResult<Vec<Page>>;
    /// 列出全部未进回收站的页面（供侧栏树构建，按 position 升序）
    fn list_all_active_pages(&self) -> CoreResult<Vec<Page>>;
    fn list_favorites(&self) -> CoreResult<Vec<Page>>;
    fn list_trash(&self) -> CoreResult<Vec<Page>>;
    fn move_page(
        &self,
        id: &Id,
        new_parent_id: Option<&Id>,
        new_position: String,
    ) -> CoreResult<Page>;
    fn trash_page(&self, id: &Id) -> CoreResult<()>;
    fn restore_page(&self, id: &Id) -> CoreResult<Page>;
    fn purge_page(&self, id: &Id) -> CoreResult<()>;

    fn list_blocks(&self, page_id: &Id) -> CoreResult<Vec<Block>>;
    fn upsert_block(&self, block: &Block) -> CoreResult<Block>;
    fn create_block(
        &self,
        page_id: &Id,
        parent_block_id: Option<Id>,
        after_block_id: Option<&Id>,
        kind: BlockKind,
        content: RichText,
    ) -> CoreResult<Block>;
    fn delete_block(&self, block_id: &Id) -> CoreResult<()>;
    /// 原子替换整页块列表并同步刷新 FTS5 索引 + 记录 sync_ops
    fn replace_page_blocks(&self, page_id: &Id, blocks: &[Block]) -> CoreResult<()>;

    /// FTS5 毫秒级全文检索（覆盖页面标题与块正文）
    fn search(&self, query: &str, limit: usize) -> CoreResult<Vec<SearchHit>>;

    /// 记录可撤销事务（用户编辑或 AI 批量操控）
    fn record_tx(
        &self,
        source: TxSource,
        summary: String,
        undo_payload_json: String,
        redo_payload_json: String,
    ) -> CoreResult<TxRecord>;
    fn pop_undo(&self) -> CoreResult<Option<TxRecord>>;
    fn pop_redo(&self) -> CoreResult<Option<TxRecord>>;

    /// 列出未同步的多端增量操作（Phase 4 消费）
    fn list_pending_sync_ops(&self, limit: usize) -> CoreResult<Vec<SyncOp>>;
    /// 按游标增量拉取全部本地操作（供 `runotion-syncd` 服务端分发）
    fn list_sync_ops_since(&self, after_hlc: &str, limit: usize) -> CoreResult<Vec<SyncOp>>;
    /// 标记已成功推送到中继服务的操作
    fn mark_sync_ops_synced(&self, op_ids: &[Id]) -> CoreResult<()>;
    /// 按 HLC Last-Write-Wins 幂等应用一条远端同步操作（不重复产生 sync_ops）
    /// 返回 `Ok(true)` 表示应用了更新，`Ok(false)` 表示本地 HLC 更新而被丢弃
    fn apply_remote_sync_op(&self, op: &SyncOp) -> CoreResult<bool>;

    /// Phase 3 数据库引擎 CRUD 与查询
    fn create_default_database(
        &self,
        parent_id: Option<Id>,
        title: String,
        icon: Option<String>,
    ) -> CoreResult<Page>;
    fn list_db_properties(&self, database_id: &Id) -> CoreResult<Vec<DbProperty>>;
    fn upsert_db_property(&self, prop: &DbProperty) -> CoreResult<DbProperty>;
    fn delete_db_property(&self, property_id: &Id) -> CoreResult<()>;
    fn list_db_views(&self, database_id: &Id) -> CoreResult<Vec<DbView>>;
    fn upsert_db_view(&self, view: &DbView) -> CoreResult<DbView>;
    fn delete_db_view(&self, view_id: &Id) -> CoreResult<()>;
    fn create_db_row(
        &self,
        database_id: &Id,
        title: String,
        initial_values: &[(Id, PropertyValue)],
    ) -> CoreResult<DbRow>;
    fn list_db_rows(&self, database_id: &Id) -> CoreResult<Vec<DbRow>>;
    fn set_row_value(
        &self,
        row_id: &Id,
        property_id: &Id,
        value: &PropertyValue,
    ) -> CoreResult<()>;
    fn query_database(
        &self,
        database_id: &Id,
        config: &DbViewConfig,
        quick_search: Option<&str>,
    ) -> CoreResult<DatabaseQueryResult>;

    /// 批量追加顶层块（默认逐块调用 `create_block`，存储层可覆盖为单事务批量写入）
    fn create_blocks_append(
        &self,
        page_id: &Id,
        blocks: &[(BlockKind, RichText)],
    ) -> CoreResult<Vec<Block>> {
        let mut out = Vec::with_capacity(blocks.len());
        let mut last: Option<Id> = None;
        for (kind, content) in blocks {
            let block =
                self.create_block(page_id, None, last.as_ref(), kind.clone(), content.clone())?;
            last = Some(block.id.clone());
            out.push(block);
        }
        Ok(out)
    }

    /// 批量创建数据库行（默认逐行调用 `create_db_row`，存储层可覆盖为单事务批量写入）
    fn create_db_rows(
        &self,
        database_id: &Id,
        rows: &[(String, Vec<(Id, PropertyValue)>)],
    ) -> CoreResult<usize> {
        for (title, values) in rows {
            self.create_db_row(database_id, title.clone(), values)?;
        }
        Ok(rows.len())
    }

    /// Phase 2 内置 AI 会话与消息持久化
    fn upsert_ai_thread(&self, thread: &AiThread) -> CoreResult<AiThread>;
    fn list_ai_threads(&self, limit: usize) -> CoreResult<Vec<AiThread>>;
    fn delete_ai_thread(&self, thread_id: &Id) -> CoreResult<()>;
    fn append_ai_message(&self, msg: &AiMessageRecord) -> CoreResult<AiMessageRecord>;
    fn list_ai_messages(&self, thread_id: &Id) -> CoreResult<Vec<AiMessageRecord>>;

    /// 本地应用偏好与模型路由配置（JSON 字符串）
    fn get_pref(&self, key: &str) -> CoreResult<Option<String>>;
    fn set_pref(&self, key: &str, value_json: &str) -> CoreResult<()>;

    /// 首次启动空库时写入默认欢迎与入门工作区（幂等：已有页面时直接返回现有列表）
    fn seed_welcome_if_empty(&self) -> CoreResult<Vec<Page>>;
}

/// 基于 SQLite WAL + FTS5 的本地优先实现（由 P1-2 任务单补全完整实现）
pub struct SqliteStore {
    #[allow(dead_code)]
    pub(crate) conn: Mutex<Connection>,
    #[allow(dead_code)]
    pub(crate) clock: Mutex<Hlc>,
}

impl SqliteStore {
    fn init_connection(conn: Connection, device_id: &str) -> CoreResult<Self> {
        // 多连接/多进程（桌面端 + runotion-syncd）并发写时等待锁释放，避免瞬时 SQLITE_BUSY
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch(SCHEMA_SQL)?;
        // 为旧库回填 FTS 行号映射（幂等；新库为空查询零开销）
        conn.execute(
            "INSERT OR REPLACE INTO search_entity_rowid (entity_key, page_id, fts_rowid) \
             SELECT CASE WHEN block_id = '' THEN 'page:' || page_id ELSE 'block:' || block_id END, \
                    page_id, rowid \
             FROM search_fts ORDER BY rowid ASC",
            [],
        )?;
        let mut clock = Hlc::new(device_id);
        // 用库内（含 sync_ops 与实体表）已持久化的最大 HLC 推进本地时钟，
        // 避免重启或时钟回拨后生成比历史/远端更小的 HLC 导致 LWW 丢失编辑。
        let max_hlc: Option<String> = conn
            .query_row(
                "SELECT MAX(hlc) FROM ( \
                    SELECT hlc FROM sync_ops \
                    UNION ALL SELECT hlc FROM pages \
                    UNION ALL SELECT hlc FROM blocks \
                    UNION ALL SELECT hlc FROM db_properties \
                    UNION ALL SELECT hlc FROM db_views \
                    UNION ALL SELECT hlc FROM row_values \
                    UNION ALL SELECT hlc FROM deferred_sync_ops \
                    UNION ALL SELECT hlc FROM sync_tombstones \
                 )",
                [],
                |r| r.get(0),
            )
            .ok()
            .flatten();
        if let Some(remote) = max_hlc.as_deref().and_then(Hlc::from_lex_string) {
            clock.observe(&remote, crate::id::now_ms());
        }
        Ok(Self {
            conn: Mutex::new(conn),
            clock: Mutex::new(clock),
        })
    }

    pub fn open(path: impl AsRef<Path>, device_id: impl Into<String>) -> CoreResult<Self> {
        let conn = Connection::open(path)?;
        Self::init_connection(conn, &device_id.into())
    }

    pub fn open_in_memory(device_id: impl Into<String>) -> CoreResult<Self> {
        let conn = Connection::open_in_memory()?;
        Self::init_connection(conn, &device_id.into())
    }

    /// 将远端操作携带的 HLC 融合进本地逻辑时钟，保证后续本地生成的 HLC 严格领先。
    pub(crate) fn observe_hlc(&self, raw: &str) {
        let Some(remote) = Hlc::from_lex_string(raw) else {
            return;
        };
        if let Ok(mut clock) = self.clock.lock() {
            clock.observe(&remote, crate::id::now_ms());
        }
    }

    pub fn next_hlc(&self) -> CoreResult<String> {
        let mut clock = self
            .clock
            .lock()
            .map_err(|_| crate::error::CoreError::Conflict("clock lock poisoned".to_string()))?;
        Ok(clock.tick(crate::id::now_ms()).to_lex_string())
    }
}
