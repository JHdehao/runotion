//! `SqliteStore` 存储层单元测试

use super::fts_search::build_fts_query;
use crate::id::{Id, now_ms};
use crate::database::PropertyValue;
use crate::model::{BlockKind, PageKind, PageStyle, RichText, SyncOp, SyncOpKind};
use crate::repo::{CreatePageInput, SqliteStore, Store};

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

fn mk_page_input(title: &str) -> CreatePageInput {
        CreatePageInput {
            parent_id: None,
            kind: PageKind::Page,
            title: title.to_string(),
            icon: None,
            cover: None,
            style: PageStyle::default(),
            after_id: None,
        }
    }

    #[test]
    fn sync_ops_pagination_never_splits_equal_hlc_group() {
        let store = SqliteStore::open_in_memory("paginate-dev").unwrap();
        let page = store.create_page(mk_page_input("分页")).unwrap();
        let parent = store
            .create_block(
                &page.id,
                None,
                None,
                BlockKind::Paragraph,
                RichText::from_plain("父块"),
            )
            .unwrap();
        for i in 0..3 {
            store
                .create_block(
                    &page.id,
                    Some(parent.id.clone()),
                    None,
                    BlockKind::Paragraph,
                    RichText::from_plain(format!("子块{i}")),
                )
                .unwrap();
        }
        // 级联删除产生多条共享同一 HLC 的 Delete 操作
        store.delete_block(&parent.id).unwrap();

        let all = store.list_sync_ops_since("", 10_000).unwrap();
        assert!(all.len() >= 8);

        let mut cursor = String::new();
        let mut collected = Vec::new();
        let mut max_batch = 0usize;
        for _ in 0..100 {
            let batch = store.list_sync_ops_since(&cursor, 1).unwrap();
            if batch.is_empty() {
                break;
            }
            let last_hlc = batch.last().unwrap().hlc.clone();
            assert!(last_hlc > cursor, "cursor must advance");
            max_batch = max_batch.max(batch.len());
            collected.extend(batch);
            cursor = last_hlc;
        }
        assert_eq!(collected.len(), all.len(), "no op may be skipped across pages");
        let collected_ids: Vec<Id> = collected.iter().map(|o| o.id.clone()).collect();
        let all_ids: Vec<Id> = all.iter().map(|o| o.id.clone()).collect();
        assert_eq!(collected_ids, all_ids);
        assert!(max_batch >= 4, "equal-HLC delete group must not be split");
    }

    #[test]
    fn seed_welcome_is_single_transaction_under_concurrency() {
        let store = std::sync::Arc::new(SqliteStore::open_in_memory("seed-conc").unwrap());
        let mut handles = Vec::new();
        for _ in 0..4 {
            let cloned = std::sync::Arc::clone(&store);
            handles.push(std::thread::spawn(move || {
                cloned.seed_welcome_if_empty().unwrap().len()
            }));
        }
        for handle in handles {
            assert_eq!(handle.join().unwrap(), 3);
        }
        let pages = store.list_all_active_pages().unwrap();
        assert_eq!(pages.len(), 3);
        let welcome = pages
            .into_iter()
            .find(|p| p.title == "欢迎使用 Runotion")
            .unwrap();
        assert_eq!(store.list_blocks(&welcome.id).unwrap().len(), 8);
        let workspace = store
            .list_all_active_pages()
            .unwrap()
            .into_iter()
            .find(|p| p.title == "个人工作台与目标")
            .unwrap();
        assert_eq!(store.list_blocks(&workspace.id).unwrap().len(), 9);
    }

    #[test]
    fn remote_hlc_is_observed_and_clock_seeded_on_reopen() {
        let dir = std::env::temp_dir().join(format!("runotion-hlc-test-{}", Id::new()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("hlc.db");
        let future_wall = (now_ms().max(0) as u64) + 3_600_000;
        let future_hlc = format!("{future_wall:016x}-00000000-remote-device");

        {
            let store = SqliteStore::open(&db_path, "local-dev").unwrap();
            let page = store.create_page(mk_page_input("远端未来页")).unwrap();
            let op = SyncOp {
                id: Id::new(),
                entity_type: "page".into(),
                entity_id: page.id.clone(),
                op_kind: SyncOpKind::Upsert,
                payload_json: serde_json::to_string(&page).unwrap(),
                hlc: future_hlc.clone(),
                created_at: now_ms(),
                synced: false,
            };
            assert!(store.apply_remote_sync_op(&op).unwrap());
            let next = store.next_hlc().unwrap();
            assert!(
                next.as_str() > future_hlc.as_str(),
                "local HLC must observe remote clock: {next} vs {future_hlc}"
            );
        }

        // 重启后必须从库内最大 HLC 续钟，不能回退到 wall clock
        {
            let reopened = SqliteStore::open(&db_path, "local-dev").unwrap();
            let next = reopened.next_hlc().unwrap();
            assert!(
                next.as_str() > future_hlc.as_str(),
                "reopen must seed clock from persisted max HLC: {next} vs {future_hlc}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

#[test]
fn busy_timeout_is_configured_on_open_and_memory_connections() {
    let mem = SqliteStore::open_in_memory("busy-mem").unwrap();
    let timeout: i64 = mem
        .conn
        .lock()
        .unwrap()
        .query_row("PRAGMA busy_timeout", [], |row| row.get(0))
        .unwrap();
    assert!(timeout >= 5000);

    let dir = std::env::temp_dir().join(format!("runotion-busy-{}", Id::new()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("busy.db");
    let file_store = SqliteStore::open(&path, "busy-file").unwrap();
    let timeout: i64 = file_store
        .conn
        .lock()
        .unwrap()
        .query_row("PRAGMA busy_timeout", [], |row| row.get(0))
        .unwrap();
    assert!(timeout >= 5000);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn trashing_all_seeded_pages_does_not_reseed() {
    let store = SqliteStore::open_in_memory("seed-trash").unwrap();
    let first = store.seed_welcome_if_empty().unwrap();
    assert!(!first.is_empty());
    for p in &first {
        store.trash_page(&p.id).unwrap();
    }
    assert!(store.seed_welcome_if_empty().unwrap().is_empty());
    assert_eq!(store.list_trash().unwrap().len(), first.len());
}

#[test]
fn search_merges_fts_hits_with_like_fallback_results() {
    let store = SqliteStore::open_in_memory("search-merge").unwrap();
    let exact = store.create_page(mk_page_input("rust")).unwrap();
    let mixed = store.create_page(mk_page_input("rust笔记")).unwrap();
    store
        .create_block(
            &mixed.id,
            None,
            None,
            BlockKind::Paragraph,
            RichText::from_plain("内容"),
        )
        .unwrap();

    let hits = store.search("rust", 10).unwrap();
    assert!(hits.iter().any(|h| h.page_id == exact.id));
    assert!(
        hits.iter().any(|h| h.page_id == mixed.id),
        "CJK mixed-script LIKE results must be merged even when FTS has hits"
    );
}

#[test]
fn create_db_row_is_atomic_when_property_is_missing() {
    let store = SqliteStore::open_in_memory("row-atomic").unwrap();
    let db = store
        .create_default_database(None, "原子库".into(), None)
        .unwrap();
    let before = store.list_db_rows(&db.id).unwrap().len();
    let bad_prop = Id::from_raw("missing-property");
    let err = store.create_db_row(
        &db.id,
        "坏行".into(),
        &[(bad_prop, PropertyValue::Text { value: "x".into() })],
    );
    assert!(err.is_err());
    assert_eq!(store.list_db_rows(&db.id).unwrap().len(), before);
    let row_pages: i64 = store
        .conn
        .lock()
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM pages WHERE parent_id = ?1 AND kind = 'row'",
            rusqlite::params![db.id.as_str()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(row_pages as usize, before);
}
