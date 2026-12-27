//! 同步推送/拉取与媒体附件路由处理器

use super::http::{write_bytes, write_json};
use super::is_safe_media_filename;
use crate::client::merge_remote_ops;
use crate::protocol::{MediaListResponse, PullRequest, PullResponse, PushRequest, PushResponse};
use runotion_core::{Id, SqliteStore, Store};
use std::net::TcpStream;
use std::path::Path;

pub(super) fn handle_push(
    stream: &mut TcpStream,
    store: &SqliteStore,
    body: &[u8],
) -> std::io::Result<()> {
    let Ok(req) = serde_json::from_slice::<PushRequest>(body) else {
        return write_json(stream, 400, r#"{"error":"invalid push body"}"#);
    };
    let accepted_ids: Vec<_> = req.ops.iter().map(|o| o.id.clone()).collect();
    match merge_remote_ops(store, &req.ops) {
        Ok(report) => {
            let server_hlc = store.next_hlc().unwrap_or_default();
            let resp = PushResponse {
                accepted_ids,
                applied_count: report.applied,
                server_hlc,
            };
            let json = serde_json::to_string(&resp).unwrap_or_else(|_| "{}".into());
            write_json(stream, 200, &json)
        }
        Err(e) => {
            let json = serde_json::json!({ "error": e.to_string() }).to_string();
            write_json(stream, 500, &json)
        }
    }
}

pub(super) fn handle_pull(
    stream: &mut TcpStream,
    store: &SqliteStore,
    body: &[u8],
) -> std::io::Result<()> {
    let Ok(req) = serde_json::from_slice::<PullRequest>(body) else {
        return write_json(stream, 400, r#"{"error":"invalid pull body"}"#);
    };
    let limit = req.limit.clamp(1, 500);
    match store.list_sync_ops_since(&req.after_hlc, limit + 1) {
        Ok(ops) => {
            let has_more = ops.len() > limit;
            // 不按 limit 截断：存储层已按边界 HLC 返回完整同 HLC 操作组，
            // 截断会令 next_hlc 跳过同 HLC 的剩余操作导致永久漏同步。
            let next_hlc = ops
                .last()
                .map(|o| o.hlc.clone())
                .unwrap_or(req.after_hlc);
            let resp = PullResponse {
                ops,
                next_hlc,
                has_more,
            };
            let json = serde_json::to_string(&resp).unwrap_or_else(|_| "{}".into());
            write_json(stream, 200, &json)
        }
        Err(e) => {
            let json = serde_json::json!({ "error": e.to_string() }).to_string();
            write_json(stream, 500, &json)
        }
    }
}

pub(super) fn handle_media_list(
    stream: &mut TcpStream,
    media_dir: Option<&Path>,
) -> std::io::Result<()> {
    let Some(dir) = media_dir else {
        return write_json(stream, 404, r#"{"error":"media sync disabled"}"#);
    };
    let mut files = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for entry in rd.flatten() {
            if let Some(name) = entry.file_name().to_str()
                && is_safe_media_filename(name)
                && entry.path().is_file()
            {
                files.push(name.to_string());
            }
        }
    }
    files.sort();
    let json = serde_json::to_string(&MediaListResponse { files })
        .unwrap_or_else(|_| r#"{"files":[]}"#.into());
    write_json(stream, 200, &json)
}

pub(super) fn handle_media_put(
    stream: &mut TcpStream,
    media_dir: Option<&Path>,
    fname: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let Some(dir) = media_dir else {
        return write_json(stream, 404, r#"{"error":"media sync disabled"}"#);
    };
    if !is_safe_media_filename(fname) {
        return write_json(stream, 400, r#"{"error":"invalid media filename"}"#);
    }
    if let Err(e) = std::fs::create_dir_all(dir) {
        let json = serde_json::json!({ "error": e.to_string() }).to_string();
        return write_json(stream, 500, &json);
    }
    let dst = dir.join(fname);
    // 先写点前缀临时文件（不会被 /v1/media/list 列出）再原子 rename，
    // 避免进程中断或并发读取看到截断文件并被客户端永久缓存。
    let tmp_path = dir.join(format!(".{fname}.{}.tmp", Id::new()));
    if let Err(e) = std::fs::write(&tmp_path, body) {
        let _ = std::fs::remove_file(&tmp_path);
        let json = serde_json::json!({ "error": e.to_string() }).to_string();
        return write_json(stream, 500, &json);
    }
    if let Err(e) = std::fs::rename(&tmp_path, &dst) {
        let _ = std::fs::remove_file(&tmp_path);
        let json = serde_json::json!({ "error": e.to_string() }).to_string();
        return write_json(stream, 500, &json);
    }
    write_json(stream, 200, r#"{"ok":true}"#)
}

pub(super) fn handle_media_get(
    stream: &mut TcpStream,
    media_dir: Option<&Path>,
    fname: &str,
) -> std::io::Result<()> {
    let Some(dir) = media_dir else {
        return write_json(stream, 404, r#"{"error":"media sync disabled"}"#);
    };
    if !is_safe_media_filename(fname) {
        return write_json(stream, 400, r#"{"error":"invalid media filename"}"#);
    }
    let src = dir.join(fname);
    match std::fs::read(&src) {
        Ok(bytes) => write_bytes(stream, 200, "application/octet-stream", &bytes),
        Err(_) => write_json(stream, 404, r#"{"error":"media not found"}"#),
    }
}
