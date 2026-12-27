//! Runotion 本地 MCP（Model Context Protocol）HTTP / JSON-RPC 2.0 端口服务
//!
//! - 默认监听 `127.0.0.1:8789`（可通过 `RUNOTION_MCP_ADDR` 覆盖，设为 `off` 关闭）
//! - 零额外框架依赖（纯标准库 `TcpListener`），直连同一 `Arc<SqliteStore>`
//! - 暴露 8 个工作区工具（`search_workspace` / `list_pages` / `read_page` / `create_page` /
//!   `append_blocks` / `update_block` / `delete_block` / `rename_page`），写操作自动落 `tx_journal`
//!   并经 `on_write` 回调实时刷新 Runotion UI。
//! - 连接由有界工作线程并发处理，请求行/Header/Body 均有大小上限与总读取截止时间。

mod http;
mod tools;

use runotion_agent::retrieval::HybridRetriever;
use runotion_core::SqliteStore;
use serde_json::json;
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

pub const DEFAULT_MCP_ADDR: &str = "127.0.0.1:8789";

pub type OnWriteCallback = Arc<dyn Fn() + Send + Sync>;

/// 同时处理的连接上限，防止慢连接/洪泛拖垮进程
const MAX_CONCURRENT_CONNECTIONS: usize = 32;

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
        // 无鉴权的本地写库服务绝不允许意外监听公网 / 局域网地址
        if !local_addr.ip().is_loopback() {
            return Err(format!("MCP 仅允许监听环回地址，拒绝绑定 {bind_addr}"));
        }
        let _ = listener.set_nonblocking(true);

        let shutdown = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&shutdown);
        let endpoint = format!("http://{local_addr}/mcp");

        let handle = std::thread::Builder::new()
            .name("runotion-mcp".to_string())
            .spawn(move || {
                let retriever = Arc::new(HybridRetriever::default());
                let active_connections = Arc::new(AtomicUsize::new(0));
                while !stop_flag.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            let current =
                                active_connections.fetch_add(1, Ordering::SeqCst) + 1;
                            if current > MAX_CONCURRENT_CONNECTIONS {
                                active_connections.fetch_sub(1, Ordering::SeqCst);
                                let _ = stream.set_nonblocking(false);
                                let _ =
                                    stream.set_write_timeout(Some(Duration::from_secs(2)));
                                let body = json!({ "error": "too many connections" }).to_string();
                                http::write_http(&mut stream, 503, "Service Unavailable", &body, None);
                                continue;
                            }
                            let store = Arc::clone(&store);
                            let retriever = Arc::clone(&retriever);
                            let on_write = on_write.clone();
                            let conns = Arc::clone(&active_connections);
                            let spawned = std::thread::Builder::new()
                                .name("runotion-mcp-conn".to_string())
                                .spawn(move || {
                                    http::handle_connection(
                                        stream,
                                        store.as_ref(),
                                        retriever.as_ref(),
                                        on_write.as_ref(),
                                    );
                                    conns.fetch_sub(1, Ordering::SeqCst);
                                });
                            if spawned.is_err() {
                                active_connections.fetch_sub(1, Ordering::SeqCst);
                            }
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
    match McpServer::spawn(store, &addr, on_write) {
        Ok(server) => Some(server),
        Err(e) => {
            eprintln!("Runotion: MCP 服务未启动（{addr}）：{e}");
            None
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
