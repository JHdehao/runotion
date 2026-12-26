//! Anthropic Messages API 流式客户端。
//!
//! 【P2-2 施工区】签名为 AGY 契约，函数体由 CC 实现。

use crate::config::{ANTHROPIC_VERSION, ModelRoute};
use crate::error::{AgentError, AgentResult};
use crate::llm::{CancelToken, ChatRequest, ChatRole, LlmClient, StreamDelta};
use crate::sse::SseParser;
use serde_json::{Value, json};
use std::io::Read;
use std::time::Duration;

pub struct AnthropicClient {
    pub route: ModelRoute,
}

impl AnthropicClient {
    pub fn new(route: ModelRoute) -> Self {
        Self { route }
    }
}

/// 跨事件解析状态：Anthropic content block index → 工具调用序号
#[derive(Debug, Default)]
pub struct AnthropicStreamState {
    /// (content_block_index, tool_index)
    pub tool_blocks: Vec<(usize, usize)>,
    pub next_tool_index: usize,
    pub input_tokens: u64,
}

/// 构造 `/messages` 请求体：
/// - 所有 System 消息以 `\n\n` 合并为顶层 `"system"`；
/// - User → `{"role":"user","content":text}`；
/// - Assistant → content 数组：非空文本为 `{"type":"text"}`，每个 tool_call 为
///   `{"type":"tool_use","id","name","input": 解析 arguments（失败或空串用 {}）}`；
/// - 连续 Tool 消息合并进**同一条** `{"role":"user","content":[{"type":"tool_result","tool_use_id","content"}...]}`；
/// - 顶层 `"model","max_tokens","temperature","stream":true`，有工具时
///   `"tools":[{"name","description","input_schema"}]`。
pub fn build_request_body(req: &ChatRequest) -> Value {
    let system = req
        .messages
        .iter()
        .filter(|m| m.role == ChatRole::System)
        .map(|m| m.content.as_str())
        .collect::<Vec<_>>()
        .join("\n\n");

    let mut messages: Vec<Value> = Vec::new();
    let mut i = 0usize;
    while i < req.messages.len() {
        let msg = &req.messages[i];
        match msg.role {
            ChatRole::System => {
                i += 1;
            }
            ChatRole::User => {
                messages.push(json!({"role": "user", "content": msg.content}));
                i += 1;
            }
            ChatRole::Assistant => {
                let mut blocks: Vec<Value> = Vec::new();
                if !msg.content.is_empty() {
                    blocks.push(json!({"type": "text", "text": msg.content}));
                }
                for call in &msg.tool_calls {
                    let input = parse_tool_input(&call.arguments);
                    blocks.push(json!({
                        "type": "tool_use",
                        "id": call.id,
                        "name": call.name,
                        "input": input,
                    }));
                }
                messages.push(json!({"role": "assistant", "content": blocks}));
                i += 1;
            }
            ChatRole::Tool => {
                let mut results: Vec<Value> = Vec::new();
                while i < req.messages.len() && req.messages[i].role == ChatRole::Tool {
                    let tool = &req.messages[i];
                    results.push(json!({
                        "type": "tool_result",
                        "tool_use_id": tool.tool_call_id.clone().unwrap_or_default(),
                        "content": tool.content,
                    }));
                    i += 1;
                }
                messages.push(json!({"role": "user", "content": results}));
            }
        }
    }

    let mut body = json!({
        "model": req.model,
        "max_tokens": req.max_tokens,
        "temperature": req.temperature,
        "stream": true,
        "messages": messages,
    });
    if !system.is_empty()
        && let Some(obj) = body.as_object_mut()
    {
        obj.insert("system".into(), Value::String(system));
    }
    if let Some(effort) = req.reasoning_effort
        && let Some(budget) = effort.anthropic_budget()
        && let Some(obj) = body.as_object_mut()
    {
        obj.insert(
            "thinking".into(),
            json!({"type": "enabled", "budget_tokens": budget}),
        );
    }
    if !req.tools.is_empty()
        && let Some(obj) = body.as_object_mut()
    {
        let tools: Vec<Value> = req
            .tools
            .iter()
            .map(|t| {
                json!({
                    "name": t.name,
                    "description": t.description,
                    "input_schema": t.parameters,
                })
            })
            .collect();
        obj.insert("tools".into(), Value::Array(tools));
    }
    body
}

fn parse_tool_input(arguments: &str) -> Value {
    if arguments.trim().is_empty() {
        return json!({});
    }
    match serde_json::from_str::<Value>(arguments) {
        Ok(value) if value.is_object() => value,
        _ => json!({}),
    }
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
        | "message_delta"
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
            if block.and_then(|b| b.get("type")).and_then(|v| v.as_str()) == Some("tool_use") {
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
                            out.push(StreamDelta::Reasoning(thinking.to_string()));
                        }
                    }
                    Some("input_json_delta") => {
                        if let Some(partial) = delta.get("partial_json").and_then(|v| v.as_str())
                            && !partial.is_empty()
                        {
                            let tool_index = state
                                .tool_blocks
                                .iter()
                                .find(|(bi, _)| *bi == block_index)
                                .map(|(_, ti)| *ti)
                                .unwrap_or(block_index);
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

impl LlmClient for AnthropicClient {
    /// HTTP：POST `{base_url}/messages`，头 `x-api-key`、`anthropic-version: ANTHROPIC_VERSION`、
    /// `content-type: application/json`；其余超时/错误/取消/EOF 规则与 `OpenAiClient` 一致；`message_stop` 结束读取。
    fn stream_chat(
        &self,
        req: &ChatRequest,
        cancel: &CancelToken,
        on_delta: &mut dyn FnMut(StreamDelta),
    ) -> AgentResult<()> {
        let url = format!("{}/messages", self.route.base_url.trim_end_matches('/'));
        let body = build_request_body(req).to_string();
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_per_read(Some(Duration::from_secs(self.route.read_timeout_secs)))
            .build()
            .into();
        let mut request = agent
            .post(&url)
            .header("content-type", "application/json")
            .header("accept", "text/event-stream")
            .header("anthropic-version", ANTHROPIC_VERSION);
        if let Some(key) = self.route.api_key.as_deref()
            && !key.is_empty()
        {
            request = request.header("x-api-key", key);
        }
        let mut resp = request
            .send(body)
            .map_err(|e| AgentError::Http(e.to_string()))?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            let text = resp
                .body_mut()
                .with_config()
                .limit(2048)
                .read_to_string()
                .unwrap_or_default();
            return Err(AgentError::Http(format!("{status}: {text}")));
        }

        let mut reader = resp.into_body().into_reader();
        let mut parser = SseParser::new();
        let mut state = AnthropicStreamState::default();
        let mut saw_finish = false;
        let mut buf = [0u8; 4096];
        loop {
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let n = match reader.read(&mut buf) {
                Ok(n) => n,
                Err(e) => return Err(AgentError::Http(e.to_string())),
            };
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            if n == 0 {
                break;
            }
            for ev in parser.push(&buf[..n]) {
                let name = ev.event.clone().unwrap_or_default();
                if handle_sse_event(&name, &ev.data, &mut state, &mut saw_finish, on_delta)? {
                    return Ok(());
                }
            }
        }
        if let Some(ev) = parser.finish() {
            let name = ev.event.clone().unwrap_or_default();
            if handle_sse_event(&name, &ev.data, &mut state, &mut saw_finish, on_delta)? {
                return Ok(());
            }
        }
        if !saw_finish {
            on_delta(StreamDelta::Finish {
                reason: "eof".into(),
            });
        }
        Ok(())
    }
}

/// 处理一帧 Anthropic SSE；返回 `true` 表示收到 `message_stop` 应结束读取。
fn handle_sse_event(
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::llm::{ChatMessage, ToolCall, ToolSpec};

    fn req_with(messages: Vec<ChatMessage>, tools: Vec<ToolSpec>) -> ChatRequest {
        ChatRequest {
            model: "claude-test".into(),
            messages,
            tools,
            max_tokens: 512,
            temperature: 0.3,
            reasoning_effort: None,
        }
    }

    #[test]
    fn request_body_merges_system_and_maps_messages_and_tools() {
        let assistant = ChatMessage::assistant(
            "hello",
            vec![ToolCall {
                id: "toolu_1".into(),
                name: "read_page".into(),
                arguments: "{\"page_id\":\"p1\"}".into(),
            }],
        );
        let tools = vec![ToolSpec {
            name: "read_page".into(),
            description: "read".into(),
            parameters: json!({"type": "object"}),
        }];
        let body = build_request_body(&req_with(
            vec![
                ChatMessage::system("s1"),
                ChatMessage::system("s2"),
                ChatMessage::user("hi"),
                assistant,
                ChatMessage::tool_result("toolu_1", "result"),
            ],
            tools,
        ));
        assert_eq!(body["system"], "s1\n\ns2");
        assert_eq!(body["stream"], true);
        assert_eq!(body["max_tokens"], 512);
        assert!((body["temperature"].as_f64().unwrap() - 0.3).abs() < 1e-6);
        assert_eq!(body["messages"].as_array().unwrap().len(), 3);
        assert_eq!(body["messages"][0]["role"], "user");
        assert_eq!(body["messages"][0]["content"], "hi");
        let a = &body["messages"][1];
        assert_eq!(a["role"], "assistant");
        assert_eq!(a["content"][0]["type"], "text");
        assert_eq!(a["content"][0]["text"], "hello");
        assert_eq!(a["content"][1]["type"], "tool_use");
        assert_eq!(a["content"][1]["id"], "toolu_1");
        assert_eq!(a["content"][1]["name"], "read_page");
        assert_eq!(a["content"][1]["input"]["page_id"], "p1");
        let t = &body["messages"][2];
        assert_eq!(t["role"], "user");
        assert_eq!(t["content"][0]["type"], "tool_result");
        assert_eq!(t["content"][0]["tool_use_id"], "toolu_1");
        assert_eq!(t["content"][0]["content"], "result");
        assert_eq!(body["tools"][0]["name"], "read_page");
        assert_eq!(body["tools"][0]["input_schema"]["type"], "object");
    }

    #[test]
    fn request_body_invalid_tool_arguments_fall_back_to_empty_object() {
        let assistant = ChatMessage::assistant(
            "",
            vec![
                ToolCall {
                    id: "a".into(),
                    name: "n1".into(),
                    arguments: "not json".into(),
                },
                ToolCall {
                    id: "b".into(),
                    name: "n2".into(),
                    arguments: "".into(),
                },
            ],
        );
        let body = build_request_body(&req_with(vec![assistant], vec![]));
        let content = &body["messages"][0]["content"];
        assert_eq!(content[0]["input"], json!({}));
        assert_eq!(content[1]["input"], json!({}));
        assert!(body.get("tools").is_none());
        assert!(body.get("system").is_none());
    }

    #[test]
    fn consecutive_tool_messages_merge_into_single_user_message() {
        let body = build_request_body(&req_with(
            vec![
                ChatMessage::user("q"),
                ChatMessage::assistant("", vec![]),
                ChatMessage::tool_result("t1", "r1"),
                ChatMessage::tool_result("t2", "r2"),
                ChatMessage::user("next"),
            ],
            vec![],
        ));
        let msgs = body["messages"].as_array().unwrap();
        assert_eq!(msgs.len(), 4);
        assert_eq!(msgs[2]["role"], "user");
        let results = msgs[2]["content"].as_array().unwrap();
        assert_eq!(results.len(), 2);
        assert_eq!(results[0]["tool_use_id"], "t1");
        assert_eq!(results[1]["tool_use_id"], "t2");
        assert_eq!(msgs[3]["content"], "next");
    }

    #[test]
    fn parse_text_stream_events() {
        let mut state = AnthropicStreamState::default();
        assert!(
            parse_event(
                "message_start",
                r#"{"type":"message_start","message":{"usage":{"input_tokens":12}}}"#,
                &mut state
            )
            .unwrap()
            .is_empty()
        );
        assert_eq!(state.input_tokens, 12);
        let out = parse_event(
            "content_block_delta",
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"你好"}}"#,
            &mut state,
        )
        .unwrap();
        assert_eq!(out, vec![StreamDelta::Text("你好".into())]);
        for ev in [
            "ping",
            "content_block_stop",
            "message_stop",
            "unknown_event",
        ] {
            assert!(parse_event(ev, "{}", &mut state).unwrap().is_empty());
        }
    }

    #[test]
    fn parse_tool_use_blocks_with_interleaved_text() {
        let mut state = AnthropicStreamState::default();
        // block 0: text
        assert!(parse_event(
            "content_block_start",
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#,
            &mut state
        )
        .unwrap()
        .is_empty());
        // block 1: tool 0
        let start0 = parse_event(
            "content_block_start",
            r#"{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"toolu_0","name":"search_workspace","input":{}}}"#,
            &mut state,
        )
        .unwrap();
        assert_eq!(
            start0,
            vec![StreamDelta::ToolCallStart {
                index: 0,
                id: "toolu_0".into(),
                name: "search_workspace".into(),
            }]
        );
        // text delta on block 0
        let txt = parse_event(
            "content_block_delta",
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"abc"}}"#,
            &mut state,
        )
        .unwrap();
        assert_eq!(txt, vec![StreamDelta::Text("abc".into())]);
        // tool 0 args in two pieces on block 1
        let a1 = parse_event(
            "content_block_delta",
            r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"query\":"}}"#,
            &mut state,
        )
        .unwrap();
        assert_eq!(
            a1,
            vec![StreamDelta::ToolCallArgs {
                index: 0,
                delta: "{\"query\":".into(),
            }]
        );
        let a2 = parse_event(
            "content_block_delta",
            r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"\"rust\"}"}}"#,
            &mut state,
        )
        .unwrap();
        assert_eq!(
            a2,
            vec![StreamDelta::ToolCallArgs {
                index: 0,
                delta: "\"rust\"}".into(),
            }]
        );
        // block 2: tool 1
        let start1 = parse_event(
            "content_block_start",
            r#"{"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"toolu_1","name":"read_page","input":{}}}"#,
            &mut state,
        )
        .unwrap();
        assert_eq!(
            start1,
            vec![StreamDelta::ToolCallStart {
                index: 1,
                id: "toolu_1".into(),
                name: "read_page".into(),
            }]
        );
        let a3 = parse_event(
            "content_block_delta",
            r#"{"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{}"}}"#,
            &mut state,
        )
        .unwrap();
        assert_eq!(
            a3,
            vec![StreamDelta::ToolCallArgs {
                index: 1,
                delta: "{}".into(),
            }]
        );
    }

    #[test]
    fn parse_thinking_delta() {
        let mut state = AnthropicStreamState::default();
        let out = parse_event(
            "content_block_delta",
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"思考中"}}"#,
            &mut state,
        )
        .unwrap();
        assert_eq!(out, vec![StreamDelta::Reasoning("思考中".into())]);
        // 空串不产出
        let empty = parse_event(
            "content_block_delta",
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":""}}"#,
            &mut state,
        )
        .unwrap();
        assert!(empty.is_empty());
    }

    #[test]
    fn parse_message_delta_stop_reason_and_usage() {
        let mut state = AnthropicStreamState {
            input_tokens: 33,
            ..Default::default()
        };
        let out = parse_event(
            "message_delta",
            r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":17}}"#,
            &mut state,
        )
        .unwrap();
        assert_eq!(
            out,
            vec![
                StreamDelta::Finish {
                    reason: "end_turn".into()
                },
                StreamDelta::Usage {
                    prompt_tokens: 33,
                    completion_tokens: 17,
                },
            ]
        );
        let only_reason = parse_event(
            "message_delta",
            r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"}}"#,
            &mut state,
        )
        .unwrap();
        assert_eq!(
            only_reason,
            vec![StreamDelta::Finish {
                reason: "tool_use".into()
            }]
        );
    }

    #[test]
    fn parse_error_event_returns_protocol_error() {
        let mut state = AnthropicStreamState::default();
        let err = parse_event(
            "error",
            r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#,
            &mut state,
        )
        .unwrap_err();
        assert!(matches!(err, AgentError::Protocol(m) if m == "Overloaded"));
        let invalid = parse_event("content_block_delta", "{bad", &mut state).unwrap_err();
        assert!(matches!(invalid, AgentError::Protocol(_)));
    }
}
