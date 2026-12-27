#![forbid(unsafe_code)]

//! Runotion 个人多端同步守护进程（部署在家主机 / Tailscale 节点）
//!
//! 环境变量：
//! - `RUNOTION_SYNCD_BIND`：监听地址，默认 `0.0.0.0:8788`
//! - `RUNOTION_SYNCD_DB`：SQLite 数据库路径，默认 `./data/syncd.db`
//! - `RUNOTION_SYNCD_TOKEN`：可选 Bearer Token（建议配置）

use runotion_core::SqliteStore;
use runotion_sync::{SyncServer, SyncServerConfig};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

fn main() {
    let bind_addr =
        std::env::var("RUNOTION_SYNCD_BIND").unwrap_or_else(|_| "0.0.0.0:8788".to_string());
    let db_path = std::env::var("RUNOTION_SYNCD_DB")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("data/syncd.db"));
    let token = std::env::var("RUNOTION_SYNCD_TOKEN")
        .unwrap_or_default()
        .trim()
        .to_string();
    if let Err(msg) = runotion_sync::server::validate_bind_token(&bind_addr, &token) {
        eprintln!("{msg}");
        std::process::exit(1);
    }

    // 无论默认路径还是 RUNOTION_SYNCD_DB，都先创建父目录，失败时明确报错退出
    if let Some(parent) = db_path.parent()
        && !parent.as_os_str().is_empty()
        && let Err(e) = std::fs::create_dir_all(parent)
    {
        eprintln!("无法创建数据库目录 {}: {e}", parent.display());
        std::process::exit(1);
    }

    let store = match SqliteStore::open(&db_path, "runotion-syncd") {
        Ok(s) => Arc::new(s),
        Err(e) => {
            eprintln!("无法打开同步数据库 {}: {e}", db_path.display());
            std::process::exit(1);
        }
    };

    let media_dir = db_path
        .parent()
        .map(|p| p.join("media"))
        .unwrap_or_else(|| PathBuf::from("data/media"));
    if let Err(e) = std::fs::create_dir_all(&media_dir) {
        eprintln!("警告：无法创建媒体目录 {}: {e}", media_dir.display());
    }

    let server = match SyncServer::spawn(
        store,
        SyncServerConfig {
            bind_addr,
            token,
            media_dir: Some(media_dir),
        },
    ) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("启动 runotion-syncd 失败: {e}");
            std::process::exit(1);
        }
    };

    println!(
        "runotion-syncd 已启动：http://{} （库：{}）",
        server.addr,
        db_path.display()
    );
    // 监控服务线程：若 accept 循环因致命错误或 panic 退出，守护进程及时失败退出
    loop {
        std::thread::sleep(Duration::from_millis(500));
        if !server.is_alive() {
            eprintln!("runotion-syncd 服务线程已意外退出");
            std::process::exit(1);
        }
    }
}
