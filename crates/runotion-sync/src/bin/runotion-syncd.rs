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
        .unwrap_or_else(|_| {
            let dir = PathBuf::from("data");
            let _ = std::fs::create_dir_all(&dir);
            dir.join("syncd.db")
        });
    let token = std::env::var("RUNOTION_SYNCD_TOKEN").unwrap_or_default();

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
    let _ = std::fs::create_dir_all(&media_dir);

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
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}
