//! 受限 HTTP/1.1 请求解析、常量时间鉴权与前置于请求体读取的访问控制

use super::handlers;
use super::{
    MAX_HEADER_COUNT, MAX_HEADER_LINE_BYTES, MAX_HEADER_TOTAL_BYTES, MAX_REQUEST_LINE_BYTES,
    MAX_SYNC_PAYLOAD_BYTES,
};
use runotion_core::SqliteStore;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::time::Duration;

pub(super) enum LineRead {
    Eof,
    Line(String),
    TooLong,
}

/// 有上限的按行读取：单行超过 `max_bytes` 时立即返回 `TooLong`，
/// 防止对端持续发送无换行数据导致内存无限增长。
pub(super) fn read_line_bounded<R: BufRead>(
    reader: &mut R,
    max_bytes: usize,
) -> std::io::Result<LineRead> {
    let mut buf = Vec::new();
    let n = {
        let mut limited = (&mut *reader).take((max_bytes as u64).saturating_add(1));
        limited.read_until(b'\n', &mut buf)?
    };
    if n == 0 {
        return Ok(LineRead::Eof);
    }
    if !buf.ends_with(b"\n") || buf.len() > max_bytes {
        return Ok(LineRead::TooLong);
    }
    match String::from_utf8(buf) {
        Ok(line) => Ok(LineRead::Line(line)),
        Err(_) => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "request line is not valid UTF-8",
        )),
    }
}

/// 常量时间字节比较，避免 Token 前缀匹配的时序侧信道
pub(super) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff = a.len() ^ b.len();
    let max_len = a.len().max(b.len());
    for i in 0..max_len {
        let x = *a.get(i).unwrap_or(&0);
        let y = *b.get(i).unwrap_or(&0);
        diff |= usize::from(x ^ y);
    }
    diff == 0
}

pub(super) fn handle_connection(
    mut stream: TcpStream,
    store: &SqliteStore,
    expected_token: &str,
    media_dir: Option<&Path>,
) -> std::io::Result<()> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));

    let mut reader = BufReader::new(stream.try_clone()?);
    let request_line = match read_line_bounded(&mut reader, MAX_REQUEST_LINE_BYTES)? {
        LineRead::Eof => return Ok(()),
        LineRead::TooLong => {
            return write_json(&mut stream, 431, r#"{"error":"request line too large"}"#);
        }
        LineRead::Line(line) => line,
    };
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");

    let mut content_length: usize = 0;
    let mut auth_header = String::new();
    let mut total_header_bytes = 0usize;
    let mut header_count = 0usize;
    loop {
        let line = match read_line_bounded(&mut reader, MAX_HEADER_LINE_BYTES)? {
            LineRead::Eof => break,
            LineRead::TooLong => {
                return write_json(&mut stream, 431, r#"{"error":"header line too large"}"#);
            }
            LineRead::Line(line) => line,
        };
        total_header_bytes = total_header_bytes.saturating_add(line.len());
        header_count += 1;
        if total_header_bytes > MAX_HEADER_TOTAL_BYTES || header_count > MAX_HEADER_COUNT {
            return write_json(&mut stream, 431, r#"{"error":"headers too large"}"#);
        }
        if line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                content_length = v.trim().parse().unwrap_or(0);
            } else if k.eq_ignore_ascii_case("authorization") {
                auth_header = v.trim().to_string();
            }
        }
    }

    if method == "GET" && path == "/health" {
        return write_json(&mut stream, 200, r#"{"ok":true,"service":"runotion-syncd"}"#);
    }

    // 必须在分配/读取请求体之前完成鉴权，避免未认证请求耗尽 24MB 内存与连接线程
    if !expected_token.trim().is_empty() {
        let expected = format!("Bearer {}", expected_token.trim());
        if !constant_time_eq(auth_header.trim().as_bytes(), expected.as_bytes()) {
            return write_json(&mut stream, 401, r#"{"error":"unauthorized"}"#);
        }
    }

    if content_length > MAX_SYNC_PAYLOAD_BYTES {
        return write_json(&mut stream, 413, r#"{"error":"payload too large"}"#);
    }

    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        reader.read_exact(&mut body)?;
    }

    match (method, path) {
        ("POST", "/v1/sync/push") => handlers::handle_push(&mut stream, store, &body),
        ("POST", "/v1/sync/pull") => handlers::handle_pull(&mut stream, store, &body),
        ("GET", "/v1/media/list") => handlers::handle_media_list(&mut stream, media_dir),
        ("PUT", p) if p.starts_with("/v1/media/") => {
            let fname = p.trim_start_matches("/v1/media/");
            handlers::handle_media_put(&mut stream, media_dir, fname, &body)
        }
        ("GET", p) if p.starts_with("/v1/media/") => {
            let fname = p.trim_start_matches("/v1/media/");
            handlers::handle_media_get(&mut stream, media_dir, fname)
        }
        _ => write_json(&mut stream, 404, r#"{"error":"not found"}"#),
    }
}

pub(super) fn write_bytes(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let reason = if status == 200 { "OK" } else { "Error" };
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

pub(super) fn write_json(stream: &mut TcpStream, status: u16, body: &str) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        413 => "Payload Too Large",
        431 => "Request Header Fields Too Large",
        503 => "Service Unavailable",
        _ => "Internal Server Error",
    };
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(resp.as_bytes())?;
    stream.flush()
}
