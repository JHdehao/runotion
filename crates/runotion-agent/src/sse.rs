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

#[derive(Debug, Default)]
pub struct SseParser {
    buf: Vec<u8>,
    event: Option<String>,
    data: Vec<String>,
}

impl SseParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// 喂入任意字节块，返回本块内完成的所有事件（空行分隔一帧）。
    /// 规则：`:` 开头为注释（keep-alive）忽略；无 data 行的空帧不产出；未知字段（`id:`/`retry:`）忽略。
    pub fn push(&mut self, chunk: &[u8]) -> Vec<SseEvent> {
        self.buf.extend_from_slice(chunk);
        let mut out = Vec::new();
        let mut start = 0usize;
        let mut i = 0usize;
        while i < self.buf.len() {
            match self.buf[i] {
                b'\n' => {
                    let line = String::from_utf8_lossy(&self.buf[start..i]).into_owned();
                    self.handle_line(line, &mut out);
                    i += 1;
                    start = i;
                }
                b'\r' => {
                    if i + 1 < self.buf.len() {
                        let line = String::from_utf8_lossy(&self.buf[start..i]).into_owned();
                        self.handle_line(line, &mut out);
                        if self.buf[i + 1] == b'\n' {
                            i += 2;
                        } else {
                            i += 1;
                        }
                        start = i;
                    } else {
                        // `\r` 位于块末尾：等下一块判断是否为 `\r\n`
                        break;
                    }
                }
                _ => i += 1,
            }
        }
        if start > 0 {
            self.buf.drain(..start);
        }
        out
    }

    /// 流结束：若缓冲区还残留未以空行结束的一帧，按完整帧产出
    pub fn finish(&mut self) -> Option<SseEvent> {
        let flushed = self.push(b"\n");
        if let Some(ev) = flushed.into_iter().last() {
            self.event = None;
            self.data.clear();
            return Some(ev);
        }
        if self.data.is_empty() {
            self.event = None;
            return None;
        }
        let data = std::mem::take(&mut self.data).join("\n");
        let event = self.event.take();
        Some(SseEvent { event, data })
    }

    fn handle_line(&mut self, line: String, out: &mut Vec<SseEvent>) {
        if line.is_empty() {
            if !self.data.is_empty() {
                out.push(SseEvent {
                    event: self.event.take(),
                    data: std::mem::take(&mut self.data).join("\n"),
                });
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
            "event" => self.event = Some(value.to_string()),
            "data" => self.data.push(value.to_string()),
            _ => {}
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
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
    fn finish_handles_trailing_cr_terminated_line() {
        let mut p = SseParser::new();
        assert!(p.push(b"data: tail\r").is_empty());
        let ev = p.finish().expect("frame");
        assert_eq!(ev.data, "tail");
    }
}
