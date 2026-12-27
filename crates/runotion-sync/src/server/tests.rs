    use super::*;
    use crate::client::{SyncError, merge_remote_ops, sync_once};
    use runotion_core::Store;
    use crate::protocol::SyncConfig;
    use runotion_core::{
        BlockKind, CreatePageInput, PageKind, PageStyle, PropertyValue, RichText, UpdatePagePatch,
    };

    #[test]
    fn two_devices_sync_pages_databases_and_converge_hlc_conflicts() {
        let relay_store = Arc::new(SqliteStore::open_in_memory("relay-home").unwrap());
        let server = SyncServer::spawn(
            Arc::clone(&relay_store),
            SyncServerConfig {
                bind_addr: "127.0.0.1:0".into(),
                token: "secret-tailscale-token".into(),
                media_dir: None,
            },
        )
        .unwrap();

        let desktop = SqliteStore::open_in_memory("desktop-linux").unwrap();
        let iphone = SqliteStore::open_in_memory("iphone-16").unwrap();

        // 错误 Token 必须被 401 拦住
        let mut bad_cfg = SyncConfig {
            endpoint: server.endpoint(),
            token: "wrong-token".into(),
            device_id: "desktop-linux".into(),
            ..Default::default()
        };
        let _ = desktop
            .create_page(CreatePageInput {
                parent_id: None,
                kind: PageKind::Page,
                title: "桌面离线笔记".into(),
                icon: Some("📝".into()),
                cover: None,
                style: PageStyle::default(),
                after_id: None,
            })
            .unwrap();
        assert!(matches!(
            sync_once(&desktop, &mut bad_cfg),
            Err(SyncError::Unauthorized)
        ));

        // 正确 Token：桌面端再创建一个带行的数据库并推送到家主机
        let db = desktop
            .create_default_database(None, "同步项目库".into(), Some("🗂️".into()))
            .unwrap();
        let mut desk_cfg = SyncConfig {
            endpoint: server.endpoint(),
            token: "secret-tailscale-token".into(),
            device_id: "desktop-linux".into(),
            ..Default::default()
        };
        let s1 = sync_once(&desktop, &mut desk_cfg).unwrap();
        assert!(s1.pushed > 5);

        // iPhone 拉取同步后应完整拥有桌面页面与数据库行
        let mut ios_cfg = SyncConfig {
            endpoint: server.endpoint(),
            token: "secret-tailscale-token".into(),
            device_id: "iphone-16".into(),
            ..Default::default()
        };
        let s2 = sync_once(&iphone, &mut ios_cfg).unwrap();
        assert!(s2.applied > 5);
        assert_eq!(iphone.get_page(&db.id).unwrap().title, "同步项目库");
        assert_eq!(iphone.list_db_rows(&db.id).unwrap().len(), 3);

        // 幂等重放：再次同步零推送、零重复应用
        let s_idle = sync_once(&iphone, &mut ios_cfg).unwrap();
        assert_eq!(s_idle.pushed, 0);
        assert_eq!(s_idle.applied, 0);

        // 双端离线并发修改同一数据库第一行的标题与单元格，双向同步后收敛一致
        let props = iphone.list_db_properties(&db.id).unwrap();
        let status_prop = props.iter().find(|p| p.name == "状态").unwrap();
        let row0 = iphone.list_db_rows(&db.id).unwrap()[0].page.id.clone();

        desktop
            .update_page(
                &row0,
                UpdatePagePatch {
                    title: Some("桌面修改版".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        std::thread::sleep(Duration::from_millis(5));
        iphone
            .update_page(
                &row0,
                UpdatePagePatch {
                    title: Some("iPhone 最新修改版".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        iphone
            .set_row_value(
                &row0,
                &status_prop.id,
                &PropertyValue::Status {
                    value: "进行中".into(),
                },
            )
            .unwrap();
        iphone
            .create_block(
                &row0,
                None,
                None,
                BlockKind::Paragraph,
                RichText::from_plain("来自 iPhone 的离线备注"),
            )
            .unwrap();

        sync_once(&desktop, &mut desk_cfg).unwrap();
        sync_once(&iphone, &mut ios_cfg).unwrap();
        sync_once(&desktop, &mut desk_cfg).unwrap();

        // 两端完全收敛为最新 HLC 版本
        assert_eq!(
            desktop.get_page(&row0).unwrap().title,
            iphone.get_page(&row0).unwrap().title
        );
        assert_eq!(desktop.get_page(&row0).unwrap().title, "iPhone 最新修改版");
        assert_eq!(desktop.list_blocks(&row0).unwrap().len(), 1);

        server.shutdown();
    }

    #[test]
    fn media_attachments_sync_bidirectionally_between_devices() {
        use crate::client::sync_once_with_media;
        use runotion_core::Id;

        let root = std::env::temp_dir().join(format!("runotion-sync-media-{}", Id::new()));
        let srv_media = root.join("server-media");
        let dev_a_media = root.join("dev-a-media");
        let dev_b_media = root.join("dev-b-media");
        std::fs::create_dir_all(&dev_a_media).unwrap();
        std::fs::create_dir_all(&dev_b_media).unwrap();

        let relay = Arc::new(SqliteStore::open_in_memory("relay-media").unwrap());
        let server = SyncServer::spawn(
            Arc::clone(&relay),
            SyncServerConfig {
                bind_addr: "127.0.0.1:0".into(),
                token: "media-token".into(),
                media_dir: Some(srv_media.clone()),
            },
        )
        .unwrap();

        let dev_a = SqliteStore::open_in_memory("dev-a").unwrap();
        let dev_b = SqliteStore::open_in_memory("dev-b").unwrap();

        let page = dev_a
            .create_page(CreatePageInput {
                parent_id: None,
                kind: PageKind::Page,
                title: "带图笔记".into(),
                icon: None,
                cover: None,
                style: PageStyle::default(),
                after_id: None,
            })
            .unwrap();
        let img_bytes = b"\x89PNG\r\n\x1a\nFAKE-PNG-PAYLOAD-12345";
        std::fs::write(dev_a_media.join("pic-01.png"), img_bytes).unwrap();
        dev_a
            .create_block(
                &page.id,
                None,
                None,
                BlockKind::Image {
                    file_id: None,
                    url: Some("media/pic-01.png".into()),
                    caption: "架构图".into(),
                    width_pct: 100,
                },
                RichText::empty(),
            )
            .unwrap();

        let mut cfg_a = SyncConfig {
            endpoint: server.endpoint(),
            token: "media-token".into(),
            device_id: "dev-a".into(),
            ..Default::default()
        };
        let s_a = sync_once_with_media(&dev_a, &mut cfg_a, Some(&dev_a_media)).unwrap();
        assert_eq!(s_a.media_uploaded, 1);
        assert_eq!(s_a.media_downloaded, 0);
        assert!(srv_media.join("pic-01.png").is_file());

        let mut cfg_b = SyncConfig {
            endpoint: server.endpoint(),
            token: "media-token".into(),
            device_id: "dev-b".into(),
            ..Default::default()
        };
        let s_b = sync_once_with_media(&dev_b, &mut cfg_b, Some(&dev_b_media)).unwrap();
        assert_eq!(s_b.media_downloaded, 1);
        assert_eq!(
            std::fs::read(dev_b_media.join("pic-01.png")).unwrap(),
            img_bytes
        );
        // 再次同步幂等：零重复上传下载
        let s_b2 = sync_once_with_media(&dev_b, &mut cfg_b, Some(&dev_b_media)).unwrap();
        assert_eq!(s_b2.media_uploaded, 0);
        assert_eq!(s_b2.media_downloaded, 0);

        server.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn media_endpoint_rejects_path_traversal_and_unauthorized() {
        use runotion_core::Id;

        assert!(is_safe_media_filename("abc-123_45.png"));
        assert!(!is_safe_media_filename("../secret.db"));
        assert!(!is_safe_media_filename("sub/file.png"));
        assert!(!is_safe_media_filename(".hidden"));
        assert!(!is_safe_media_filename(""));

        let root = std::env::temp_dir().join(format!("runotion-sync-sec-{}", Id::new()));
        let relay = Arc::new(SqliteStore::open_in_memory("relay-sec").unwrap());
        let server = SyncServer::spawn(
            Arc::clone(&relay),
            SyncServerConfig {
                bind_addr: "127.0.0.1:0".into(),
                token: "tok-sec".into(),
                media_dir: Some(root.join("media")),
            },
        )
        .unwrap();

        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .build()
            .new_agent();

        // 无 Token 访问媒体接口必须返回 401
        let unauth = agent
            .get(&format!("{}/v1/media/list", server.endpoint()))
            .call()
            .unwrap();
        assert_eq!(unauth.status().as_u16(), 401);

        // 带合法 Token 但尝试路径穿越必须返回 400
        let bad_put = agent
            .put(&format!("{}/v1/media/..%2Fevil.txt", server.endpoint()))
            .header("Authorization", "Bearer tok-sec")
            .send(b"bad".as_slice())
            .unwrap();
        assert_eq!(bad_put.status().as_u16(), 400);

        server.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn sync_recovers_idempotently_after_outage_and_skips_stale_hlc() {
        let relay_store = Arc::new(SqliteStore::open_in_memory("relay-outage").unwrap());
        let dev = SqliteStore::open_in_memory("dev-outage").unwrap();
        let p = dev
            .create_page(CreatePageInput {
                parent_id: None,
                kind: PageKind::Page,
                title: "断网离线笔记".into(),
                icon: None,
                cover: None,
                style: PageStyle::default(),
                after_id: None,
            })
            .unwrap();

        // 1) 指向不可达端口，同步失败但本地 pending ops 必须完整保留
        let mut cfg = SyncConfig {
            endpoint: "http://127.0.0.1:1".into(),
            token: "retry-tok".into(),
            device_id: "dev-outage".into(),
            ..Default::default()
        };
        assert!(matches!(sync_once(&dev, &mut cfg), Err(SyncError::Http(_))));
        assert!(!dev.list_pending_sync_ops(50).unwrap().is_empty());

        // 2) 服务恢复后重试：全部待同步操作一次性补齐并清零 pending
        let server = SyncServer::spawn(
            Arc::clone(&relay_store),
            SyncServerConfig {
                bind_addr: "127.0.0.1:0".into(),
                token: "retry-tok".into(),
                media_dir: None,
            },
        )
        .unwrap();
        cfg.endpoint = server.endpoint();
        let ok = sync_once(&dev, &mut cfg).unwrap();
        assert!(ok.pushed >= 1);
        assert!(dev.list_pending_sync_ops(50).unwrap().is_empty());
        assert_eq!(relay_store.get_page(&p.id).unwrap().title, "断网离线笔记");

        // 3) 构造旧 HLC 操作尝试覆盖新标题：必须被跳过（applied == 0, skipped == 1）
        let mut stale_op = relay_store.list_sync_ops_since("", 50).unwrap()[0].clone();
        stale_op.hlc = "0000000000000-0000-old".into();
        let report = merge_remote_ops(relay_store.as_ref(), &[stale_op]).unwrap();
        assert_eq!(report.applied, 0);
        assert_eq!(report.skipped, 1);

        server.shutdown();
    }
