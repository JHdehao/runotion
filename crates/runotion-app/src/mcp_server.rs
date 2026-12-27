//! Runotion 本地 MCP（Model Context Protocol）HTTP / JSON-RPC 2.0 端口服务
//!
//! - 默认监听 `127.0.0.1:8789`（可通过 `RUNOTION_MCP_ADDR` 覆盖，设为 `off` 关闭）
//! - 零额外框架依赖（纯标准库 `TcpListener`），直连同一 `Arc<SqliteStore>`
//! - 暴露 8 个工作区工具（`search_workspace` / `list_pages` / `read_page` / `create_page` /
//!   `append_blocks` / `update_block` / `delete_block` / `rename_page`），写操作自动落 `tx_journal`
//!   并经 `on_write` 回调实时刷新 Runotion UI。

use runotion_agent::agent::RunScope;
use runotion_agent::retrieval::HybridRetriever;
use runotion_agent::tools::{ToolContext, execute_tool, tool_specs};
use runotion_agent::undo::ChangesetRecorder;
use runotion_core::{
    BlockKind, DbViewConfig, Id, PageKind, PropertyType, PropertyValue, SqliteStore, Store,
    TxSource, render_page_markdown,
};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

pub const DEFAULT_MCP_ADDR: &str = "127.0.0.1:8789";

pub type OnWriteCallback = Arc<dyn Fn() + Send + Sync>;

/// 运行中的本地 MCP HTTP 服务句柄
pub struct McpServer {
    pub endpoint: String,
    shutdown: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl McpServer {
    /// 启动本地 MCP 服务（`bind_addr` 支持 `"127.0.0.1:0"` 供测试随机端口）
    pub fn spawn(
        store: Arc<SqliteStore>,
        bind_addr: &str,
        on_write: Option<OnWriteCallback>,
    ) -> Result<Self, String> {
        let listener =
            TcpListener::bind(bind_addr).map_err(|e| format!("MCP 端口绑定失败 ({bind_addr}): {e}"))?;
        let local_addr = listener
            .local_addr()
            .map_err(|e| format!("无法获取 MCP 本地地址: {e}"))?;
        let _ = listener.set_nonblocking(true);

        let shutdown = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&shutdown);
        let endpoint = format!("http://{local_addr}/mcp");

        let handle = std::thread::Builder::new()
            .name("runotion-mcp".to_string())
            .spawn(move || {
                let retriever = HybridRetriever::default();
                while !stop_flag.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let _ = stream.set_nonblocking(false);
                            let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
                            let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
                            handle_connection(
                                stream,
                                store.as_ref(),
                                &retriever,
                                on_write.as_ref(),
                            );
                        }
                        Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(25));
                        }
                        Err(_) => {
                            std::thread::sleep(Duration::from_millis(50));
                        }
                    }
                }
            })
            .map_err(|e| format!("无法启动 MCP 后台线程: {e}"))?;

        Ok(Self {
            endpoint,
            shutdown,
            handle: Some(handle),
        })
    }

    pub fn shutdown(mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for McpServer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
    }
}

/// 按环境变量启动默认桌面 MCP 服务（`RUNOTION_MCP_ADDR=off` 时跳过）
pub fn spawn_default_from_env(
    store: Arc<SqliteStore>,
    on_write: Option<OnWriteCallback>,
) -> Option<McpServer> {
    let addr = std::env::var("RUNOTION_MCP_ADDR")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_MCP_ADDR.to_string());
    if addr.eq_ignore_ascii_case("off") || addr == "0" {
        return None;
    }
    McpServer::spawn(store, &addr, on_write).ok()
}

fn handle_connection(
    mut stream: TcpStream,
    store: &SqliteStore,
    retriever: &HybridRetriever,
    on_write: Option<&OnWriteCallback>,
) {
    let Ok(cloned) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(cloned);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).unwrap_or(0) == 0 {
        return;
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("/");

    let mut content_length = 0usize;
    loop {
        let mut header_line = String::new();
        if reader.read_line(&mut header_line).unwrap_or(0) == 0 {
            break;
        }
        let trimmed = header_line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':')
            && k.trim().eq_ignore_ascii_case("content-length")
        {
            content_length = v.trim().parse::<usize>().unwrap_or(0).min(2 * 1024 * 1024);
        }
    }

    if method == "OPTIONS" {
        write_http(&mut stream, 204, "No Content", "");
        return;
    }

    if method == "GET" && (path == "/health" || path == "/") {
        let body = json!({
            "ok": true,
            "server": "runotion-mcp",
            "version": env!("CARGO_PKG_VERSION"),
            "protocolVersion": "2024-11-05",
            "tools": tool_specs(true).len() + extended_mcp_tool_specs().len(),
        })
        .to_string();
        write_http(&mut stream, 200, "OK", &body);
        return;
    }

    if method != "POST" || (path != "/mcp" && path != "/") {
        let body = json!({"error": "not found; POST /mcp or GET /health"}).to_string();
        write_http(&mut stream, 404, "Not Found", &body);
        return;
    }

    let mut body_bytes = vec![0u8; content_length];
    if content_length > 0 && reader.read_exact(&mut body_bytes).is_err() {
        let err = json_rpc_error(Value::Null, -32700, "failed to read request body");
        write_http(&mut stream, 400, "Bad Request", &err.to_string());
        return;
    }

    let parsed: Value = match serde_json::from_slice(&body_bytes) {
        Ok(v) => v,
        Err(e) => {
            let err = json_rpc_error(Value::Null, -32700, &format!("invalid json: {e}"));
            write_http(&mut stream, 400, "Bad Request", &err.to_string());
            return;
        }
    };

    let (status_code, status_text, resp_body) = dispatch_rpc(&parsed, store, retriever, on_write);
    write_http(&mut stream, status_code, status_text, &resp_body);
}

fn dispatch_rpc(
    req: &Value,
    store: &SqliteStore,
    retriever: &HybridRetriever,
    on_write: Option<&OnWriteCallback>,
) -> (u16, &'static str, String) {
    let id = req.get("id").cloned();
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

    // JSON-RPC 通知（无 id）
    if id.is_none() || method.starts_with("notifications/") {
        return (202, "Accepted", String::new());
    }
    let req_id = id.unwrap_or(Value::Null);

    match method {
        "initialize" => {
            let result = json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {
                    "tools": { "listChanged": false }
                },
                "serverInfo": {
                    "name": "runotion",
                    "version": "0.1.0"
                }
            });
            (200, "OK", json_rpc_ok(req_id, result).to_string())
        }
        "ping" => (200, "OK", json_rpc_ok(req_id, json!({})).to_string()),
        "tools/list" => {
            let mut tools: Vec<Value> = tool_specs(true)
                .into_iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "description": t.description,
                        "inputSchema": t.parameters,
                    })
                })
                .collect();
            tools.extend(extended_mcp_tool_specs());
            (
                200,
                "OK",
                json_rpc_ok(req_id, json!({ "tools": tools })).to_string(),
            )
        }
        "tools/call" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return (
                    200,
                    "OK",
                    json_rpc_error(req_id, -32602, "missing params.name").to_string(),
                );
            };
            let args_val = params.get("arguments").cloned().unwrap_or_else(|| json!({}));

            // 扩展 MCP 工具（数据库查询/行写入、反向链接、单页 Markdown 导出）
            if let Some(ext_res) = execute_extended_mcp_tool(name, &args_val, store, on_write) {
                let result = match ext_res {
                    Ok(text) => json!({
                        "content": [{ "type": "text", "text": text }],
                        "isError": false,
                    }),
                    Err(e) => json!({
                        "content": [{ "type": "text", "text": format!("error: {e}") }],
                        "isError": true,
                    }),
                };
                return (200, "OK", json_rpc_ok(req_id, result).to_string());
            }

            let args_str = args_val.to_string();

            let mut recorder = ChangesetRecorder::default();
            let scope = RunScope::Workspace;
            let mut ctx = ToolContext {
                store,
                retriever,
                scope: &scope,
                recorder: &mut recorder,
                allow_writes: true,
            };

            match execute_tool(name, &args_str, &mut ctx) {
                Ok(out) => {
                    if !recorder.is_empty() {
                        if let Ok(Some((undo_json, redo_json))) = recorder.build_payloads(store) {
                            let summary = format!("MCP 工具：{name}");
                            let _ = store.record_tx(
                                TxSource::AiAgent {
                                    thread_id: Id::new(),
                                    summary: summary.clone(),
                                },
                                summary,
                                undo_json,
                                redo_json,
                            );
                        }
                        if let Some(cb) = on_write {
                            cb();
                        }
                    }
                    let result = json!({
                        "content": [{
                            "type": "text",
                            "text": out.content,
                        }],
                        "isError": false,
                    });
                    (200, "OK", json_rpc_ok(req_id, result).to_string())
                }
                Err(e) => {
                    let result = json!({
                        "content": [{
                            "type": "text",
                            "text": format!("error: {e}"),
                        }],
                        "isError": true,
                    });
                    (200, "OK", json_rpc_ok(req_id, result).to_string())
                }
            }
        }
        _ => (
            200,
            "OK",
            json_rpc_error(req_id, -32601, &format!("method not found: {method}")).to_string(),
        ),
    }
}

fn extended_mcp_tool_specs() -> Vec<Value> {
    vec![
        json!({
            "name": "query_database",
            "description": "Query a Runotion database by database_id with optional quick_search filter; returns properties and computed rows.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "database_id": { "type": "string" },
                    "quick_search": { "type": "string" }
                },
                "required": ["database_id"]
            }
        }),
        json!({
            "name": "upsert_database_row",
            "description": "Create a new row in a Runotion database or update an existing row's property values by property name.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "database_id": { "type": "string" },
                    "row_id": { "type": "string", "description": "Optional existing row page ID to update; omit to create a new row." },
                    "title": { "type": "string" },
                    "values": { "type": "object", "description": "Map of property name -> string/number/bool value." }
                },
                "required": ["database_id"]
            }
        }),
        json!({
            "name": "list_backlinks",
            "description": "Find all workspace pages linking to a target page_id via [[Title]] wikilinks or SubPage blocks.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "page_id": { "type": "string" }
                },
                "required": ["page_id"]
            }
        }),
        json!({
            "name": "export_page_markdown",
            "description": "Render a Runotion page or database as clean standard Markdown.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "page_id": { "type": "string" }
                },
                "required": ["page_id"]
            }
        }),
    ]
}

fn json_val_to_property_value(pt: PropertyType, v: &Value) -> PropertyValue {
    if v.is_null() {
        return PropertyValue::Empty;
    }
    match pt {
        PropertyType::Number => v
            .as_f64()
            .or_else(|| v.as_str().and_then(|s| s.parse::<f64>().ok()))
            .map(|value| PropertyValue::Number { value })
            .unwrap_or(PropertyValue::Empty),
        PropertyType::Checkbox => PropertyValue::Checkbox {
            value: v
                .as_bool()
                .unwrap_or_else(|| matches!(v.as_str(), Some("true" | "1" | "yes"))),
        },
        PropertyType::Status => PropertyValue::Status {
            value: v.as_str().unwrap_or("").to_string(),
        },
        PropertyType::Select => PropertyValue::Select {
            value: v.as_str().unwrap_or("").to_string(),
        },
        PropertyType::Date => PropertyValue::Date {
            start: v.as_str().unwrap_or("").to_string(),
            end: None,
        },
        PropertyType::Url => PropertyValue::Url {
            value: v.as_str().unwrap_or("").to_string(),
        },
        PropertyType::MultiSelect => {
            let values = v
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            PropertyValue::MultiSelect { values }
        }
        _ => PropertyValue::Text {
            value: v
                .as_str()
                .map(String::from)
                .unwrap_or_else(|| v.to_string()),
        },
    }
}

fn execute_extended_mcp_tool(
    name: &str,
    args: &Value,
    store: &SqliteStore,
    on_write: Option<&OnWriteCallback>,
) -> Option<Result<String, String>> {
    match name {
        "query_database" => Some((|| {
            let db_id = args
                .get("database_id")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing database_id".to_string())?;
            let q = args.get("quick_search").and_then(Value::as_str);
            let qr = store
                .query_database(&Id::from_raw(db_id), &DbViewConfig::default(), q)
                .map_err(|e| e.to_string())?;
            let props: Vec<Value> = qr
                .properties
                .iter()
                .map(|p| json!({ "id": p.id, "name": p.name, "type": format!("{:?}", p.prop_type) }))
                .collect();
            let rows: Vec<Value> = qr
                .rows
                .iter()
                .map(|r| {
                    let mut map = serde_json::Map::new();
                    for p in &qr.properties {
                        let val = if p.prop_type == PropertyType::Title {
                            r.page.title.clone()
                        } else {
                            r.values
                                .get(&p.id)
                                .map(|v| v.display_text())
                                .unwrap_or_default()
                        };
                        map.insert(p.name.clone(), Value::String(val));
                    }
                    json!({ "row_id": r.page.id, "title": r.page.title, "values": map })
                })
                .collect();
            Ok(json!({ "database_id": db_id, "properties": props, "rows": rows }).to_string())
        })()),
        "upsert_database_row" => Some((|| {
            let db_id_raw = args
                .get("database_id")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing database_id".to_string())?;
            let db_id = Id::from_raw(db_id_raw);
            let props = store
                .list_db_properties(&db_id)
                .map_err(|e| e.to_string())?;
            let vals_map = args.get("values").and_then(Value::as_object);
            let mut pairs: Vec<(Id, PropertyValue)> = Vec::new();
            if let Some(obj) = vals_map {
                for (k, v) in obj {
                    if let Some(p) = props
                        .iter()
                        .find(|p| p.name.eq_ignore_ascii_case(k) && p.prop_type != PropertyType::Title)
                    {
                        pairs.push((p.id.clone(), json_val_to_property_value(p.prop_type, v)));
                    }
                }
            }
            let row_id = if let Some(existing_raw) = args.get("row_id").and_then(Value::as_str) {
                let rid = Id::from_raw(existing_raw);
                if let Some(title) = args.get("title").and_then(Value::as_str) {
                    let _ = store.update_page(
                        &rid,
                        runotion_core::UpdatePagePatch {
                            title: Some(title.to_string()),
                            ..Default::default()
                        },
                    );
                }
                for (pid, pv) in &pairs {
                    store
                        .set_row_value(&rid, pid, pv)
                        .map_err(|e| e.to_string())?;
                }
                rid
            } else {
                let title = args
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or("New Item")
                    .to_string();
                let created = store
                    .create_db_row(&db_id, title, &pairs)
                    .map_err(|e| e.to_string())?;
                created.page.id
            };
            if let Some(cb) = on_write {
                cb();
            }
            Ok(json!({ "ok": true, "database_id": db_id, "row_id": row_id }).to_string())
        })()),
        "list_backlinks" => Some((|| {
            let pid_raw = args
                .get("page_id")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing page_id".to_string())?;
            let target_id = Id::from_raw(pid_raw);
            let target_page = store.get_page(&target_id).map_err(|e| e.to_string())?;
            let target_lower = target_page.title.trim().to_lowercase();
            let mut hits = Vec::new();
            for p in store.list_all_active_pages().map_err(|e| e.to_string())? {
                if p.id == target_id || p.kind == PageKind::Row {
                    continue;
                }
                let blocks = store.list_blocks(&p.id).unwrap_or_default();
                for b in &blocks {
                    let is_sub = matches!(
                        &b.kind,
                        BlockKind::SubPage { target_page_id } if target_page_id == &target_id
                    );
                    let plain = b.content.plain_text();
                    let is_wiki = !target_lower.is_empty()
                        && crate::state::wikilinks::extract_wikilink_titles(&plain)
                            .iter()
                            .any(|t| t.to_lowercase() == target_lower);
                    if is_sub || is_wiki {
                        hits.push(json!({
                            "source_page_id": p.id,
                            "source_title": p.title,
                            "snippet": plain,
                        }));
                        break;
                    }
                }
            }
            Ok(json!({ "page_id": target_id, "backlinks": hits }).to_string())
        })()),
        "export_page_markdown" => Some((|| {
            let pid_raw = args
                .get("page_id")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing page_id".to_string())?;
            let page = store
                .get_page(&Id::from_raw(pid_raw))
                .map_err(|e| e.to_string())?;
            render_page_markdown(store, &page).map_err(|e| e.to_string())
        })()),
        _ => None,
    }
}

fn json_rpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    })
}

fn json_rpc_error(id: Value, code: i32, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message,
        }
    })
}

fn write_http(stream: &mut TcpStream, status: u16, reason: &str, body: &str) {
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: application/json; charset=utf-8\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n\
         Access-Control-Allow-Headers: Content-Type\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n{}",
        body.len(),
        body
    );
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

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
        let mut s = TcpStream::connect(addr).unwrap();
        s.write_all(req.as_bytes()).unwrap();
        let mut raw = String::new();
        s.read_to_string(&mut raw).unwrap();
        let (_, json_body) = raw.split_once("\r\n\r\n").unwrap();
        serde_json::from_str(json_body).unwrap()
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
}
