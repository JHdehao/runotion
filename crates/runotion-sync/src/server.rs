//! 零额外 HTTP 框架依赖的纯 Rust `runotion-syncd` 轻量中继同步服务器

use crate::client::merge_remote_ops;
use crate::protocol::{PullRequest, PullResponse, PushRequest, PushResponse};
use runotion_core::{SqliteStore, Store};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct SyncServerConfig {
    pub bind_addr: String,
    pub token: String,
}

impl Default for SyncServerConfig {
    fn default() -> Self {
        Self {
            bind_addr: "127.0.0.1:8788".to_string(),
            token: String::new(),
        }
    }
}

/// 后台运行的轻量 HTTP/1.1 同步中继服务（支持优雅关闭）
pub struct SyncServer {
    pub addr: SocketAddr,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl SyncServer {
    pub fn spawn(store: Arc<SqliteStore>, config: SyncServerConfig) -> std::io::Result<Self> {
        let listener = TcpListener::bind(&config.bind_addr)?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let token = Arc::new(config.token);

        let handle = std::thread::Builder::new()
            .name("runotion-syncd".into())
            .spawn(move || {
                while !stop_flag.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let st = Arc::clone(&store);
                            let tk = Arc::clone(&token);
                            let _ = handle_connection(stream, st.as_ref(), tk.as_str());
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(12));
                        }
                        Err(_) => break,
                    }
                }
            })?;

        Ok(Self {
            addr,
            stop,
            handle: Some(handle),
        })
    }

    pub fn endpoint(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn shutdown(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for SyncServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn handle_connection(mut stream: TcpStream, store: &SqliteStore, expected_token: &str) -> std::io::Result<()> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));

    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(());
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");

    let mut content_length: usize = 0;
    let mut auth_header = String::new();
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line)?;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                content_length = v.trim().parse().unwrap_or(0);
            } else if k.eq_ignore_ascii_case("authorization") {
                auth_header = v.trim().to_string();
            }
        }
    }

    if content_length > 16 * 1024 * 1024 {
        return write_json(&mut stream, 413, r#"{"error":"payload too large"}"#);
    }

    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        reader.read_exact(&mut body)?;
    }

    if method == "GET" && path == "/health" {
        return write_json(&mut stream, 200, r#"{"ok":true,"service":"runotion-syncd"}"#);
    }

    if !expected_token.trim().is_empty() {
        let expected = format!("Bearer {}", expected_token.trim());
        if auth_header != expected {
            return write_json(&mut stream, 401, r#"{"error":"unauthorized"}"#);
        }
    }

    match (method, path) {
        ("POST", "/v1/sync/push") => {
            let Ok(req) = serde_json::from_slice::<PushRequest>(&body) else {
                return write_json(&mut stream, 400, r#"{"error":"invalid push body"}"#);
            };
            let accepted_ids: Vec<_> = req.ops.iter().map(|o| o.id.clone()).collect();
            match merge_remote_ops(store, &req.ops) {
                Ok(report) => {
                    let server_hlc = store.next_hlc().unwrap_or_default();
                    let resp = PushResponse {
                        accepted_ids,
                        applied_count: report.applied,
                        server_hlc,
                    };
                    let json = serde_json::to_string(&resp).unwrap_or_else(|_| "{}".into());
                    write_json(&mut stream, 200, &json)
                }
                Err(e) => {
                    let json = serde_json::json!({ "error": e.to_string() }).to_string();
                    write_json(&mut stream, 500, &json)
                }
            }
        }
        ("POST", "/v1/sync/pull") => {
            let Ok(req) = serde_json::from_slice::<PullRequest>(&body) else {
                return write_json(&mut stream, 400, r#"{"error":"invalid pull body"}"#);
            };
            let limit = req.limit.clamp(1, 500);
            match store.list_sync_ops_since(&req.after_hlc, limit + 1) {
                Ok(mut ops) => {
                    let has_more = ops.len() > limit;
                    if has_more {
                        ops.truncate(limit);
                    }
                    let next_hlc = ops
                        .last()
                        .map(|o| o.hlc.clone())
                        .unwrap_or(req.after_hlc);
                    let resp = PullResponse {
                        ops,
                        next_hlc,
                        has_more,
                    };
                    let json = serde_json::to_string(&resp).unwrap_or_else(|_| "{}".into());
                    write_json(&mut stream, 200, &json)
                }
                Err(e) => {
                    let json = serde_json::json!({ "error": e.to_string() }).to_string();
                    write_json(&mut stream, 500, &json)
                }
            }
        }
        _ => write_json(&mut stream, 404, r#"{"error":"not found"}"#),
    }
}

fn write_json(stream: &mut TcpStream, status: u16, body: &str) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        413 => "Payload Too Large",
        _ => "Internal Server Error",
    };
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(resp.as_bytes())?;
    stream.flush()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::client::{SyncError, sync_once};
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
}
