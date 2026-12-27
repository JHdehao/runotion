//! 首次启动空库默认欢迎与入门工作区种子数据（幂等）

use crate::error::CoreResult;
use crate::id::Id;
use crate::model::{BlockKind, Page, PageKind, PageStyle, RichText};
use crate::repo::{CreatePageInput, SqliteStore, Store, UpdatePagePatch};
use rusqlite::{Connection, OptionalExtension};

fn append_seed_block(
    store: &SqliteStore,
    conn: &Connection,
    page_id: &Id,
    last: &mut Option<Id>,
    kind: BlockKind,
    text: &str,
) -> CoreResult<()> {
    let block = store.create_block_conn(
        conn,
        page_id,
        None,
        last.as_ref(),
        kind,
        RichText::from_plain(text),
    )?;
    *last = Some(block.id);
    Ok(())
}


impl SqliteStore {
    pub(super) fn seed_welcome_if_empty_impl(&self) -> CoreResult<Vec<Page>> {
        {
            let conn = self.lock_conn()?;
            // 空库探测 + 全部种子写入放在同一事务与同一连接锁内，
            // 避免中途失败留下半成品或并发调用写入重复欢迎页。
            let tx = conn.unchecked_transaction()?;
            // 任意一页存在（含回收站）都视为非空库，避免用户清空/移入回收站后再次灌入种子页
            let existing: Option<i64> = tx
                .query_row("SELECT 1 FROM pages LIMIT 1", [], |row| row.get(0))
                .optional()?;
            if existing.is_some() {
                drop(tx);
                drop(conn);
                return self.list_all_active_pages();
            }

            // 1. 欢迎页
            let welcome = self.create_page_conn(
                &tx,
                CreatePageInput {
                    parent_id: None,
                    kind: PageKind::Page,
                    title: "欢迎使用 Runotion".to_string(),
                    icon: Some("👋".to_string()),
                    cover: None,
                    style: PageStyle::default(),
                    after_id: None,
                },
            )?;
            let mut last = None;
            append_seed_block(
                self,
                &tx,
                &welcome.id,
                &mut last,
                BlockKind::Heading { level: 1 },
                "欢迎使用 Runotion",
            )?;
            append_seed_block(
                self,
                &tx,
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
                &tx,
                &welcome.id,
                &mut last,
                BlockKind::Paragraph,
                "从这里开始，试试用 Markdown 快捷输入创建内容：按 Tab 缩进列表，按 Enter 拆分新块，按 Ctrl/Cmd + K 搜索全文。",
            )?;
            append_seed_block(
                self,
                &tx,
                &welcome.id,
                &mut last,
                BlockKind::Todo { checked: true },
                "浏览这篇欢迎页，熟悉各种块类型",
            )?;
            append_seed_block(
                self,
                &tx,
                &welcome.id,
                &mut last,
                BlockKind::Todo { checked: false },
                "写下今天最重要的一件事",
            )?;
            append_seed_block(
                self,
                &tx,
                &welcome.id,
                &mut last,
                BlockKind::Quote,
                "把注意力留给真正重要的事情。",
            )?;
            append_seed_block(
                self,
                &tx,
                &welcome.id,
                &mut last,
                BlockKind::Code {
                    language: "rust".to_string(),
                },
                "let store = SqliteStore::open_in_memory(\"my-device\")?;",
            )?;
            append_seed_block(
                self,
                &tx,
                &welcome.id,
                &mut last,
                BlockKind::Paragraph,
                "点击右上角 ★ 收藏重要页面，所有内容都会自动保存。",
            )?;
            self.update_page_conn(
                &tx,
                &welcome.id,
                UpdatePagePatch {
                    is_favorite: Some(true),
                    ..Default::default()
                },
            )?;

            // 2. 个人工作台与目标
            let workspace = self.create_page_conn(
                &tx,
                CreatePageInput {
                    parent_id: None,
                    kind: PageKind::Page,
                    title: "个人工作台与目标".to_string(),
                    icon: Some("🎯".to_string()),
                    cover: None,
                    style: PageStyle::default(),
                    after_id: None,
                },
            )?;
            let mut last = None;
            append_seed_block(
                self,
                &tx,
                &workspace.id,
                &mut last,
                BlockKind::Heading { level: 1 },
                "个人工作台与目标",
            )?;
            append_seed_block(
                self,
                &tx,
                &workspace.id,
                &mut last,
                BlockKind::Paragraph,
                "用一个页面收拢近期目标与每周重点，保持专注与节奏。",
            )?;
            append_seed_block(
                self,
                &tx,
                &workspace.id,
                &mut last,
                BlockKind::Heading { level: 2 },
                "本周重点",
            )?;
            append_seed_block(
                self,
                &tx,
                &workspace.id,
                &mut last,
                BlockKind::BulletedList,
                "完成最重要的一件长期任务",
            )?;
            append_seed_block(
                self,
                &tx,
                &workspace.id,
                &mut last,
                BlockKind::BulletedList,
                "每天留出两小时深度工作",
            )?;
            append_seed_block(
                self,
                &tx,
                &workspace.id,
                &mut last,
                BlockKind::BulletedList,
                "周末复盘并更新下周计划",
            )?;
            append_seed_block(
                self,
                &tx,
                &workspace.id,
                &mut last,
                BlockKind::Heading { level: 2 },
                "待办",
            )?;
            append_seed_block(
                self,
                &tx,
                &workspace.id,
                &mut last,
                BlockKind::Todo { checked: false },
                "整理收件箱里的零散想法",
            )?;
            append_seed_block(
                self,
                &tx,
                &workspace.id,
                &mut last,
                BlockKind::Todo { checked: false },
                "为下周安排一次复盘",
            )?;

            // 3. 阅读与灵感笔记
            let reading = self.create_page_conn(
                &tx,
                CreatePageInput {
                    parent_id: None,
                    kind: PageKind::Page,
                    title: "阅读与灵感笔记".to_string(),
                    icon: Some("📚".to_string()),
                    cover: None,
                    style: PageStyle::default(),
                    after_id: None,
                },
            )?;
            let mut last = None;
            append_seed_block(
                self,
                &tx,
                &reading.id,
                &mut last,
                BlockKind::Heading { level: 1 },
                "阅读与灵感笔记",
            )?;
            append_seed_block(
                self,
                &tx,
                &reading.id,
                &mut last,
                BlockKind::Quote,
                "读得慢一点，想得深一点。",
            )?;
            append_seed_block(
                self,
                &tx,
                &reading.id,
                &mut last,
                BlockKind::Paragraph,
                "把书中的金句、文章里的观点与忽然闪现的灵感统一记在这里，定期整理成自己的知识体系。",
            )?;
            append_seed_block(
                self,
                &tx,
                &reading.id,
                &mut last,
                BlockKind::Heading { level: 2 },
                "灵感收集",
            )?;
            append_seed_block(
                self,
                &tx,
                &reading.id,
                &mut last,
                BlockKind::BulletedList,
                "今天读到的一句话：专注是一种选择。",
            )?;
            append_seed_block(
                self,
                &tx,
                &reading.id,
                &mut last,
                BlockKind::BulletedList,
                "可以尝试用 Runotion 写周记与读书笔记。",
            )?;

            tx.commit()?;
        }
        self.list_all_active_pages()
    }
}
