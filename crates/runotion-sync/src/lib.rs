//! Phase 4：Local-First 个人多端 HLC 增量同步引擎（Tailscale 直连家主机 `runotion-syncd`）

pub mod client;
pub mod protocol;
pub mod server;

pub use client::{
    MergeReport, SyncError, SyncResult, merge_remote_ops, sync_media_dir, sync_once,
    sync_once_with_media,
};
pub use protocol::{
    MediaListResponse, PullRequest, PullResponse, PushRequest, PushResponse, SyncConfig,
    SyncSummary,
};
pub use runotion_core::SyncOp;
pub use server::{SyncServer, SyncServerConfig, is_safe_media_filename};
