//! 零额外 HTTP 框架依赖的纯 Rust `runotion-syncd` 轻量中继同步服务器

mod handlers;
mod http;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod hardening_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;

use std::fmt;
use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;
use runotion_core::SqliteStore;

const MAX_SYNC_PAYLOAD_BYTES: usize = 24 * 1024 * 1024;
const MAX_REQUEST_LINE_BYTES: usize = 8 * 1024;
const MAX_HEADER_LINE_BYTES: usize = 8 * 1024;
const MAX_HEADER_TOTAL_BYTES: usize = 64 * 1024;
const MAX_HEADER_COUNT: usize = 128;
const MAX_CONCURRENT_CONNECTIONS: usize = 64;

/// 判断监听地址是否仅绑定本机回环（`localhost` / `127.0.0.1` / `[::1]`）
pub fn is_loopback_bind_addr(bind_addr: &str) -> bool {
    let trimmed = bind_addr.trim();
    let host = if let Some(rest) = trimmed.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else if let Some((host, _port)) = trimmed.rsplit_once(':') {
        host
    } else {
        trimmed
    };
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    host.parse::<std::net::IpAddr>()
        .is_ok_and(|ip| ip.is_loopback())
}

/// 校验监听地址与 Token 组合：非回环地址未配置 Token 时拒绝启动，避免裸奔暴露同步接口
pub fn validate_bind_token(bind_addr: &str, token: &str) -> Result<(), String> {
    if token.trim().is_empty() && !is_loopback_bind_addr(bind_addr) {
        return Err(format!(
            "拒绝启动：监听 {bind_addr} 但未设置 RUNOTION_SYNCD_TOKEN，同步接口将无鉴权暴露在网络上；\
             请配置 Token 或改为监听 127.0.0.1"
        ));
    }
    Ok(())
}

fn is_windows_reserved_stem(stem: &str) -> bool {
    let upper = stem.to_ascii_uppercase();
    matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (upper.len() == 4
            && (upper.starts_with("COM") || upper.starts_with("LPT"))
            && matches!(upper.as_bytes()[3], b'1'..=b'9'))
}

/// 严格校验单段媒体文件名（禁止路径穿越、控制字符、尾点与 Windows 保留设备名）
pub fn is_safe_media_filename(name: &str) -> bool {
    if name.is_empty()
        || name.len() > 128
        || name.starts_with('.')
        || name.ends_with('.')
        || name.contains("..")
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return false;
    }
    let stem = name.split('.').next().unwrap_or("");
    !is_windows_reserved_stem(stem)
}

#[derive(Clone)]
pub struct SyncServerConfig {
    pub bind_addr: String,
    pub token: String,
    /// 可选媒体附件目录（启用 `/v1/media/*` 图片附件双向同步）
    pub media_dir: Option<PathBuf>,
}

impl fmt::Debug for SyncServerConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SyncServerConfig")
            .field("bind_addr", &self.bind_addr)
            .field("token", &"<redacted>")
            .field("media_dir", &self.media_dir)
            .finish()
    }
}

impl Default for SyncServerConfig {
    fn default() -> Self {
        Self {
            bind_addr: "127.0.0.1:8788".to_string(),
            token: String::new(),
            media_dir: None,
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
        validate_bind_token(&config.bind_addr, &config.token)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
        let listener = TcpListener::bind(&config.bind_addr)?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let token = Arc::new(config.token);
        let media_dir = Arc::new(config.media_dir);
        let active_conns = Arc::new(Mutex::new(0usize));
        if let Some(dir) = media_dir.as_ref() {
            let _ = std::fs::create_dir_all(dir);
        }

        let handle = std::thread::Builder::new()
            .name("runotion-syncd".into())
            .spawn(move || {
                let mut error_backoff = Duration::from_millis(10);
                while !stop_flag.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            error_backoff = Duration::from_millis(10);
                            let permit = {
                                let mut active = active_conns
                                    .lock()
                                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                                if *active >= MAX_CONCURRENT_CONNECTIONS {
                                    false
                                } else {
                                    *active += 1;
                                    true
                                }
                            };
                            if !permit {
                                let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                                let _ = http::write_json(
                                    &mut stream,
                                    503,
                                    r#"{"error":"too many concurrent connections"}"#,
                                );
                                continue;
                            }
                            let guard = ActiveConnGuard {
                                active: Arc::clone(&active_conns),
                            };
                            let st = Arc::clone(&store);
                            let tk = Arc::clone(&token);
                            let md = Arc::clone(&media_dir);
                            let spawn_result = std::thread::Builder::new()
                                .name("runotion-syncd-conn".into())
                                .spawn(move || {
                                    let _guard = guard;
                                    if let Err(e) = http::handle_connection(
                                        stream,
                                        st.as_ref(),
                                        tk.as_str(),
                                        md.as_deref(),
                                    ) {
                                        eprintln!("runotion-syncd 连接处理失败: {e}");
                                    }
                                });
                            if let Err(e) = spawn_result {
                                eprintln!("runotion-syncd 启动连接线程失败: {e}");
                            }
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(12));
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {
                            continue;
                        }
                        Err(e) => {
                            if stop_flag.load(Ordering::Relaxed) {
                                break;
                            }
                            // 瞬时 accept 错误（如 ECONNABORTED/EMFILE/ENOMEM）不应永久杀死中继线程
                            eprintln!("runotion-syncd accept 失败: {e}");
                            std::thread::sleep(error_backoff);
                            error_backoff = (error_backoff * 2).min(Duration::from_millis(500));
                        }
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

    /// 服务线程是否仍在运行（供守护进程监控，线程异常退出时及时感知）
    pub fn is_alive(&self) -> bool {
        self.handle.as_ref().is_some_and(|h| !h.is_finished())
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

struct ActiveConnGuard {
    active: Arc<Mutex<usize>>,
}

impl Drop for ActiveConnGuard {
    fn drop(&mut self) {
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *active = active.saturating_sub(1);
    }
}
