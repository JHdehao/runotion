#![allow(clippy::unwrap_used, clippy::expect_used)]

use runotion_core::{
    AiMessageRecord, AiThread, BlockKind, CoreError, CreatePageInput, DbViewConfig, FilterGroup,
    FilterOp, FilterRule, FontFamily, Id, PageCover, PageKind, PageStyle, PropertyValue, RichText,
    SqliteStore, Store, TxSource, UpdatePagePatch, position,
};

fn new_store() -> SqliteStore {
    SqliteStore::open_in_memory("test-device-1").expect("open in-memory store")
}

#[test]
fn page_crud_tree_favorites_and_trash_lifecycle() {
    let store = new_store();

    let root = store
        .create_page(CreatePageInput {
            parent_id: None,
            kind: PageKind::Page,
            title: "工作空间首页".to_string(),
            icon: Some("🏠".to_string()),
            cover: Some(PageCover::Gradient {
                id: "notion-warm".to_string(),
            }),
            style: PageStyle {
                font: FontFamily::Serif,
                small_text: false,
                full_width: true,
            },
            after_id: None,
        })
        .unwrap();

    assert_eq!(root.title, "工作空间首页");
    assert_eq!(root.style.font, FontFamily::Serif);
    assert!(root.style.full_width);
    assert!(!root.is_favorite);

    let child1 = store
        .create_page(CreatePageInput {
            parent_id: Some(root.id.clone()),
            kind: PageKind::Page,
            title: "子页 A".to_string(),
            icon: None,
            cover: None,
            style: PageStyle::default(),
            after_id: None,
        })
        .unwrap();

    let child2 = store
        .create_page(CreatePageInput {
            parent_id: Some(root.id.clone()),
            kind: PageKind::Database,
            title: "项目看板".to_string(),
            icon: Some("🗂️".to_string()),
            cover: None,
            style: PageStyle::default(),
            after_id: Some(child1.id.clone()),
        })
        .unwrap();

    let children = store.list_children(Some(&root.id)).unwrap();
    assert_eq!(children.len(), 2);
    assert_eq!(children[0].id, child1.id);
    assert_eq!(children[1].id, child2.id);

    // 更新标题与收藏
    let updated = store
        .update_page(
            &child1.id,
            UpdatePagePatch {
                title: Some("子页 A（已更新）".to_string()),
                is_favorite: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(updated.title, "子页 A（已更新）");
    assert!(updated.is_favorite);
    assert_eq!(store.list_favorites().unwrap().len(), 1);

    // 移动页面到根级并排在 root 之前
    let moved = store
        .move_page(&child1.id, None, position::before(&root.position))
        .unwrap();
    assert_eq!(moved.parent_id, None);
    let roots = store.list_children(None).unwrap();
    assert_eq!(roots[0].id, child1.id);
    assert_eq!(roots[1].id, root.id);

    // 移入回收站 → 从活跃与收藏消失 → 恢复 → 彻底删除
    store.trash_page(&child1.id).unwrap();
    assert!(store.list_favorites().unwrap().is_empty());
    assert_eq!(store.list_trash().unwrap().len(), 1);

    let restored = store.restore_page(&child1.id).unwrap();
    assert!(restored.trashed_at.is_none());
    assert!(store.list_trash().unwrap().is_empty());

    store.purge_page(&child1.id).unwrap();
    assert!(matches!(
        store.get_page(&child1.id),
        Err(CoreError::NotFound { .. })
    ));
}

#[test]
fn blocks_crud_replace_and_fts_search() {
    let store = new_store();
    let page = store
        .create_page(CreatePageInput {
            parent_id: None,
            kind: PageKind::Page,
            title: "Rust 架构笔记".to_string(),
            icon: Some("🦀".to_string()),
            cover: None,
            style: PageStyle::default(),
            after_id: None,
        })
        .unwrap();

    let b1 = store
        .create_block(
            &page.id,
            None,
            None,
            BlockKind::Heading { level: 1 },
            RichText::from_plain("离线优先同步设计"),
        )
        .unwrap();
    let b2 = store
        .create_block(
            &page.id,
            None,
            Some(&b1.id),
            BlockKind::Paragraph,
            RichText::from_plain("使用 SQLite WAL 与 HLC 实现个人多端合并"),
        )
        .unwrap();

    let list = store.list_blocks(&page.id).unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].id, b1.id);
    assert_eq!(list[1].id, b2.id);

    // FTS5 检索命中标题与正文
    let hits = store.search("SQLite", 10).unwrap();
    assert!(!hits.is_empty());
    assert_eq!(hits[0].page_id, page.id);

    let title_hits = store.search("Rust", 10).unwrap();
    assert!(!title_hits.is_empty());
    assert_eq!(title_hits[0].page_id, page.id);

    // replace_page_blocks 原子替换并刷新 FTS 索引
    let mut b2_mod = b2.clone();
    b2_mod.content = RichText::from_plain("已替换为全新的 Runotion 块引擎");
    store.replace_page_blocks(&page.id, &[b2_mod]).unwrap();

    assert_eq!(store.list_blocks(&page.id).unwrap().len(), 1);
    assert!(store.search("SQLite", 10).unwrap().is_empty());
    assert!(!store.search("Runotion", 10).unwrap().is_empty());

    // 进回收站后不再被搜索命中
    store.trash_page(&page.id).unwrap();
    assert!(store.search("Runotion", 10).unwrap().is_empty());
}

#[test]
fn tx_journal_undo_redo_and_sync_ops_recorded() {
    let store = new_store();
    let page = store
        .create_page(CreatePageInput {
            parent_id: None,
            kind: PageKind::Page,
            title: "待办".to_string(),
            icon: None,
            cover: None,
            style: PageStyle::default(),
            after_id: None,
        })
        .unwrap();

    // 写入操作必须产生待同步 sync_ops
    let ops = store.list_pending_sync_ops(50).unwrap();
    assert!(!ops.is_empty());
    assert_eq!(ops[0].entity_id, page.id);

    // 事务栈 Undo / Redo + 分叉清空 redo
    let tx1 = store
        .record_tx(
            TxSource::User,
            "改标题".to_string(),
            r#"{"title":"旧"}"#.to_string(),
            r#"{"title":"新"}"#.to_string(),
        )
        .unwrap();
    let tx2 = store
        .record_tx(
            TxSource::AiAgent {
                thread_id: Id::new(),
                summary: "AI 润色".to_string(),
            },
            "AI 润色段落".to_string(),
            r#"{"blocks":[]}"#.to_string(),
            r#"{"blocks":["a"]}"#.to_string(),
        )
        .unwrap();

    let u1 = store.pop_undo().unwrap().unwrap();
    assert_eq!(u1.id, tx2.id);
    let r1 = store.pop_redo().unwrap().unwrap();
    assert_eq!(r1.id, tx2.id);

    let _ = store.pop_undo().unwrap().unwrap();
    // 撤销后产生新事务应清空旧 redo 分支
    let tx3 = store
        .record_tx(
            TxSource::User,
            "新分支".to_string(),
            "{}".to_string(),
            "{}".to_string(),
        )
        .unwrap();
    assert!(store.pop_redo().unwrap().is_none());
    assert_eq!(store.pop_undo().unwrap().unwrap().id, tx3.id);
    assert_eq!(store.pop_undo().unwrap().unwrap().id, tx1.id);
    assert!(store.pop_undo().unwrap().is_none());
}

#[test]
fn welcome_seed_is_idempotent() {
    let store = new_store();
    let first = store.seed_welcome_if_empty().unwrap();
    assert!(first.len() >= 2);
    let second = store.seed_welcome_if_empty().unwrap();
    assert_eq!(first.len(), second.len());
    // 欢迎页自带示范块内容
    let blocks = store.list_blocks(&first[0].id).unwrap();
    assert!(!blocks.is_empty());
}

#[test]
fn ai_threads_messages_and_app_prefs_lifecycle() {
    let store = new_store();

    // 1. 线程创建与按 updated_at 倒序列表
    let t1 = store
        .upsert_ai_thread(&AiThread {
            id: Id::new(),
            title: "梳理架构笔记".to_string(),
            scope_json: r#"{"kind":"workspace"}"#.to_string(),
            created_at: 1000,
            updated_at: 1000,
        })
        .unwrap();
    let t2 = store
        .upsert_ai_thread(&AiThread {
            id: Id::new(),
            title: "总结当前页".to_string(),
            scope_json: r#"{"kind":"current_page"}"#.to_string(),
            created_at: 2000,
            updated_at: 2000,
        })
        .unwrap();
    let list = store.list_ai_threads(20).unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].id, t2.id);
    assert_eq!(list[1].id, t1.id);

    // 2. 消息追加会自动抬升线程 updated_at，并按时间正序读回
    let m1 = store
        .append_ai_message(&AiMessageRecord {
            id: Id::new(),
            thread_id: t1.id.clone(),
            role: "user".to_string(),
            content: "帮我总结核心要点".to_string(),
            meta_json: "{}".to_string(),
            tx_id: None,
            created_at: 3000,
        })
        .unwrap();
    let m2 = store
        .append_ai_message(&AiMessageRecord {
            id: Id::new(),
            thread_id: t1.id.clone(),
            role: "assistant".to_string(),
            content: "已整理 3 条核心要点".to_string(),
            meta_json: r#"{"tool_steps":["检索工作区 → 2 条命中"]}"#.to_string(),
            tx_id: None,
            created_at: 3001,
        })
        .unwrap();
    let msgs = store.list_ai_messages(&t1.id).unwrap();
    assert_eq!(msgs.len(), 2);
    assert_eq!(msgs[0].id, m1.id);
    assert_eq!(msgs[1].id, m2.id);

    // t1 被新消息顶到最前
    let reordered = store.list_ai_threads(20).unwrap();
    assert_eq!(reordered[0].id, t1.id);

    // 非法角色拒绝
    assert!(
        store
            .append_ai_message(&AiMessageRecord {
                id: Id::new(),
                thread_id: t1.id.clone(),
                role: "invalid".to_string(),
                content: "x".to_string(),
                meta_json: "{}".to_string(),
                tx_id: None,
                created_at: 3002,
            })
            .is_err()
    );

    // 删除线程自动级联清除消息
    store.delete_ai_thread(&t1.id).unwrap();
    assert!(store.list_ai_messages(&t1.id).unwrap().is_empty());
    assert_eq!(store.list_ai_threads(20).unwrap().len(), 1);

    // 3. app_prefs 读写与覆盖
    assert_eq!(store.get_pref("ai.route").unwrap(), None);
    store
        .set_pref("ai.route", r#"{"provider":"openai_compat"}"#)
        .unwrap();
    assert_eq!(
        store.get_pref("ai.route").unwrap().as_deref(),
        Some(r#"{"provider":"openai_compat"}"#)
    );
    store
        .set_pref("ai.route", r#"{"provider":"anthropic"}"#)
        .unwrap();
    assert_eq!(
        store.get_pref("ai.route").unwrap().as_deref(),
        Some(r#"{"provider":"anthropic"}"#)
    );
}

#[test]
fn database_crud_query_and_sidebar_row_isolation() {
    let store = new_store();
    let db = store
        .create_default_database(None, "产品路线图".into(), Some("🗺️".into()))
        .unwrap();
    assert_eq!(db.kind, PageKind::Database);

    // 侧栏页面列表仅含数据库本身，不展开 row 行污染侧栏
    let sidebar_pages = store.list_all_active_pages().unwrap();
    assert_eq!(sidebar_pages.len(), 1);
    assert_eq!(sidebar_pages[0].id, db.id);

    let props = store.list_db_properties(&db.id).unwrap();
    assert!(props.len() >= 5);
    let views = store.list_db_views(&db.id).unwrap();
    assert_eq!(views.len(), 5);

    let status_prop = props.iter().find(|p| p.name == "状态").unwrap();
    let rows = store.list_db_rows(&db.id).unwrap();
    assert_eq!(rows.len(), 3);

    // 筛选「进行中」
    let filtered = store
        .query_database(
            &db.id,
            &DbViewConfig {
                filter: FilterGroup {
                    rules: vec![FilterRule {
                        property_id: status_prop.id.clone(),
                        op: FilterOp::Equals,
                        value: "进行中".into(),
                    }],
                    ..Default::default()
                },
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(filtered.rows.len(), 1);

    // 更新某行状态并验证持久生效
    let target_row = &rows[2];
    store
        .set_row_value(
            &target_row.page.id,
            &status_prop.id,
            &PropertyValue::Status {
                value: "进行中".into(),
            },
        )
        .unwrap();
    let filtered2 = store
        .query_database(
            &db.id,
            &DbViewConfig {
                filter: FilterGroup {
                    rules: vec![FilterRule {
                        property_id: status_prop.id.clone(),
                        op: FilterOp::Equals,
                        value: "进行中".into(),
                    }],
                    ..Default::default()
                },
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(filtered2.rows.len(), 2);
}
