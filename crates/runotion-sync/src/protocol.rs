//! 同步协议契约与客户端配置

use runotion_core::{Id, SyncOp};
use serde::{Deserialize, Serialize};
use std::fmt;

pub const DEFAULT_SYNC_ENDPOINT: &str = "http://127.0.0.1:8788";

/// 客户端多端同步配置（持久化在 `app_prefs["sync.config"]`）
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncConfig {
    /// 家主机 Tailscale 或局域网同步地址（不含尾 `/`），例如 `http://100.64.0.10:8788`
    pub endpoint: String,
    /// 可选共享 Bearer Token
    #[serde(default)]
    pub token: String,
    /// 本机设备标识
    pub device_id: String,
    /// 已拉取到的最高远端 HLC 游标
    #[serde(default)]
    pub last_pulled_hlc: String,
    /// 最近一次同步成功时间戳（毫秒）
    #[serde(default)]
    pub last_synced_at: i64,
}

impl fmt::Debug for SyncConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SyncConfig")
            .field("endpoint", &self.endpoint)
            .field("token", &"<redacted>")
            .field("device_id", &self.device_id)
            .field("last_pulled_hlc", &self.last_pulled_hlc)
            .field("last_synced_at", &self.last_synced_at)
            .finish()
    }
}

/// 取 UUIDv7 末尾 12 位随机十六进制作为设备标识后缀：
/// 前 8 位是毫秒时间戳高位（约 65.5 秒才变化），同批启动设备会撞 id；
/// 同时避免按字节切片在非 ASCII 表示下 panic。
fn device_id_suffix() -> String {
    let id = Id::new();
    let mut chars: Vec<char> = id.as_str().chars().rev().take(12).collect();
    chars.reverse();
    chars.into_iter().collect()
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            endpoint: DEFAULT_SYNC_ENDPOINT.to_string(),
            token: String::new(),
            device_id: format!("runotion-{}", device_id_suffix()),
            last_pulled_hlc: String::new(),
            last_synced_at: 0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PushRequest {
    pub device_id: String,
    pub ops: Vec<SyncOp>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PushResponse {
    pub accepted_ids: Vec<Id>,
    pub applied_count: usize,
    pub server_hlc: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PullRequest {
    pub device_id: String,
    pub after_hlc: String,
    pub limit: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PullResponse {
    pub ops: Vec<SyncOp>,
    pub next_hlc: String,
    pub has_more: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncSummary {
    pub pushed: usize,
    pub pulled: usize,
    pub applied: usize,
    pub skipped: usize,
    pub media_uploaded: usize,
    pub media_downloaded: usize,
    pub cursor_hlc: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MediaListResponse {
    pub files: Vec<String>,
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn sync_config_debug_redacts_token() {
        let cfg = SyncConfig {
            token: "super-secret-token".into(),
            ..Default::default()
        };
        let debug = format!("{cfg:?}");
        assert!(!debug.contains("super-secret-token"));
        assert!(debug.contains("<redacted>"));
    }

    #[test]
    fn default_device_ids_use_random_suffix_and_are_unique() {
        let a = SyncConfig::default();
        let b = SyncConfig::default();
        assert_ne!(a.device_id, b.device_id);
        assert!(a.device_id.starts_with("runotion-"));
        assert_eq!(device_id_suffix().len(), 12);
    }
}
