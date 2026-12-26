//! 纯 Rust（ureq + rustls/ring）HLC 增量同步客户端与本地合并器（100% 兼容 iOS）

use crate::protocol::{
    PullRequest, PullResponse, PushRequest, PushResponse, SyncConfig, SyncSummary,
};
use runotion_core::{CoreError, Store, SyncOp, now_ms};
use std::time::Duration;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SyncError {
    #[error("存储错误: {0}")]
    Core(#[from] CoreError),
    #[error("配置无效: {0}")]
    Config(String),
    #[error("网络请求失败: {0}")]
    Http(String),
    #[error("鉴权失败（请检查同步 Token）")]
    Unauthorized,
    #[error("协议解析失败: {0}")]
    Protocol(String),
}

pub type SyncResult<T> = Result<T, SyncError>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MergeReport {
    pub applied: usize,
    pub skipped: usize,
    pub max_hlc: String,
}

/// 按 HLC 字典序（物理毫秒 + 逻辑计数 + 设备 ID 确定性 tie-break）合并远端增量操作
pub fn merge_remote_ops(store: &dyn Store, ops: &[SyncOp]) -> SyncResult<MergeReport> {
    let mut ordered: Vec<&SyncOp> = ops.iter().collect();
    // 同批内先 page → block → db_property / db_view → row_value，再按 HLC 升序确保外键先后顺序
    ordered.sort_by(|a, b| {
        entity_priority(&a.entity_type)
            .cmp(&entity_priority(&b.entity_type))
            .then_with(|| a.hlc.cmp(&b.hlc))
            .then_with(|| a.id.cmp(&b.id))
    });

    let mut report = MergeReport::default();
    for op in ordered {
        if op.hlc > report.max_hlc {
            report.max_hlc = op.hlc.clone();
        }
        if store.apply_remote_sync_op(op)? {
            report.applied += 1;
        } else {
            report.skipped += 1;
        }
    }
    Ok(report)
}

fn entity_priority(entity_type: &str) -> u8 {
    match entity_type {
        "page" => 0,
        "db_property" | "db_view" => 1,
        "block" | "row_value" => 2,
        _ => 3,
    }
}

/// 执行一轮完整双向同步：Push 本地待同步操作 → Pull 远端增量并 HLC 合并
pub fn sync_once(store: &dyn Store, config: &mut SyncConfig) -> SyncResult<SyncSummary> {
    let base = config.endpoint.trim().trim_end_matches('/').to_string();
    if base.is_empty() {
        return Err(SyncError::Config("同步服务器地址不能为空".into()));
    }

    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .http_status_as_error(false)
        .build()
        .new_agent();

    let mut summary = SyncSummary {
        cursor_hlc: config.last_pulled_hlc.clone(),
        ..Default::default()
    };

    // 1. Push 本地所有 pending ops（分批 200 条）
    loop {
        let pending = store.list_pending_sync_ops(200)?;
        if pending.is_empty() {
            break;
        }
        let body = serde_json::to_string(&PushRequest {
            device_id: config.device_id.clone(),
            ops: pending.clone(),
        })
        .map_err(|e| SyncError::Protocol(e.to_string()))?;

        let resp_text = post_json(&agent, &format!("{base}/v1/sync/push"), &config.token, &body)?;
        let push_resp: PushResponse = serde_json::from_str(&resp_text)
            .map_err(|e| SyncError::Protocol(format!("push response: {e}")))?;

        let ids: Vec<_> = if push_resp.accepted_ids.is_empty() {
            pending.iter().map(|op| op.id.clone()).collect()
        } else {
            push_resp.accepted_ids
        };
        store.mark_sync_ops_synced(&ids)?;
        summary.pushed += ids.len();
        if pending.len() < 200 {
            break;
        }
    }

    // 2. Pull 远端增量并按 HLC 合并（最多翻 20 页防死循环）
    for _ in 0..20 {
        let body = serde_json::to_string(&PullRequest {
            device_id: config.device_id.clone(),
            after_hlc: config.last_pulled_hlc.clone(),
            limit: 200,
        })
        .map_err(|e| SyncError::Protocol(e.to_string()))?;

        let resp_text = post_json(&agent, &format!("{base}/v1/sync/pull"), &config.token, &body)?;
        let pull_resp: PullResponse = serde_json::from_str(&resp_text)
            .map_err(|e| SyncError::Protocol(format!("pull response: {e}")))?;

        let pulled_count = pull_resp.ops.len();
        if pulled_count > 0 {
            let merge = merge_remote_ops(store, &pull_resp.ops)?;
            summary.pulled += pulled_count;
            summary.applied += merge.applied;
            summary.skipped += merge.skipped;
            if merge.max_hlc > config.last_pulled_hlc {
                config.last_pulled_hlc = merge.max_hlc;
            }
        }
        if pull_resp.next_hlc > config.last_pulled_hlc {
            config.last_pulled_hlc = pull_resp.next_hlc;
        }
        summary.cursor_hlc = config.last_pulled_hlc.clone();
        if !pull_resp.has_more || pulled_count == 0 {
            break;
        }
    }

    config.last_synced_at = now_ms();
    Ok(summary)
}

fn post_json(agent: &ureq::Agent, url: &str, token: &str, body: &str) -> SyncResult<String> {
    let mut req = agent
        .post(url)
        .header("Content-Type", "application/json");
    if !token.trim().is_empty() {
        req = req.header("Authorization", &format!("Bearer {}", token.trim()));
    }
    let mut resp = req
        .send(body)
        .map_err(|e| SyncError::Http(e.to_string()))?;
    let status = resp.status().as_u16();
    let text = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| SyncError::Http(e.to_string()))?;
    if status == 401 || status == 403 {
        return Err(SyncError::Unauthorized);
    }
    if !(200..300).contains(&status) {
        return Err(SyncError::Http(format!("HTTP {status}: {text}")));
    }
    Ok(text)
}
