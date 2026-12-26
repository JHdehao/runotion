//! 同步协议契约与客户端配置

use runotion_core::{Id, SyncOp};
use serde::{Deserialize, Serialize};

pub const DEFAULT_SYNC_ENDPOINT: &str = "http://127.0.0.1:8788";

/// 客户端多端同步配置（持久化在 `app_prefs["sync.config"]`）
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            endpoint: DEFAULT_SYNC_ENDPOINT.to_string(),
            token: String::new(),
            device_id: format!("runotion-{}", &Id::new().as_str()[..8]),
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
