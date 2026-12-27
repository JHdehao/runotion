    use super::*;
    use crate::protocol::{PullRequest, PullResponse, SyncConfig};
    use runotion_core::Store;
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use runotion_core::{
        BlockKind, CreatePageInput, Id, PageKind, PageStyle, RichText, SyncOpKind,
    };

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
    fn non_loopback_bind_without_token_is_rejected() {
        assert!(validate_bind_token("127.0.0.1:8788", "").is_ok());
        assert!(validate_bind_token("127.0.0.1:8788", "   ").is_ok());
        assert!(validate_bind_token("[::1]:8788", "").is_ok());
        assert!(validate_bind_token("localhost:8788", "").is_ok());
        assert!(validate_bind_token("0.0.0.0:8788", "").is_err());
        assert!(validate_bind_token("0.0.0.0:8788", "  ").is_err());
        assert!(validate_bind_token("[::]:8788", "").is_err());
        assert!(validate_bind_token("192.168.1.5:8788", "").is_err());
        assert!(validate_bind_token("192.168.1.5:8788", "secret").is_ok());

        // spawn 层同样拒绝无鉴权的非回环监听
        let store = Arc::new(SqliteStore::open_in_memory("sec-bind").unwrap());
        let err = SyncServer::spawn(
            store,
            SyncServerConfig {
                bind_addr: "0.0.0.0:0".into(),
                token: String::new(),
                media_dir: None,
            },
        )
        .err()
        .unwrap();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
    }

    #[test]
    fn oversized_request_line_and_headers_return_431_without_oom() {
        let store = Arc::new(SqliteStore::open_in_memory("hdr-limit").unwrap());
        let server = SyncServer::spawn(
            store,
            SyncServerConfig {
                bind_addr: "127.0.0.1:0".into(),
                token: String::new(),
                media_dir: None,
            },
        )
        .unwrap();

        // 超长 header 行
        let mut stream = TcpStream::connect(server.addr).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let big_header = format!(
            "GET /health HTTP/1.1\r\nX-Big: {}\r\n\r\n",
            "a".repeat(20_000)
        );
        stream.write_all(big_header.as_bytes()).unwrap();
        let mut resp = String::new();
        let _ = stream.read_to_string(&mut resp);
        assert!(resp.contains("431"), "expected 431, got: {resp}");

        // 超长 request line
        let mut stream2 = TcpStream::connect(server.addr).unwrap();
        stream2.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let big_line = format!("GET /{} HTTP/1.1\r\n\r\n", "a".repeat(20_000));
        stream2.write_all(big_line.as_bytes()).unwrap();
        let mut resp2 = String::new();
        let _ = stream2.read_to_string(&mut resp2);
        assert!(resp2.contains("431"), "expected 431, got: {resp2}");

        // 服务仍可正常响应
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(5)))
            .build()
            .new_agent();
        let resp = agent
            .get(&format!("{}/health", server.endpoint()))
            .call()
            .unwrap();
        assert_eq!(resp.status().as_u16(), 200);
        server.shutdown();
    }

    #[test]
    fn slow_client_does_not_block_other_connections() {
        let store = Arc::new(SqliteStore::open_in_memory("slow-client").unwrap());
        let server = SyncServer::spawn(
            store,
            SyncServerConfig {
                bind_addr: "127.0.0.1:0".into(),
                token: "tok".into(),
                media_dir: None,
            },
        )
        .unwrap();

        // 只发送半行请求并保持连接占用
        let mut slow = TcpStream::connect(server.addr).unwrap();
        slow.write_all(b"GET /health HTTP/1.1\r\nX-Partial: ").unwrap();
        slow.flush().unwrap();

        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(2)))
            .build()
            .new_agent();
        let started = std::time::Instant::now();
        let resp = agent
            .get(&format!("{}/health", server.endpoint()))
            .call()
            .unwrap();
        assert_eq!(resp.status().as_u16(), 200);
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "health check was blocked by slow client"
        );
        drop(slow);
        server.shutdown();
    }

    #[test]
    fn pull_pagination_with_limit_one_does_not_drop_equal_hlc_ops() {
        let relay = Arc::new(SqliteStore::open_in_memory("relay-pull").unwrap());
        let page = relay.create_page(mk_page_input("分页")).unwrap();
        let parent = relay
            .create_block(
                &page.id,
                None,
                None,
                BlockKind::Paragraph,
                RichText::from_plain("父"),
            )
            .unwrap();
        for i in 0..3 {
            relay
                .create_block(
                    &page.id,
                    Some(parent.id.clone()),
                    None,
                    BlockKind::Paragraph,
                    RichText::from_plain(format!("子{i}")),
                )
                .unwrap();
        }
        relay.delete_block(&parent.id).unwrap();
        let all = relay.list_sync_ops_since("", 10_000).unwrap();
        assert!(all.iter().filter(|o| o.op_kind == SyncOpKind::Delete).count() >= 4);

        let server = SyncServer::spawn(
            Arc::clone(&relay),
            SyncServerConfig {
                bind_addr: "127.0.0.1:0".into(),
                token: String::new(),
                media_dir: None,
            },
        )
        .unwrap();
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(5)))
            .build()
            .new_agent();

        let mut after_hlc = String::new();
        let mut pulled_ids = Vec::new();
        for _ in 0..100 {
            let body = serde_json::to_string(&PullRequest {
                device_id: "pager".into(),
                after_hlc: after_hlc.clone(),
                limit: 1,
            })
            .unwrap();
            let resp = agent
                .post(&format!("{}/v1/sync/pull", server.endpoint()))
                .header("Content-Type", "application/json")
                .send(body.as_bytes())
                .unwrap();
            assert_eq!(resp.status().as_u16(), 200);
            let mut resp = resp;
            let text = resp.body_mut().read_to_string().unwrap();
            let parsed: PullResponse = serde_json::from_str(&text).unwrap();
            if parsed.ops.is_empty() {
                break;
            }
            for op in &parsed.ops {
                pulled_ids.push(op.id.clone());
            }
            assert!(parsed.next_hlc > after_hlc);
            after_hlc = parsed.next_hlc;
            if !parsed.has_more && parsed.ops.is_empty() {
                break;
            }
        }
        let all_ids: Vec<Id> = all.iter().map(|o| o.id.clone()).collect();
        assert_eq!(pulled_ids, all_ids);
        server.shutdown();
    }

    #[test]
    fn media_larger_than_ureq_default_limit_downloads_atomically() {
        use crate::client::sync_once_with_media;
        let root = std::env::temp_dir().join(format!("runotion-sync-large-{}", Id::new()));
        let srv_media = root.join("server");
        let dev_a_media = root.join("dev-a");
        let dev_b_media = root.join("dev-b");
        std::fs::create_dir_all(&srv_media).unwrap();
        std::fs::create_dir_all(&dev_a_media).unwrap();
        std::fs::create_dir_all(&dev_b_media).unwrap();

        let payload = vec![7u8; 11 * 1024 * 1024];
        std::fs::write(dev_a_media.join("big.bin"), &payload).unwrap();
        let relay = Arc::new(SqliteStore::open_in_memory("relay-large").unwrap());
        let server = SyncServer::spawn(
            Arc::clone(&relay),
            SyncServerConfig {
                bind_addr: "127.0.0.1:0".into(),
                token: "tok-large".into(),
                media_dir: Some(srv_media.clone()),
            },
        )
        .unwrap();
        let dev_a = SqliteStore::open_in_memory("dev-a-large").unwrap();
        let dev_b = SqliteStore::open_in_memory("dev-b-large").unwrap();
        let page = dev_a.create_page(mk_page_input("大文件")).unwrap();
        dev_a
            .create_block(
                &page.id,
                None,
                None,
                BlockKind::File {
                    file_id: None,
                    name: "big.bin".into(),
                },
                RichText::from_plain("media/big.bin"),
            )
            .unwrap();
        let mut cfg_a = SyncConfig {
            endpoint: server.endpoint(),
            token: "tok-large".into(),
            device_id: "dev-a-large".into(),
            ..Default::default()
        };
        let s_a = sync_once_with_media(&dev_a, &mut cfg_a, Some(&dev_a_media)).unwrap();
        assert_eq!(s_a.media_uploaded, 1);

        let mut cfg_b = SyncConfig {
            endpoint: server.endpoint(),
            token: "tok-large".into(),
            device_id: "dev-b-large".into(),
            ..Default::default()
        };
        let s_b = sync_once_with_media(&dev_b, &mut cfg_b, Some(&dev_b_media)).unwrap();
        assert_eq!(s_b.media_downloaded, 1);
        assert_eq!(
            std::fs::read(dev_b_media.join("big.bin")).unwrap().len(),
            payload.len()
        );
        // 无遗留临时文件
        let leftovers: Vec<_> = std::fs::read_dir(&dev_b_media)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
        server.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn media_filename_rejects_windows_reserved_names_and_trailing_dot() {
        for bad in [
            "CON", "con", "CON.txt", "PRN", "AUX", "NUL", "COM1", "com9.log", "LPT1", "LPT9.bin",
            "file.", "abc..txt",
        ] {
            assert!(!is_safe_media_filename(bad), "should reject {bad}");
        }
        for good in ["ok.png", "com0.txt", "console.png", "a-b_c.1.png"] {
            assert!(is_safe_media_filename(good), "should accept {good}");
        }
    }

    #[test]
    fn sync_server_config_debug_redacts_token() {
        let cfg = SyncServerConfig {
            bind_addr: "127.0.0.1:8788".into(),
            token: "server-secret-token".into(),
            media_dir: None,
        };
        let debug = format!("{cfg:?}");
        assert!(!debug.contains("server-secret-token"));
        assert!(debug.contains("<redacted>"));
    }

    #[test]
    fn unauthorized_request_is_rejected_before_body_is_read() {
        let store = Arc::new(SqliteStore::open_in_memory("auth-early").unwrap());
        let server = SyncServer::spawn(
            store,
            SyncServerConfig {
                bind_addr: "127.0.0.1:0".into(),
                token: "tok-early".into(),
                media_dir: None,
            },
        )
        .unwrap();

        let mut stream = TcpStream::connect(server.addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        // 声明巨大 body 但故意不发送任何 body 字节：服务端必须先返回 401 而不是阻塞读取
        stream
            .write_all(
                b"POST /v1/sync/push HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer wrong\r\nContent-Length: 1048576\r\n\r\n",
            )
            .unwrap();
        stream.flush().unwrap();
        let started = std::time::Instant::now();
        let mut resp = String::new();
        let _ = stream.read_to_string(&mut resp);
        assert!(resp.contains("401"), "expected 401, got: {resp}");
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "auth check should not wait for request body"
        );

        // 无 Token 访问 /health 仍正常返回 200
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(2)))
            .build()
            .new_agent();
        let resp = agent
            .get(&format!("{}/health", server.endpoint()))
            .call()
            .unwrap();
        assert_eq!(resp.status().as_u16(), 200);
        server.shutdown();
    }
