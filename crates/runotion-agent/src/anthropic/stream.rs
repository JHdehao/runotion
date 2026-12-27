//! Anthropic SSE 事件解析与跨事件流状态。

use crate::error::{AgentError, AgentResult};
use crate::llm::{StreamDelta, ThinkingBlock};
use serde_json::Value;

/// 跨事件解析状态：Anthropic content block index → 工具调用序号
#[derive(Debug, Default)]
pub struct AnthropicStreamState {
    /// (content_block_index, tool_index)
    pub tool_blocks: Vec<(usize, usize)>,
    pub next_tool_index: usize,
    pub input_tokens: u64,
    /// 正在累积的思考块：(content_block_index, block)
    pub open_thinking: Vec<(usize, ThinkingBlock)>,
}

/// 解析一帧（`event` 名 + `data` JSON）：
/// - `message_start` → 记录 `message.usage.input_tokens`；
/// - `content_block_start`：`tool_use` → ToolCallStart{index: 分配的工具序号, id, name}；
/// - `content_block_delta`：`text_delta` → Text；`thinking_delta` → Reasoning；`input_json_delta.partial_json` 非空 → ToolCallArgs；
/// - `message_delta`：`delta.stop_reason` → Finish；`usage.output_tokens` → Usage{prompt: input_tokens, completion}；
/// - `error` → `AgentError::Protocol(error.message)`；`ping`/`content_block_stop`/`message_stop`/未知 → 空 Vec。
pub fn parse_event(
    event: &str,
    data: &str,
    state: &mut AnthropicStreamState,
) -> AgentResult<Vec<StreamDelta>> {
    match event {
        "message_start"
        | "content_block_start"
        | "content_block_delta"
        | "content_block_stop"
        | "message_delta"
        | "message_stop"
        | "error" => {}
        _ => return Ok(Vec::new()),
    }
    let value: Value = serde_json::from_str(data.trim())
        .map_err(|e| AgentError::Protocol(format!("invalid json: {e}")))?;
    let mut out = Vec::new();
    match event {
        "message_start" => {
            state.input_tokens = value
                .get("message")
                .and_then(|m| m.get("usage"))
                .and_then(|u| u.get("input_tokens"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
        }
        "content_block_start" => {
            let block_index = value.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            let block = value.get("content_block");
            match block
                .and_then(|b| b.get("type"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
            {
                "thinking" => {
                    let text = block
                        .and_then(|b| b.get("thinking"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let signature = block
                        .and_then(|b| b.get("signature"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    if !text.is_empty() {
                        out.push(StreamDelta::Reasoning(text.clone()));
                    }
                    state
                        .open_thinking
                        .push((block_index, ThinkingBlock::thinking(text, signature)));
                }
                "redacted_thinking" => {
                    let data = block
                        .and_then(|b| b.get("data"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    out.push(StreamDelta::ThinkingBlock(ThinkingBlock::redacted(data)));
                }
                "tool_use" => {
                    let tool_index = state.next_tool_index;
                    state.next_tool_index += 1;
                    state.tool_blocks.push((block_index, tool_index));
                    let id = block
                        .and_then(|b| b.get("id"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let name = block
                        .and_then(|b| b.get("name"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    out.push(StreamDelta::ToolCallStart {
                        index: tool_index,
                        id,
                        name,
                    });
                }
                _ => {}
            }
        }
        "content_block_stop" => {
            let block_index = value.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            if let Some(pos) = state
                .open_thinking
                .iter()
                .position(|(bi, _)| *bi == block_index)
            {
                let (_, block) = state.open_thinking.remove(pos);
                out.push(StreamDelta::ThinkingBlock(block));
            }
        }
        "message_stop" => {
            // 异常续流时兜底：把未收到 content_block_stop 的思考块也交付出去
            for (_, block) in state.open_thinking.drain(..) {
                out.push(StreamDelta::ThinkingBlock(block));
            }
        }
        "content_block_delta" => {
            let block_index = value.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            if let Some(delta) = value.get("delta") {
                match delta.get("type").and_then(|v| v.as_str()) {
                    Some("text_delta") => {
                        if let Some(text) = delta.get("text").and_then(|v| v.as_str())
                            && !text.is_empty()
                        {
                            out.push(StreamDelta::Text(text.to_string()));
                        }
                    }
                    Some("thinking_delta") => {
                        if let Some(thinking) = delta.get("thinking").and_then(|v| v.as_str())
                            && !thinking.is_empty()
                        {
                            if let Some((_, block)) = state
                                .open_thinking
                                .iter_mut()
                                .find(|(bi, _)| *bi == block_index)
                            {
                                block.thinking.push_str(thinking);
                            }
                            out.push(StreamDelta::Reasoning(thinking.to_string()));
                        }
                    }
                    Some("signature_delta") => {
                        if let Some(signature) = delta.get("signature").and_then(|v| v.as_str())
                            && !signature.is_empty()
                            && let Some((_, block)) = state
                                .open_thinking
                                .iter_mut()
                                .find(|(bi, _)| *bi == block_index)
                        {
                            block.signature.push_str(signature);
                        }
                    }
                    Some("input_json_delta") => {
                        if let Some(partial) = delta.get("partial_json").and_then(|v| v.as_str())
                            && !partial.is_empty()
                        {
                            // block_index 是全部内容块的序号，而非工具序号；
                            // 缺失 tool_use 映射属于协议异常，不能用 block_index 猜测以免污染其他工具调用。
                            let Some(tool_index) = state
                                .tool_blocks
                                .iter()
                                .find(|(bi, _)| *bi == block_index)
                                .map(|(_, ti)| *ti)
                            else {
                                return Err(AgentError::Protocol(format!(
                                    "input_json_delta for unknown tool block index {block_index}"
                                )));
                            };
                            out.push(StreamDelta::ToolCallArgs {
                                index: tool_index,
                                delta: partial.to_string(),
                            });
                        }
                    }
                    _ => {}
                }
            }
        }
        "message_delta" => {
            if let Some(reason) = value
                .get("delta")
                .and_then(|d| d.get("stop_reason"))
                .and_then(|v| v.as_str())
                && !reason.is_empty()
            {
                out.push(StreamDelta::Finish {
                    reason: reason.to_string(),
                });
            }
            if let Some(output) = value
                .get("usage")
                .and_then(|u| u.get("output_tokens"))
                .and_then(|v| v.as_u64())
            {
                out.push(StreamDelta::Usage {
                    prompt_tokens: state.input_tokens,
                    completion_tokens: output,
                });
            }
        }
        "error" => {
            let message = value
                .get("error")
                .and_then(|e| e.get("message"))
                .and_then(|v| v.as_str())
                .or_else(|| value.get("message").and_then(|v| v.as_str()))
                .unwrap_or("unknown stream error");
            return Err(AgentError::Protocol(message.to_string()));
        }
        _ => {}
    }
    Ok(out)
}

/// 处理一帧 Anthropic SSE；返回 `true` 表示收到 `message_stop` 应结束读取。
pub(super) fn handle_sse_event(
    event: &str,
    data: &str,
    state: &mut AnthropicStreamState,
    saw_finish: &mut bool,
    on_delta: &mut dyn FnMut(StreamDelta),
) -> AgentResult<bool> {
    for delta in parse_event(event, data, state)? {
        if matches!(delta, StreamDelta::Finish { .. }) {
            *saw_finish = true;
        }
        on_delta(delta);
    }
    Ok(event == "message_stop")
}
