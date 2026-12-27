//! 远端同步应用测试

use crate::database::PropertyValue;
use crate::error::CoreError;
use crate::id::Id;
use crate::model::{Block, BlockKind, Page, PageKind, PageStyle, RichText, SyncOp, SyncOpKind};
use crate::repo::{CreatePageInput, SqliteStore, Store};

    fn page_input(title: &str) -> CreatePageInput {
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
    fn deferred_block_waits_for_page_and_retries_idempotently() {
        let src = SqliteStore::open_in_memory("src-block").unwrap();
        let page = src.create_page(page_input("页面")).unwrap();
        let block = src
            .create_block(
                &page.id,
                None,
                None,
                BlockKind::Paragraph,
                RichText::from_plain("内容"),
            )
            .unwrap();
        let ops = src.list_sync_ops_since("", 100).unwrap();
        let page_op = ops
            .iter()
            .find(|o| o.entity_type == "page" && o.entity_id == page.id)
            .unwrap()
            .clone();
        let block_op = ops
            .iter()
            .find(|o| o.entity_type == "block" && o.entity_id == block.id)
            .unwrap()
            .clone();

        let dst = SqliteStore::open_in_memory("dst-block").unwrap();
        // 块先到：暂缓且不写入 sync_ops，不丢数据
        assert!(!dst.apply_remote_sync_op(&block_op).unwrap());
        assert!(dst.list_blocks(&page.id).unwrap().is_empty());
        assert!(matches!(dst.get_page(&page.id), Err(CoreError::NotFound { .. })));

        // 页面到达：应用页面并自动重试暂缓的块
        assert!(dst.apply_remote_sync_op(&page_op).unwrap());
        assert_eq!(dst.get_page(&page.id).unwrap().title, "页面");
        let blocks = dst.list_blocks(&page.id).unwrap();
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].id, block.id);
        assert_eq!(blocks[0].content.plain_text(), "内容");

        // 重放同一块操作：已入账，幂等跳过
        assert!(!dst.apply_remote_sync_op(&block_op).unwrap());
        assert_eq!(dst.list_blocks(&page.id).unwrap().len(), 1);
    }

    #[test]
    fn deferred_db_property_and_row_value_apply_after_dependencies() {
        let src = SqliteStore::open_in_memory("src-db").unwrap();
        let db = src
            .create_default_database(None, "任务库".into(), None)
            .unwrap();
        let props = src.list_db_properties(&db.id).unwrap();
        let status = props.iter().find(|p| p.name == "状态").unwrap();
        let row = src
            .create_db_row(
                &db.id,
                "行一".into(),
                &[(
                    status.id.clone(),
                    PropertyValue::Text {
                        value: "进行中".into(),
                    },
                )],
            )
            .unwrap();
        let ops = src.list_sync_ops_since("", 500).unwrap();
        let prop_op = ops
            .iter()
            .find(|o| o.entity_type == "db_property" && o.entity_id == status.id)
            .unwrap()
            .clone();
        let row_value_op = ops
            .iter()
            .find(|o| {
                o.entity_type == "row_value"
                    && o.payload_json.contains(row.page.id.as_str())
            })
            .unwrap()
            .clone();

        // 属性先于数据库页面到达：暂缓；页面到达后自动补上
        let dst_prop = SqliteStore::open_in_memory("dst-prop").unwrap();
        assert!(!dst_prop.apply_remote_sync_op(&prop_op).unwrap());
        assert!(dst_prop.list_db_properties(&db.id).unwrap().is_empty());
        let db_page_op = ops
            .iter()
            .find(|o| o.entity_type == "page" && o.entity_id == db.id)
            .unwrap()
            .clone();
        assert!(dst_prop.apply_remote_sync_op(&db_page_op).unwrap());
        let props_after = dst_prop.list_db_properties(&db.id).unwrap();
        assert_eq!(props_after.len(), 1);
        assert_eq!(props_after[0].id, status.id);

        // row_value 先于行页面到达：暂缓，待其余依赖操作依次应用后自动落地
        let dst_row = SqliteStore::open_in_memory("dst-row").unwrap();
        assert!(!dst_row.apply_remote_sync_op(&row_value_op).unwrap());
        for op in ops.iter().filter(|o| o.id != row_value_op.id) {
            let _ = dst_row.apply_remote_sync_op(op).unwrap();
        }
        let rows = dst_row.list_db_rows(&db.id).unwrap();
        assert!(rows.iter().any(|r| {
            r.page.id == row.page.id
                && matches!(
                    r.values.get(&status.id),
                    Some(PropertyValue::Text { value }) if value == "进行中"
                )
        }));
    }

    #[test]
    fn malformed_and_cyclic_ops_are_quarantined_without_blocking_sync() {
        let src = SqliteStore::open_in_memory("src-poison").unwrap();
        let page = src.create_page(page_input("正常页")).unwrap();
        let block = src
            .create_block(
                &page.id,
                None,
                None,
                BlockKind::Paragraph,
                RichText::from_plain("正常块"),
            )
            .unwrap();
        let ops = src.list_sync_ops_since("", 100).unwrap();
        let page_op = ops
            .iter()
            .find(|o| o.entity_type == "page" && o.entity_id == page.id)
            .unwrap()
            .clone();
        let block_op = ops
            .iter()
            .find(|o| o.entity_type == "block" && o.entity_id == block.id)
            .unwrap()
            .clone();

        let dst = SqliteStore::open_in_memory("dst-poison").unwrap();
        let poison = SyncOp {
            id: Id::new(),
            entity_type: "block".into(),
            entity_id: Id::new(),
            op_kind: SyncOpKind::Upsert,
            payload_json: "{not-valid-json".into(),
            hlc: "ffffffffffffffff-00000000-poison".into(),
            created_at: 0,
            synced: false,
        };
        // 坏载荷被隔离（返回 Ok(false)），不返回 Err
        assert!(!dst.apply_remote_sync_op(&poison).unwrap());
        // 后续正常操作照常应用
        assert!(dst.apply_remote_sync_op(&page_op).unwrap());

        // 构造自引用父块的远端块操作：必须被拒绝且不写入 blocks
        let mut cyclic_block: Block = serde_json::from_str(&block_op.payload_json).unwrap();
        cyclic_block.parent_block_id = Some(block.id.clone());
        let cyclic_op = SyncOp {
            id: Id::new(),
            entity_type: "block".into(),
            entity_id: block.id.clone(),
            op_kind: SyncOpKind::Upsert,
            payload_json: serde_json::to_string(&cyclic_block).unwrap(),
            hlc: "fffffffffffffffe-00000000-poison".into(),
            created_at: 0,
            synced: false,
        };
        assert!(!dst.apply_remote_sync_op(&cyclic_op).unwrap());
        assert!(dst.list_blocks(&page.id).unwrap().is_empty());
    }

    #[test]
    fn delete_block_terminates_on_cyclic_parent_links() {
        let store = SqliteStore::open_in_memory("cyc-blocks").unwrap();
        let page = store.create_page(page_input("循环")).unwrap();
        let b1 = Block {
            id: Id::from_raw("cyc-b1"),
            page_id: page.id.clone(),
            parent_block_id: None,
            kind: BlockKind::Paragraph,
            content: RichText::from_plain("1"),
            position: "M".into(),
            created_at: 0,
            updated_at: 0,
            hlc: "0".into(),
        };
        store.upsert_block(&b1).unwrap();
        let b2 = Block {
            id: Id::from_raw("cyc-b2"),
            page_id: page.id.clone(),
            parent_block_id: Some(b1.id.clone()),
            kind: BlockKind::Paragraph,
            content: RichText::from_plain("2"),
            position: "M".into(),
            created_at: 0,
            updated_at: 0,
            hlc: "0".into(),
        };
        store.upsert_block(&b2).unwrap();
        let mut b1_cycle = b1.clone();
        b1_cycle.parent_block_id = Some(b2.id.clone());
        store.upsert_block(&b1_cycle).unwrap();

        // 旧实现 UNION ALL 会在此递归死循环
        store.delete_block(&b1.id).unwrap();
        assert!(store.list_blocks(&page.id).unwrap().is_empty());
    }

    #[test]
    fn page_parent_is_deferred_until_present_and_root_move_clears_parent() {
        let src = SqliteStore::open_in_memory("src-parent-sync").unwrap();
        let parent = src.create_page(page_input("父页")).unwrap();
        let child_input = CreatePageInput {
            parent_id: Some(parent.id.clone()),
            kind: PageKind::Page,
            title: "子页".into(),
            icon: None,
            cover: None,
            style: PageStyle::default(),
            after_id: None,
        };
        let child = src.create_page(child_input).unwrap();
        let ops = src.list_sync_ops_since("", 500).unwrap();
        let parent_op = ops
            .iter()
            .find(|o| o.entity_type == "page" && o.entity_id == parent.id)
            .unwrap()
            .clone();
        let child_op = ops
            .iter()
            .find(|o| o.entity_type == "page" && o.entity_id == child.id)
            .unwrap()
            .clone();

        let dst = SqliteStore::open_in_memory("dst-parent-sync").unwrap();
        // 子页父依赖未到达：暂缓而不是把 parent_id 永久写成 NULL
        assert!(!dst.apply_remote_sync_op(&child_op).unwrap());
        assert!(matches!(dst.get_page(&child.id), Err(CoreError::NotFound { .. })));
        assert!(dst.apply_remote_sync_op(&parent_op).unwrap());
        assert_eq!(
            dst.get_page(&child.id).unwrap().parent_id.as_ref(),
            Some(&parent.id)
        );

        // 移回根目录（payload parent_id = None）必须真正清除本地旧父节点
        src.move_page(&child.id, None, "a0".into()).unwrap();
        let moved_ops = src.list_sync_ops_since(&child_op.hlc, 500).unwrap();
        let move_op = moved_ops
            .iter()
            .rev()
            .find(|o| o.entity_type == "page" && o.entity_id == child.id)
            .unwrap()
            .clone();
        assert!(dst.apply_remote_sync_op(&move_op).unwrap());
        assert!(dst.get_page(&child.id).unwrap().parent_id.is_none());
    }

    #[test]
    fn remote_block_delete_cleans_descendant_fts_rows() {
        let src = SqliteStore::open_in_memory("src-fts-del").unwrap();
        let page = src.create_page(page_input("搜索清理")).unwrap();
        let parent = src
            .create_block(
                &page.id,
                None,
                None,
                BlockKind::Paragraph,
                RichText::from_plain("父块关键字"),
            )
            .unwrap();
        let child = src
            .create_block(
                &page.id,
                Some(parent.id.clone()),
                None,
                BlockKind::Paragraph,
                RichText::from_plain("子块幽灵关键字"),
            )
            .unwrap();
        let ops = src.list_sync_ops_since("", 500).unwrap();
        let page_op = ops
            .iter()
            .find(|o| o.entity_type == "page" && o.entity_id == page.id)
            .unwrap()
            .clone();
        let parent_op = ops
            .iter()
            .find(|o| o.entity_type == "block" && o.entity_id == parent.id)
            .unwrap()
            .clone();
        let child_op = ops
            .iter()
            .find(|o| o.entity_type == "block" && o.entity_id == child.id)
            .unwrap()
            .clone();

        let dst = SqliteStore::open_in_memory("dst-fts-del").unwrap();
        assert!(dst.apply_remote_sync_op(&page_op).unwrap());
        assert!(dst.apply_remote_sync_op(&parent_op).unwrap());
        assert!(dst.apply_remote_sync_op(&child_op).unwrap());
        assert!(!dst.search("幽灵", 10).unwrap().is_empty());

        // 仅应用父块 Delete：级联删除子树后 FTS 也不得残留原文
        let del_op = SyncOp {
            id: Id::new(),
            entity_type: "block".into(),
            entity_id: parent.id.clone(),
            op_kind: SyncOpKind::Delete,
            payload_json: serde_json::json!({ "id": parent.id.as_str() }).to_string(),
            hlc: "ffffffffffffffff-00000000-delete".into(),
            created_at: 0,
            synced: false,
        };
        assert!(dst.apply_remote_sync_op(&del_op).unwrap());
        assert!(dst.list_blocks(&page.id).unwrap().is_empty());
        assert!(dst.search("幽灵", 10).unwrap().is_empty());

        // 已删除子孙块的迟到旧 Upsert 不得复活
        let stale_child = SyncOp {
            id: Id::new(),
            entity_type: "block".into(),
            entity_id: child.id.clone(),
            op_kind: SyncOpKind::Upsert,
            payload_json: child_op.payload_json.clone(),
            hlc: child_op.hlc.clone(),
            created_at: 0,
            synced: false,
        };
        assert!(!dst.apply_remote_sync_op(&stale_child).unwrap());
        assert!(dst.list_blocks(&page.id).unwrap().is_empty());
    }

    #[test]
    fn remote_page_cycle_is_rejected() {
        let dst = SqliteStore::open_in_memory("dst-page-cycle").unwrap();
        let a = Id::from_raw("page-a");
        let b = Id::from_raw("page-b");
        let mk_op = |id: &Id, parent: &Id, hlc: &str| SyncOp {
            id: Id::new(),
            entity_type: "page".into(),
            entity_id: id.clone(),
            op_kind: SyncOpKind::Upsert,
            payload_json: serde_json::to_string(&Page {
                id: id.clone(),
                parent_id: Some(parent.clone()),
                kind: PageKind::Page,
                title: "环".into(),
                icon: None,
                cover: None,
                style: PageStyle::default(),
                position: "a0".into(),
                is_favorite: false,
                trashed_at: None,
                created_at: 0,
                updated_at: 0,
                hlc: hlc.into(),
            })
            .unwrap(),
            hlc: hlc.into(),
            created_at: 0,
            synced: false,
        };
        assert!(!dst.apply_remote_sync_op(&mk_op(&a, &b, "0000000000000001-00000000-c")).unwrap());
        assert!(!dst.apply_remote_sync_op(&mk_op(&b, &a, "0000000000000002-00000000-c")).unwrap());
        assert!(dst.get_page(&a).is_err());
        assert!(dst.get_page(&b).is_err());
    }

    #[test]
    fn remote_upsert_payload_id_must_match_op_entity() {
        let dst = SqliteStore::open_in_memory("dst-id-mismatch").unwrap();
        let target = Id::from_raw("target-page");
        let other = Id::from_raw("other-page");
        let payload = Page {
            id: other.clone(),
            parent_id: None,
            kind: PageKind::Page,
            title: "冒名页".into(),
            icon: None,
            cover: None,
            style: PageStyle::default(),
            position: "a0".into(),
            is_favorite: false,
            trashed_at: None,
            created_at: 0,
            updated_at: 0,
            hlc: "ffffffffffffffff-00000000-id".into(),
        };
        let op = SyncOp {
            id: Id::new(),
            entity_type: "page".into(),
            entity_id: target.clone(),
            op_kind: SyncOpKind::Upsert,
            payload_json: serde_json::to_string(&payload).unwrap(),
            hlc: "ffffffffffffffff-00000000-id".into(),
            created_at: 0,
            synced: false,
        };
        assert!(!dst.apply_remote_sync_op(&op).unwrap());
        assert!(dst.get_page(&target).is_err());
        assert!(dst.get_page(&other).is_err());
        let recorded: i64 = dst
            .conn
            .lock()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM sync_ops WHERE id = ?1",
                rusqlite::params![op.id.as_str()],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(recorded, 1);
    }

    #[test]
    fn delete_tombstone_blocks_stale_upsert_resurrection() {
        let src = SqliteStore::open_in_memory("src-tombstone").unwrap();
        let page = src.create_page(page_input("待删页")).unwrap();
        let ops = src.list_sync_ops_since("", 100).unwrap();
        let page_op = ops
            .iter()
            .find(|o| o.entity_type == "page" && o.entity_id == page.id)
            .unwrap()
            .clone();
        src.purge_page(&page.id).unwrap();
        let ops_after = src.list_sync_ops_since(&page_op.hlc, 100).unwrap();
        let delete_op = ops_after
            .iter()
            .find(|o| {
                o.entity_type == "page"
                    && o.entity_id == page.id
                    && o.op_kind == SyncOpKind::Delete
            })
            .unwrap()
            .clone();

        let dst = SqliteStore::open_in_memory("dst-tombstone").unwrap();
        assert!(dst.apply_remote_sync_op(&delete_op).unwrap());
        let stale_upsert = SyncOp {
            id: Id::new(),
            entity_type: "page".into(),
            entity_id: page.id.clone(),
            op_kind: SyncOpKind::Upsert,
            payload_json: page_op.payload_json.clone(),
            hlc: page_op.hlc.clone(),
            created_at: 0,
            synced: false,
        };
        assert!(!dst.apply_remote_sync_op(&stale_upsert).unwrap());
        assert!(matches!(
            dst.get_page(&page.id),
            Err(CoreError::NotFound { .. })
        ));
    }

    #[test]
    fn transient_database_error_is_propagated_not_poisoned() {
        let store = SqliteStore::open_in_memory("transient-err").unwrap();
        let page_id = Id::from_raw("transient-page");
        let payload = Page {
            id: page_id.clone(),
            parent_id: None,
            kind: PageKind::Page,
            title: "瞬时错误页".into(),
            icon: None,
            cover: None,
            style: PageStyle::default(),
            position: "a0".into(),
            is_favorite: false,
            trashed_at: None,
            created_at: 0,
            updated_at: 0,
            hlc: "ffffffffffffffff-00000000-err".into(),
        };
        let op = SyncOp {
            id: Id::new(),
            entity_type: "page".into(),
            entity_id: page_id,
            op_kind: SyncOpKind::Upsert,
            payload_json: serde_json::to_string(&payload).unwrap(),
            hlc: "ffffffffffffffff-00000000-err".into(),
            created_at: 0,
            synced: false,
        };
        store
            .conn
            .lock()
            .unwrap()
            .execute("DROP TABLE sync_tombstones", [])
            .unwrap();
        let err = store.apply_remote_sync_op(&op).unwrap_err();
        assert!(matches!(err, CoreError::Database(_)));
        let recorded: i64 = store
            .conn
            .lock()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM sync_ops WHERE id = ?1",
                rusqlite::params![op.id.as_str()],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(recorded, 0);
    }

    #[test]
    fn block_writes_stamp_fresh_hlc_and_payload() {
        let store = SqliteStore::open_in_memory("block-hlc").unwrap();
        let page = store.create_page(page_input("块时钟")).unwrap();
        let mut block = Block {
            id: Id::new(),
            page_id: page.id.clone(),
            parent_block_id: None,
            kind: BlockKind::Paragraph,
            content: RichText::from_plain("v1"),
            position: "a0".into(),
            created_at: 1,
            updated_at: 0,
            hlc: "0".into(),
        };
        let first = store.upsert_block(&block).unwrap();
        assert_ne!(first.hlc, "0");
        assert!(first.updated_at > 0);

        block.hlc = "0".into();
        block.updated_at = 0;
        block.content = RichText::from_plain("v2");
        let second = store.upsert_block(&block).unwrap();
        assert_ne!(second.hlc, "0");
        assert_ne!(second.hlc, first.hlc);

        let mut snapshot = second.clone();
        snapshot.hlc = "0".into();
        snapshot.updated_at = 0;
        snapshot.content = RichText::from_plain("v3");
        store
            .replace_page_blocks(&page.id, &[snapshot])
            .unwrap();
        let stored = store.list_blocks(&page.id).unwrap();
        assert_eq!(stored.len(), 1);
        assert_ne!(stored[0].hlc, "0");
        assert!(stored[0].hlc > second.hlc);
        assert!(stored[0].updated_at > 0);

        let ops = store.list_sync_ops_since(&first.hlc, 100).unwrap();
        let last_op = ops
            .iter()
            .rev()
            .find(|o| {
                o.entity_type == "block"
                    && o.entity_id == block.id
                    && o.op_kind == SyncOpKind::Upsert
            })
            .unwrap();
        let payload: Block = serde_json::from_str(&last_op.payload_json).unwrap();
        assert_eq!(payload.hlc, stored[0].hlc);
        assert_eq!(last_op.hlc, stored[0].hlc);
    }
