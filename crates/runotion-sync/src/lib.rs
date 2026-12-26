//! Phase 4：Local-First 个人多端 HLC 增量同步引擎（Tailscale 直连家主机 `runotion-syncd`）

pub mod client;
pub mod protocol;
pub mod server;

pub use client::{MergeReport, SyncError, SyncResult, merge_remote_ops, sync_once};
pub use protocol::{
    PullRequest, PullResponse, PushRequest, PushResponse, SyncConfig, SyncSummary,
};
pub use runotion_core::SyncOp;
pub use server::{SyncServer, SyncServerConfig};
