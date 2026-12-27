//! MCP HTTP/1.1 传输层：有界请求行/Header 读取、Body 大小硬上限与总读取截止时间

use super::OnWriteCallback;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

const MAX_REQUEST_LINE_BYTES: usize = 8 * 1024;
const MAX_HEADER_LINE_BYTES: usize = 8 * 1024;
const MAX_HEADER_BYTES: usize = 32 * 1024;
const MAX_HEADERS: usize = 64;
const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;
/// 单连接读取整个请求（请求行 + Headers + Body）的总截止时间，防止慢速滴流无限占用连接
const REQUEST_DEADLINE: Duration = Duration::from_secs(10);

enum LineError {
    TooLarge,
    Timeout,
    Io,
}

fn map_read_error(err: std::io::Error) -> LineError {
    match err.kind() {
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => LineError::Timeout,
        _ => LineError::Io,
    }
}

/// 有界读取一行（含换行符），同时受单行字节上限与总截止时间约束
fn read_line_bounded(
    reader: &mut BufReader<TcpStream>,
    max_bytes: usize,
    deadline: Instant,
) -> Result<Option<Vec<u8>>, LineError> {
    let mut buf = Vec::new();
    loop {
        let now = Instant::now();
        if now >= deadline {
            return Err(LineError::Timeout);
        }
        let remaining = deadline.saturating_duration_since(now);
        let _ = reader
            .get_ref()
            .set_read_timeout(Some(remaining.max(Duration::from_millis(1))));
        let (found, take) = {
            let available = reader.fill_buf().map_err(map_read_error)?;
            if available.is_empty() {
                return Ok(None);
            }
            let take = available
                .iter()
                .position(|&b| b == b'\n')
                .map_or(available.len(), |pos| pos + 1);
            let found = available[take - 1] == b'\n';
            if buf.len() + take > max_bytes {
                return Err(LineError::TooLarge);
            }
            buf.extend_from_slice(&available[..take]);
            (found, take)
        };
        reader.consume(take);
        if found {
            break;
        }
    }
    Ok(Some(buf))
}

/// 在同一个总截止时间下循环读取定长 Body，避免滴流连接绕过单次 syscall 超时
fn read_body_bounded(
    reader: &mut BufReader<TcpStream>,
    len: usize,
    deadline: Instant,
) -> Result<Vec<u8>, LineError> {
    let mut body = vec![0u8; len];
    let mut filled = 0usize;
    while filled < len {
        let now = Instant::now();
        if now >= deadline {
            return Err(LineError::Timeout);
        }
        let remaining = deadline.saturating_duration_since(now);
        let _ = reader
            .get_ref()
            .set_read_timeout(Some(remaining.max(Duration::from_millis(1))));
        match reader.read(&mut body[filled..]) {
            Ok(0) => return Err(LineError::Io),
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(map_read_error(e)),
        }
    }
    Ok(body)
}

fn write_protocol_error(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    message: &str,
    allow_origin: Option<&str>,
) {
    let body = json!({ "error": message }).to_string();
    write_http(stream, status, reason, &body, allow_origin);
}

pub(super) fn handle_connection(
    mut stream: TcpStream,
    store: &runotion_core::SqliteStore,
    retriever: &runotion_agent::retrieval::HybridRetriever,
    on_write: Option<&OnWriteCallback>,
) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let deadline = Instant::now() + REQUEST_DEADLINE;
    let Ok(cloned) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(cloned);

    let request_line = match read_line_bounded(&mut reader, MAX_REQUEST_LINE_BYTES, deadline) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return,
        Err(LineError::TooLarge) => {
            write_protocol_error(
                &mut stream,
                431,
                "Request Header Fields Too Large",
                "request line too long",
                None,
            );
            return;
        }
        Err(LineError::Timeout) => {
            write_protocol_error(&mut stream, 408, "Request Timeout", "request timeout", None);
            return;
        }
        Err(LineError::Io) => return,
    };
    let request_line = String::from_utf8_lossy(&request_line);
    let request_line = request_line.trim_end_matches(['\r', '\n']);
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("/");

    let mut content_length: Option<usize> = None;
    let mut content_type = String::new();
    let mut origin: Option<String> = None;
    let mut host = String::new();
    let mut header_count = 0usize;
    let mut header_bytes = 0usize;

    loop {
        let line = match read_line_bounded(&mut reader, MAX_HEADER_LINE_BYTES, deadline) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => break,
            Err(LineError::TooLarge) => {
                write_protocol_error(
                    &mut stream,
                    431,
                    "Request Header Fields Too Large",
                    "header line too long",
                    None,
                );
                return;
            }
            Err(LineError::Timeout) => {
                write_protocol_error(&mut stream, 408, "Request Timeout", "request timeout", None);
                return;
            }
            Err(LineError::Io) => return,
        };
        let line = String::from_utf8_lossy(&line);
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        header_count += 1;
        header_bytes = header_bytes.saturating_add(line.len());
        if header_count > MAX_HEADERS || header_bytes > MAX_HEADER_BYTES {
            write_protocol_error(
                &mut stream,
                431,
                "Request Header Fields Too Large",
                "too many or too large headers",
                None,
            );
            return;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            let key = k.trim();
            let value = v.trim();
            if key.eq_ignore_ascii_case("content-length") {
                match value.parse::<usize>() {
                    Ok(parsed) => {
                        if let Some(prev) = content_length
                            && prev != parsed
                        {
                            write_protocol_error(
                                &mut stream,
                                400,
                                "Bad Request",
                                "conflicting Content-Length",
                                None,
                            );
                            return;
                        }
                        content_length = Some(parsed);
                    }
                    Err(_) => {
                        write_protocol_error(
                            &mut stream,
                            400,
                            "Bad Request",
                            "invalid Content-Length",
                            None,
                        );
                        return;
                    }
                }
            } else if key.eq_ignore_ascii_case("content-type") {
                content_type = value.to_string();
            } else if key.eq_ignore_ascii_case("origin") {
                origin = Some(value.to_string());
            } else if key.eq_ignore_ascii_case("host") {
                host = value.to_string();
            }
        }
    }
    let content_length = content_length.unwrap_or(0);

    // 校验 Host（防 DNS rebinding）与 Origin（仅允许可信应用 / 本地开发源）
    if !is_loopback_host(&host) {
        write_protocol_error(&mut stream, 403, "Forbidden", "forbidden host", None);
        return;
    }
    let allow_origin = match origin.as_deref() {
        Some(o) if is_allowed_origin(o) => Some(o.to_string()),
        Some(_) => {
            write_protocol_error(&mut stream, 403, "Forbidden", "forbidden origin", None);
            return;
        }
        None => None,
    };

    if method == "OPTIONS" {
        write_http(&mut stream, 204, "No Content", "", allow_origin.as_deref());
        return;
    }

    if method == "GET" && (path == "/health" || path == "/") {
        let body = json!({
            "ok": true,
            "server": "runotion-mcp",
            "version": env!("CARGO_PKG_VERSION"),
            "protocolVersion": "2024-11-05",
            "tools": runotion_agent::tools::tool_specs(true).len()
                + super::tools::extended_mcp_tool_specs().len(),
        })
        .to_string();
        write_http(&mut stream, 200, "OK", &body, allow_origin.as_deref());
        return;
    }

    if method != "POST" || (path != "/mcp" && path != "/") {
        let body = json!({"error": "not found; POST /mcp or GET /health"}).to_string();
        write_http(&mut stream, 404, "Not Found", &body, allow_origin.as_deref());
        return;
    }

    // 在读取 Body 前按声明的 Content-Length 拒绝超限请求，未读的剩余体随连接关闭丢弃
    if content_length > MAX_BODY_BYTES {
        write_protocol_error(
            &mut stream,
            413,
            "Payload Too Large",
            "request body exceeds 2 MiB limit",
            allow_origin.as_deref(),
        );
        return;
    }

    // 强制 JSON Content-Type，阻止跨站 no-cors text/plain 简单请求绕过预检直接触发写操作
    if !is_json_content_type(&content_type) {
        write_protocol_error(
            &mut stream,
            415,
            "Unsupported Media Type",
            "Content-Type must be application/json",
            allow_origin.as_deref(),
        );
        return;
    }

    let body_bytes = if content_length > 0 {
        match read_body_bounded(&mut reader, content_length, deadline) {
            Ok(bytes) => bytes,
            Err(LineError::Timeout) => {
                write_protocol_error(
                    &mut stream,
                    408,
                    "Request Timeout",
                    "request body timeout",
                    allow_origin.as_deref(),
                );
                return;
            }
            Err(_) => {
                let err = super::tools::json_rpc_error(
                    Value::Null,
                    -32700,
                    "failed to read request body",
                );
                write_http(
                    &mut stream,
                    400,
                    "Bad Request",
                    &err.to_string(),
                    allow_origin.as_deref(),
                );
                return;
            }
        }
    } else {
        Vec::new()
    };

    let parsed: Value = match serde_json::from_slice(&body_bytes) {
        Ok(v) => v,
        Err(e) => {
            let err = super::tools::json_rpc_error(
                Value::Null,
                -32700,
                &format!("invalid json: {e}"),
            );
            write_http(
                &mut stream,
                400,
                "Bad Request",
                &err.to_string(),
                allow_origin.as_deref(),
            );
            return;
        }
    };

    let (status_code, status_text, resp_body) =
        super::tools::dispatch_rpc(&parsed, store, retriever, on_write);
    write_http(
        &mut stream,
        status_code,
        status_text,
        &resp_body,
        allow_origin.as_deref(),
    );
}

pub(super) fn is_json_content_type(value: &str) -> bool {
    value
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .eq_ignore_ascii_case("application/json")
}

pub(super) fn is_loopback_host(host_header: &str) -> bool {
    let host = host_header.trim();
    if host.is_empty() {
        return false;
    }
    let name = if let Some(rest) = host.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else if host.matches(':').count() == 1 {
        host.split(':').next().unwrap_or("")
    } else {
        host
    };
    name.eq_ignore_ascii_case("localhost") || name == "127.0.0.1" || name == "::1"
}

pub(super) fn is_allowed_origin(origin: &str) -> bool {
    let o = origin.trim();
    if o.eq_ignore_ascii_case("tauri://localhost")
        || o.eq_ignore_ascii_case("http://tauri.localhost")
        || o.eq_ignore_ascii_case("https://tauri.localhost")
    {
        return true;
    }
    let Some((scheme, rest)) = o.split_once("://") else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    let authority = rest.split('/').next().unwrap_or("");
    let host = if let Some(after) = authority.strip_prefix('[') {
        after.split(']').next().unwrap_or("")
    } else {
        authority.split(':').next().unwrap_or("")
    };
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1"
}

pub(super) fn write_http(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    body: &str,
    allow_origin: Option<&str>,
) {
    let cors = match allow_origin {
        Some(origin) if !origin.contains(['\r', '\n']) => format!(
            "Access-Control-Allow-Origin: {origin}\r\n\
             Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n\
             Access-Control-Allow-Headers: Content-Type\r\n\
             Vary: Origin\r\n"
        ),
        _ => String::new(),
    };
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: application/json; charset=utf-8\r\n\
         X-Content-Type-Options: nosniff\r\n\
         {cors}\
         Content-Length: {}\r\n\
         Connection: close\r\n\r\n{}",
        body.len(),
        body
    );
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();
}
