//! 增量 SSE（Server-Sent Events）解析器：字节流分块任意切割（含 UTF-8 多字节被切断、`\r\n`/`\n`/`\r` 混用）均能正确成帧。
//!
//! 【P2-2 施工区】签名为 AGY 契约，函数体由 CC 实现。

/// 一帧 SSE 事件
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SseEvent {
    /// `event:` 字段（Anthropic 使用；OpenAI 兼容通常为 None）
    pub event: Option<String>,
    /// 多行 `data:` 以 `\n` 连接；`data:` 后的单个前导空格需去掉
    pub data: String,
}

/// 单行 SSE 最大缓冲字节数：防止无换行的恶意/异常流无限增长直至 OOM。
pub const MAX_LINE_BYTES: usize = 1024 * 1024;
/// 单个事件累计 `data` 最大字节数（多行 `data:` 总和）。
pub const MAX_EVENT_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Default)]
pub struct SseParser {
    buf: Vec<u8>,
    event: Option<String>,
    data: Vec<String>,
    data_bytes: usize,
    /// 正在丢弃一条超长行，直到遇到下一个换行符
    skipping_line: bool,
    /// 被丢弃的超长行以 `\r` 结束时，下一块开头的 `\n` 需要吞掉
    skip_after_cr: bool,
    /// 上一块以 `\r` 结束（可能属于 `\r\n`），下一块开头的 `\n` 需要吞掉
    pending_cr: bool,
    /// 当前事件累计 data 超限，丢弃至空行
    dropping_event: bool,
}

impl SseParser {
    pub fn new() -> Self {
        Self::default()
    }

    fn reset_data(&mut self) {
        self.data.clear();
        self.data_bytes = 0;
    }

    /// 当前事件已损坏（含被丢弃的超长行）：丢到下一个空行边界为止。
    fn poison_event(&mut self) {
        self.dropping_event = true;
        self.event = None;
        self.reset_data();
    }

    /// 喂入任意字节块，返回本块内完成的所有事件（空行分隔一帧）。
    /// 规则：`:` 开头为注释（keep-alive）忽略；无 data 行的空帧不产出；未知字段（`id:`/`retry:`）忽略。
    /// 超长行（> [`MAX_LINE_BYTES`]）被丢弃至行尾并丢弃其所在事件；单事件 `data` 超过 [`MAX_EVENT_BYTES`] 时丢弃该帧。
    pub fn push(&mut self, chunk: &[u8]) -> Vec<SseEvent> {
        let mut out = Vec::new();
        let mut rest = chunk;
        while !rest.is_empty() {
            if self.pending_cr {
                self.pending_cr = false;
                if rest[0] == b'\n' {
                    rest = &rest[1..];
                    if rest.is_empty() {
                        break;
                    }
                }
            }
            if self.skip_after_cr {
                self.skip_after_cr = false;
                if rest[0] == b'\n' {
                    rest = &rest[1..];
                    if rest.is_empty() {
                        break;
                    }
                }
            }
            if self.skipping_line {
                let Some(pos) = rest.iter().position(|&b| b == b'\n' || b == b'\r') else {
                    break;
                };
                let delim = rest[pos];
                rest = &rest[pos + 1..];
                self.skipping_line = false;
                if delim == b'\r' {
                    if rest.is_empty() {
                        self.skip_after_cr = true;
                    } else if rest[0] == b'\n' {
                        rest = &rest[1..];
                    }
                }
                continue;
            }
            let Some(pos) = rest.iter().position(|&b| b == b'\n' || b == b'\r') else {
                if self.buf.len().saturating_add(rest.len()) > MAX_LINE_BYTES {
                    self.buf.clear();
                    self.skipping_line = true;
                    self.poison_event();
                } else {
                    self.buf.extend_from_slice(rest);
                }
                break;
            };
            let segment = &rest[..pos];
            if self.buf.len().saturating_add(segment.len()) > MAX_LINE_BYTES {
                self.buf.clear();
                self.skipping_line = true;
                self.poison_event();
                rest = &rest[pos..];
                continue;
            }
            self.buf.extend_from_slice(segment);
            let line = String::from_utf8_lossy(&self.buf).into_owned();
            self.buf.clear();
            self.handle_line(line, &mut out);
            let delim = rest[pos];
            rest = &rest[pos + 1..];
            if delim == b'\r' {
                if rest.is_empty() {
                    self.pending_cr = true;
                } else if rest[0] == b'\n' {
                    rest = &rest[1..];
                }
            }
        }
        out
    }

    /// 流结束：若缓冲区还残留未以空行结束的一帧，按完整帧产出
    pub fn finish(&mut self) -> Option<SseEvent> {
        let flushed = self.push(b"\n");
        if let Some(ev) = flushed.into_iter().last() {
            self.event = None;
            self.reset_data();
            self.dropping_event = false;
            return Some(ev);
        }
        if self.dropping_event {
            self.event = None;
            self.reset_data();
            self.dropping_event = false;
            return None;
        }
        if self.data.is_empty() {
            self.event = None;
            return None;
        }
        let data = std::mem::take(&mut self.data).join("\n");
        self.data_bytes = 0;
        let event = self.event.take();
        Some(SseEvent { event, data })
    }

    fn handle_line(&mut self, line: String, out: &mut Vec<SseEvent>) {
        if line.is_empty() {
            self.skipping_line = false;
            if self.dropping_event {
                self.dropping_event = false;
                self.event = None;
                self.reset_data();
                return;
            }
            if !self.data.is_empty() {
                out.push(SseEvent {
                    event: self.event.take(),
                    data: std::mem::take(&mut self.data).join("\n"),
                });
                self.data_bytes = 0;
            } else {
                self.event = None;
            }
            return;
        }
        if line.starts_with(':') {
            return;
        }
        let (field, value) = match line.find(':') {
            Some(idx) => (&line[..idx], &line[idx + 1..]),
            None => (line.as_str(), ""),
        };
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "event" => {
                if !self.dropping_event {
                    self.event = Some(value.to_string());
                }
            }
            "data" if !self.dropping_event => {
                if self.data_bytes.saturating_add(value.len()) > MAX_EVENT_BYTES {
                    self.dropping_event = true;
                    self.event = None;
                    self.reset_data();
                } else {
                    self.data_bytes = self.data_bytes.saturating_add(value.len() + 1);
                    self.data.push(value.to_string());
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn feed(parser: &mut SseParser, input: &[u8]) -> Vec<SseEvent> {
        let mut out = parser.push(input);
        if let Some(ev) = parser.finish() {
            out.push(ev);
        }
        out
    }

    #[test]
    fn multiline_data_is_joined_with_newline() {
        let mut p = SseParser::new();
        let out = feed(&mut p, b"data: line1\ndata: line2\ndata:line3\n\n");
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].event, None);
        assert_eq!(out[0].data, "line1\nline2\nline3");
    }

    #[test]
    fn comments_and_unknown_fields_are_ignored() {
        let mut p = SseParser::new();
        let out = feed(
            &mut p,
            b": keep-alive\nid: 42\nretry: 1000\ndata: hello\n\n",
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].data, "hello");
        let empty = feed(&mut p, b": ping\n\n");
        assert!(empty.is_empty());
    }

    #[test]
    fn event_field_is_captured_and_reset() {
        let mut p = SseParser::new();
        let out = feed(
            &mut p,
            b"event: content_block_delta\ndata: {\"x\":1}\n\nevent: ping\n\ndata: next\n\n",
        );
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].event.as_deref(), Some("content_block_delta"));
        assert_eq!(out[0].data, "{\"x\":1}");
        assert_eq!(out[1].event, None);
        assert_eq!(out[1].data, "next");
    }

    #[test]
    fn byte_by_byte_and_whole_chunk_match_for_all_line_endings() {
        let raw =
            b"event: a\r\ndata: one\r\ndata: two\r\n\r\ndata: three\rdata: four\n\ndata: five\n\n";
        let mut whole = SseParser::new();
        let whole_out = feed(&mut whole, raw);
        let mut bytewise = SseParser::new();
        let mut byte_out = Vec::new();
        for b in raw {
            byte_out.extend(bytewise.push(std::slice::from_ref(b)));
        }
        if let Some(ev) = bytewise.finish() {
            byte_out.push(ev);
        }
        assert_eq!(whole_out, byte_out);
        assert_eq!(whole_out.len(), 3);
        assert_eq!(whole_out[0].event.as_deref(), Some("a"));
        assert_eq!(whole_out[0].data, "one\ntwo");
        assert_eq!(whole_out[1].data, "three\nfour");
        assert_eq!(whole_out[2].data, "five");
    }

    #[test]
    fn cr_at_chunk_boundary_waits_for_lf() {
        let mut p = SseParser::new();
        assert!(p.push(b"data: hi\r").is_empty());
        let out = p.push(b"\n\r\n");
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].data, "hi");
    }

    #[test]
    fn utf8_multibyte_split_across_chunks_is_intact() {
        let full = "data: 你好，世界\n\n".as_bytes();
        let mut p = SseParser::new();
        let cut = 8; // 落在「你」的多字节序列中间
        let mut out = p.push(&full[..cut]);
        assert!(out.is_empty());
        out.extend(p.push(&full[cut..]));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].data, "你好，世界");
    }

    #[test]
    fn finish_flushes_trailing_frame_without_blank_line() {
        let mut p = SseParser::new();
        assert!(
            p.push(b"event: message_stop\ndata: {\"type\":\"message_stop\"}")
                .is_empty()
        );
        let ev = p.finish().expect("residual frame");
        assert_eq!(ev.event.as_deref(), Some("message_stop"));
        assert_eq!(ev.data, "{\"type\":\"message_stop\"}");
        assert!(p.finish().is_none());
    }

    #[test]
    fn oversized_line_is_discarded_and_parser_recovers() {
        let mut p = SseParser::new();
        let huge = vec![b'a'; MAX_LINE_BYTES + 64];
        assert!(p.push(&huge).is_empty());
        assert!(p.buf.len() <= MAX_LINE_BYTES);
        let out = feed(&mut p, b"\n\ndata: ok\n\n");
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].data, "ok");
    }

    #[test]
    fn oversized_event_data_is_dropped_without_panicking() {
        let mut p = SseParser::new();
        let line = format!("data: {}\n", "x".repeat(MAX_EVENT_BYTES + 1));
        assert!(p.push(line.as_bytes()).is_empty());
        let out = feed(&mut p, b"\ndata: next\n\n");
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].data, "next");
    }

    #[test]
    fn oversized_line_poisons_in_progress_event() {
        // 同一事件已有 data 行，随后出现超长 data 行：整条事件必须丢弃而非发出截断帧
        let mut p = SseParser::new();
        assert!(
            p.push(b"event: content_block_delta\ndata: {\"a\":1}\n")
                .is_empty()
        );
        let huge = format!("data: {}\n", "x".repeat(MAX_LINE_BYTES + 1));
        assert!(p.push(huge.as_bytes()).is_empty());
        let out = p.push(b"\ndata: next\n\n");
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].event, None);
        assert_eq!(out[0].data, "next");

        // 超长行跨块且无换行（no-delimiter 分支）同样毒化当前事件
        let mut q = SseParser::new();
        assert!(q.push(b"data: partial\n").is_empty());
        let huge = vec![b'x'; MAX_LINE_BYTES + 1];
        assert!(q.push(&huge).is_empty());
        assert!(q.push(b"\n\n").is_empty());
        let out = q.push(b"data: ok\n\n");
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].data, "ok");
        assert!(q.finish().is_none());
    }

    #[test]
    fn finish_handles_trailing_cr_terminated_line() {
        let mut p = SseParser::new();
        assert!(p.push(b"data: tail\r").is_empty());
        let ev = p.finish().expect("frame");
        assert_eq!(ev.data, "tail");
    }
}
