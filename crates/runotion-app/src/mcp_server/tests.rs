use super::*;
use serde_json::{Value, json};
use runotion_core::Store;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicUsize, Ordering};

fn post_json(endpoint: &str, payload: &Value) -> Value {
    let addr = endpoint
        .strip_prefix("http://")
        .unwrap()
        .split('/')
        .next()
        .unwrap();
    let body = payload.to_string();
    let req = format!(
        "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    let raw = raw_request(addr, &req);
    let (_, json_body) = raw.split_once("\r\n\r\n").unwrap();
    serde_json::from_str(json_body).unwrap()
}

fn raw_request(addr: &str, req: &str) -> String {
    let mut s = TcpStream::connect(addr).unwrap();
    s.write_all(req.as_bytes()).unwrap();
    let mut raw = String::new();
    s.read_to_string(&mut raw).unwrap();
    raw
}

fn raw_addr(endpoint: &str) -> &str {
    endpoint
        .strip_prefix("http://")
        .unwrap()
        .split('/')
        .next()
        .unwrap()
}

fn test_server() -> (Arc<SqliteStore>, McpServer) {
    let store = Arc::new(SqliteStore::open_in_memory("mcp-sec-test").unwrap());
    let _ = store.seed_welcome_if_empty().unwrap();
    let server = McpServer::spawn(Arc::clone(&store), "127.0.0.1:0", None).unwrap();
    (store, server)
}

#[test]
fn mcp_cors_origin_host_and_content_type_hardening() {
    let (_store, server) = test_server();
    let addr = raw_addr(&server.endpoint);
    let body = json!({"jsonrpc":"2.0","id":1,"method":"ping","params":{}}).to_string();

    // 1) 恶意站点 Origin 被拒绝且不返回任何 CORS 通配头
    let evil = format!(
        "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nOrigin: https://evil.example\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    let resp = raw_request(addr, &evil);
    assert!(resp.starts_with("HTTP/1.1 403"), "resp={resp}");
    assert!(!resp.contains("Access-Control-Allow-Origin"));

    // 2) 可信源被回显（非通配符）
    let trusted = format!(
        "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nOrigin: tauri://localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    let resp = raw_request(addr, &trusted);
    assert!(resp.starts_with("HTTP/1.1 200"), "resp={resp}");
    assert!(resp.contains("Access-Control-Allow-Origin: tauri://localhost"));
    assert!(!resp.contains("Access-Control-Allow-Origin: *"));

    // 3) text/plain 简单请求（可绕过预检）被拒绝
    let simple = format!(
        "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    let resp = raw_request(addr, &simple);
    assert!(resp.starts_with("HTTP/1.1 415"), "resp={resp}");

    // 4) DNS rebinding：非环回 Host 被拒绝
    let rebinding = format!(
        "POST /mcp HTTP/1.1\r\nHost: evil.example:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        addr.rsplit(':').next().unwrap(),
        body.len(),
        body
    );
    let resp = raw_request(addr, &rebinding);
    assert!(resp.starts_with("HTTP/1.1 403"), "resp={resp}");

    // 5) OPTIONS 预检：可信源返回 204 + 回显，恶意源 403
    let port = addr.rsplit(':').next().unwrap();
    let preflight_evil = format!(
        "OPTIONS /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: https://evil.example\r\nAccess-Control-Request-Method: POST\r\nConnection: close\r\n\r\n"
    );
    let resp = raw_request(addr, &preflight_evil);
    assert!(resp.starts_with("HTTP/1.1 403"), "resp={resp}");
    let preflight_ok = format!(
        "OPTIONS /mcp HTTP/1.1\r\nHost: localhost:{port}\r\nOrigin: http://localhost:1420\r\nAccess-Control-Request-Method: POST\r\nConnection: close\r\n\r\n"
    );
    let resp = raw_request(addr, &preflight_ok);
    assert!(resp.starts_with("HTTP/1.1 204"), "resp={resp}");
    assert!(resp.contains("Access-Control-Allow-Origin: http://localhost:1420"));
}

#[test]
fn mcp_refuses_non_loopback_bind() {
    let store = Arc::new(SqliteStore::open_in_memory("mcp-bind-test").unwrap());
    assert!(McpServer::spawn(store, "0.0.0.0:0", None).is_err());
}

#[test]
fn mcp_rejects_oversized_request_line_headers_and_body() {
    let (_store, server) = test_server();
    let addr = raw_addr(&server.endpoint);
    let port = addr.rsplit(':').next().unwrap();

    // 1) 超长请求行 -> 431
    let long_line = format!("GET /{} HTTP/1.1\r\nHost: {addr}\r\n\r\n", "a".repeat(9_000));
    let resp = raw_request(addr, &long_line);
    assert!(resp.starts_with("HTTP/1.1 431"), "resp={resp}");

    // 2) 超长 Header 行 -> 431
    let long_header = format!(
        "GET /health HTTP/1.1\r\nHost: {addr}\r\nX-Test: {}\r\n\r\n",
        "b".repeat(9_000)
    );
    let resp = raw_request(addr, &long_header);
    assert!(resp.starts_with("HTTP/1.1 431"), "resp={resp}");

    // 3) Header 条数超限 -> 431
    let mut too_many = format!("GET /health HTTP/1.1\r\nHost: {addr}\r\n");
    for i in 0..70 {
        too_many.push_str(&format!("X-H{i}: v\r\n"));
    }
    too_many.push_str("\r\n");
    let resp = raw_request(addr, &too_many);
    assert!(resp.starts_with("HTTP/1.1 431"), "resp={resp}");

    // 4) Header 总量超限 -> 431
    let mut total = format!("GET /health HTTP/1.1\r\nHost: {addr}\r\n");
    for i in 0..8 {
        total.push_str(&format!("X-Big{i}: {}\r\n", "c".repeat(5_000)));
    }
    total.push_str("\r\n");
    let resp = raw_request(addr, &total);
    assert!(resp.starts_with("HTTP/1.1 431"), "resp={resp}");

    // 5) 声明 Body 超过 2 MiB -> 413，且无需发送实际 Body 即可立即拒绝
    let oversized = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        2 * 1024 * 1024 + 1
    );
    let resp = raw_request(addr, &oversized);
    assert!(resp.starts_with("HTTP/1.1 413"), "resp={resp}");

    // 6) 非法 Content-Length -> 400
    let bad_len = format!(
        "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: nope\r\nConnection: close\r\n\r\n"
    );
    let resp = raw_request(addr, &bad_len);
    assert!(resp.starts_with("HTTP/1.1 400"), "resp={resp}");
}

#[test]
fn mcp_serves_concurrent_requests_while_slow_client_holds_connection() {
    let (_store, server) = test_server();
    let addr = raw_addr(&server.endpoint);
    // 慢客户端保持连接但不发送完整请求：不应阻塞其它客户端的 ping
    let _slow = TcpStream::connect(addr).unwrap();
    let ping = post_json(
        &server.endpoint,
        &json!({"jsonrpc":"2.0","id":1,"method":"ping","params":{}}),
    );
    assert_eq!(ping["result"], json!({}));
}

#[test]
fn mcp_server_initialize_list_and_call_tools() {
    let store = Arc::new(SqliteStore::open_in_memory("mcp-test").unwrap());
    let _ = store.seed_welcome_if_empty().unwrap();
    let writes = Arc::new(AtomicUsize::new(0));
    let writes_cb = Arc::clone(&writes);
    let server = McpServer::spawn(
        Arc::clone(&store),
        "127.0.0.1:0",
        Some(Arc::new(move || {
            writes_cb.fetch_add(1, Ordering::SeqCst);
        })),
    )
    .unwrap();

    // 1. initialize
    let init = post_json(
        &server.endpoint,
        &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
    );
    assert_eq!(init["result"]["serverInfo"]["name"], "runotion");

    // 2. tools/list
    let list = post_json(
        &server.endpoint,
        &json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}),
    );
    let tools = list["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 12);

    // 3. tools/call create_page + 触发 on_write 回调
    let created = post_json(
        &server.endpoint,
        &json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "create_page",
                "arguments": {
                    "title": "MCP 创建测试页",
                    "blocks": [{"kind": "paragraph", "text": "Hello from MCP"}]
                }
            }
        }),
    );
    assert_eq!(created["result"]["isError"], false);
    assert_eq!(writes.load(Ordering::SeqCst), 1);

    // 4. tools/call search_workspace 命中刚创建的页面
    let search = post_json(
        &server.endpoint,
        &json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "search_workspace",
                "arguments": {"query": "MCP 创建测试页"}
            }
        }),
    );
    let text = search["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("MCP 创建测试页"));

    // 5. 扩展工具：query_database / upsert_database_row / export_page_markdown / list_backlinks
    let db = store
        .create_default_database(None, "MCP 数据库".into(), None)
        .unwrap();
    let added = post_json(
        &server.endpoint,
        &json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": {
                "name": "upsert_database_row",
                "arguments": {
                    "database_id": db.id,
                    "title": "MCP 新增任务",
                    "values": { "状态": "进行中" }
                }
            }
        }),
    );
    assert_eq!(added["result"]["isError"], false);
    // 扩展写工具必须写入 tx_journal（可被撤销历史检索到）
    let recent = store.list_recent_tx(20).unwrap();
    assert!(
        recent
            .iter()
            .any(|(tx, _)| tx.summary.contains("upsert_database_row")),
        "extended write tool must record a tx journal entry"
    );

    let queried = post_json(
        &server.endpoint,
        &json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": {
                "name": "query_database",
                "arguments": { "database_id": db.id, "quick_search": "MCP 新增任务" }
            }
        }),
    );
    let q_text = queried["result"]["content"][0]["text"].as_str().unwrap();
    assert!(q_text.contains("MCP 新增任务"));

    let md_resp = post_json(
        &server.endpoint,
        &json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": {
                "name": "export_page_markdown",
                "arguments": { "page_id": db.id }
            }
        }),
    );
    let md_text = md_resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(md_text.contains("# MCP 数据库"));

    server.shutdown();
}

#[test]
fn mcp_upsert_validates_database_row_and_property_values() {
    let store = Arc::new(SqliteStore::open_in_memory("mcp-validate-test").unwrap());
    let _ = store.seed_welcome_if_empty().unwrap();
    let server = McpServer::spawn(Arc::clone(&store), "127.0.0.1:0", None).unwrap();
    let db = store
        .create_default_database(None, "校验数据库".into(), None)
        .unwrap();
    let other_db = store
        .create_default_database(None, "其它数据库".into(), None)
        .unwrap();
    let row = store
        .create_db_row(&db.id, "已有行".into(), &[])
        .unwrap();

    let call = |args: Value| {
        let resp = post_json(
            &server.endpoint,
            &json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": { "name": "upsert_database_row", "arguments": args }
            }),
        );
        resp["result"]["isError"].as_bool().unwrap()
    };

    // 1) 未知属性名必须报错而不是静默丢弃
    assert!(call(json!({
        "database_id": db.id,
        "row_id": row.page.id,
        "values": { "不存在的列": "x" }
    })));
    // 2) 行不属于该数据库必须报错（不能把 foreign property 写到别的页面）
    assert!(call(json!({
        "database_id": other_db.id,
        "row_id": row.page.id,
        "values": {}
    })));
    // 3) 非数据库页面作为 database_id 必须报错
    let page = store
        .create_page(runotion_core::CreatePageInput {
            parent_id: None,
            kind: runotion_core::PageKind::Page,
            title: "普通页面".into(),
            icon: None,
            cover: None,
            style: runotion_core::PageStyle::default(),
            after_id: None,
        })
        .unwrap();
    assert!(call(json!({
        "database_id": page.id,
        "values": {}
    })));
    // 4) 类型不匹配（Select 传入数字）必须报错且不污染原值
    let props = store.list_db_properties(&db.id).unwrap();
    let status_prop = props
        .iter()
        .find(|p| matches!(p.prop_type, runotion_core::PropertyType::Status | runotion_core::PropertyType::Select))
        .unwrap();
    let mut bad_values = serde_json::Map::new();
    bad_values.insert(status_prop.name.clone(), json!(123));
    assert!(call(json!({
        "database_id": db.id,
        "row_id": row.page.id,
        "values": Value::Object(bad_values)
    })));
    let values = store
        .list_db_rows(&db.id)
        .unwrap()
        .into_iter()
        .find(|r| r.page.id == row.page.id)
        .unwrap()
        .values;
    assert!(values.get(&status_prop.id).is_none_or(|v| v.is_empty()));

    // 5) 合法更新正常成功并更新标题
    let mut ok_values = serde_json::Map::new();
    ok_values.insert(status_prop.name.clone(), json!("已完成"));
    assert!(!call(json!({
        "database_id": db.id,
        "row_id": row.page.id,
        "title": "更新后的标题",
        "values": Value::Object(ok_values)
    })));
    assert_eq!(store.get_page(&row.page.id).unwrap().title, "更新后的标题");
    server.shutdown();
}

#[test]
fn mcp_health_endpoint_reports_ok() {
    let (_store, server) = test_server();
    let addr = raw_addr(&server.endpoint);
    let resp = raw_request(
        addr,
        &format!("GET /health HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"),
    );
    assert!(resp.starts_with("HTTP/1.1 200"), "resp={resp}");
    assert!(resp.contains("\"ok\":true"));
}
