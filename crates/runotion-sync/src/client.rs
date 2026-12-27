//! 纯 Rust（ureq + rustls/ring）HLC 增量同步客户端与本地合并器（100% 兼容 iOS）

use crate::protocol::{
    MediaListResponse, PullRequest, PullResponse, PushRequest, PushResponse, SyncConfig,
    SyncSummary,
};
use crate::server::is_safe_media_filename;
use runotion_core::{BlockKind, CoreError, Id, Store, SyncOp, now_ms};
use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;
use thiserror::Error;

/// 单文件媒体下载上限（与服务端 `MAX_SYNC_PAYLOAD_BYTES` 保持一致并略留余量）
const MAX_MEDIA_DOWNLOAD_BYTES: u64 = 24 * 1024 * 1024;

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

/// 执行一轮完整双向同步：Push 本地待同步操作 → Pull 远端增量并 HLC 合并（不含二进制媒体）
pub fn sync_once(store: &dyn Store, config: &mut SyncConfig) -> SyncResult<SyncSummary> {
    sync_once_with_media(store, config, None)
}

/// 执行完整双向同步（元数据 + 可选本地 `media/` 图片附件双向增量同步）
pub fn sync_once_with_media(
    store: &dyn Store,
    config: &mut SyncConfig,
    local_media_dir: Option<&Path>,
) -> SyncResult<SyncSummary> {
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

    // 1. Push 本地所有 pending ops（分批 200 条，有界轮次防死循环）
    const MAX_PUSH_ROUNDS: usize = 512;
    let mut push_rounds = 0usize;
    loop {
        if push_rounds >= MAX_PUSH_ROUNDS {
            return Err(SyncError::Protocol(
                "push did not converge after maximum rounds".into(),
            ));
        }
        push_rounds += 1;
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

        // 非空批次的 accepted_ids 为空属于协议异常，绝不能据此把全部本地 op 标为已同步
        if push_resp.accepted_ids.is_empty() {
            return Err(SyncError::Protocol(
                "push response accepted_ids is empty for non-empty batch".into(),
            ));
        }
        let pending_ids: HashSet<&Id> = pending.iter().map(|op| &op.id).collect();
        let ids: Vec<Id> = push_resp
            .accepted_ids
            .into_iter()
            .filter(|id| pending_ids.contains(id))
            .collect();
        if ids.is_empty() {
            return Err(SyncError::Protocol(
                "push response accepted_ids did not match any pending op".into(),
            ));
        }
        let accepted = ids.len();
        store.mark_sync_ops_synced(&ids)?;
        summary.pushed += accepted;
        // 未整批接收时停止本轮推送，剩余 op 留待下次同步，避免对同一批无限重试
        if pending.len() < 200 || accepted < pending.len() {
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

    // 3. 可选图片媒体双向增量同步（若远端为旧版本不支持 `/v1/media/list`，优雅跳过）
    if let Some(media_dir) = local_media_dir {
        let (up, down) = sync_media_dir(store, config, media_dir)?;
        summary.media_uploaded = up;
        summary.media_downloaded = down;
    }

    config.last_synced_at = now_ms();
    Ok(summary)
}

/// 双向同步工作区引用的本地 `media/<filename>` 图片附件，返回 `(uploaded, downloaded)`
pub fn sync_media_dir(
    store: &dyn Store,
    config: &SyncConfig,
    local_media_dir: &Path,
) -> SyncResult<(usize, usize)> {
    let base = config.endpoint.trim().trim_end_matches('/');
    if base.is_empty() {
        return Ok((0, 0));
    }
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .build()
        .new_agent();

    // 收集工作区块中引用的所有 `media/<filename>`（含图片块与文件附件块）
    let mut referenced: HashSet<String> = HashSet::new();
    for p in store.list_all_active_pages()? {
        for b in store.list_blocks(&p.id)? {
            match &b.kind {
                BlockKind::Image { url: Some(u), .. } => {
                    if let Some(fname) = u.trim().strip_prefix("media/")
                        && is_safe_media_filename(fname)
                    {
                        referenced.insert(fname.to_string());
                    }
                }
                BlockKind::File { .. } => {
                    let raw = b.content.plain_text();
                    if let Some(fname) = raw.trim().strip_prefix("media/")
                        && is_safe_media_filename(fname)
                    {
                        referenced.insert(fname.to_string());
                    }
                }
                _ => {}
            }
        }
    }

    // 查询远端已有的媒体清单（404 表示旧版同步服未启用媒体同步，静默兼容）
    let mut list_req = agent.get(&format!("{base}/v1/media/list"));
    if !config.token.trim().is_empty() {
        list_req = list_req.header("Authorization", &format!("Bearer {}", config.token.trim()));
    }
    let mut list_resp = list_req
        .call()
        .map_err(|e| SyncError::Http(e.to_string()))?;
    let list_status = list_resp.status().as_u16();
    if list_status == 401 || list_status == 403 {
        return Err(SyncError::Unauthorized);
    }
    if list_status == 404 {
        return Ok((0, 0));
    }
    if !(200..300).contains(&list_status) {
        return Err(SyncError::Http(format!("media list HTTP {list_status}")));
    }
    let list_body = list_resp
        .body_mut()
        .read_to_string()
        .map_err(|e| SyncError::Http(e.to_string()))?;
    let remote_list: MediaListResponse = serde_json::from_str(&list_body)
        .map_err(|e| SyncError::Protocol(format!("media list: {e}")))?;
    let remote_set: HashSet<String> = remote_list
        .files
        .into_iter()
        .filter(|f| is_safe_media_filename(f))
        .collect();

    let mut uploaded = 0usize;
    let mut downloaded = 0usize;
    let _ = std::fs::create_dir_all(local_media_dir);

    // 1) 上传本地存在但远端缺失的媒体文件（扫描引用集 + 本地 media 目录）
    let mut local_candidates = referenced.clone();
    if let Ok(rd) = std::fs::read_dir(local_media_dir) {
        for entry in rd.flatten() {
            if let Some(name) = entry.file_name().to_str()
                && is_safe_media_filename(name)
                && entry.path().is_file()
            {
                local_candidates.insert(name.to_string());
            }
        }
    }
    for name in &local_candidates {
        if remote_set.contains(name) {
            continue;
        }
        let local_path = local_media_dir.join(name);
        if !local_path.is_file() {
            continue;
        }
        let Ok(bytes) = std::fs::read(&local_path) else {
            continue;
        };
        let mut put_req = agent
            .put(&format!("{base}/v1/media/{name}"))
            .header("Content-Type", "application/octet-stream");
        if !config.token.trim().is_empty() {
            put_req = put_req.header("Authorization", &format!("Bearer {}", config.token.trim()));
        }
        let resp = put_req
            .send(&bytes[..])
            .map_err(|e| SyncError::Http(e.to_string()))?;
        let st = resp.status().as_u16();
        if st == 401 || st == 403 {
            return Err(SyncError::Unauthorized);
        }
        if !(200..300).contains(&st) {
            return Err(SyncError::Http(format!(
                "media upload failed for {name}: HTTP {st}"
            )));
        }
        uploaded += 1;
    }

    // 2) 下载远端存在但本地缺失的媒体文件
    let mut wanted_remote: HashSet<String> = remote_set;
    wanted_remote.extend(referenced);
    for name in wanted_remote {
        let local_path = local_media_dir.join(&name);
        if local_path.is_file() {
            continue;
        }
        let mut get_req = agent.get(&format!("{base}/v1/media/{name}"));
        if !config.token.trim().is_empty() {
            get_req = get_req.header("Authorization", &format!("Bearer {}", config.token.trim()));
        }
        let mut resp = get_req
            .call()
            .map_err(|e| SyncError::Http(e.to_string()))?;
        let st = resp.status().as_u16();
        if st == 401 || st == 403 {
            return Err(SyncError::Unauthorized);
        }
        if !(200..300).contains(&st) {
            return Err(SyncError::Http(format!(
                "media download failed for {name}: HTTP {st}"
            )));
        }
        let bytes = resp
            .body_mut()
            .with_config()
            .limit(MAX_MEDIA_DOWNLOAD_BYTES)
            .read_to_vec()
            .map_err(|e| SyncError::Http(format!("read media {name}: {e}")))?;
        // 先写入同目录临时文件再原子 rename，避免中断/磁盘满留下截断文件被当作已完成
        let tmp_path = local_media_dir.join(format!(".{name}.{}.tmp", Id::new()));
        std::fs::write(&tmp_path, &bytes)
            .map_err(|e| SyncError::Http(format!("write media {name}: {e}")))?;
        if let Err(e) = std::fs::rename(&tmp_path, &local_path) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(SyncError::Http(format!("persist media {name}: {e}")));
        }
        downloaded += 1;
    }

    Ok((uploaded, downloaded))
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
