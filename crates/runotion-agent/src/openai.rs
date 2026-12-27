//! OpenAI Chat Completions 兼容流式客户端（兼容 Ollama / LM Studio / vLLM / llama.cpp / OpenAI 官方）。
//!
//! 线格式参考：
//! ```text
//! : keep-alive
//! data: {"choices":[{"index":0,"delta":{"role":"assistant","content":""},"finish_reason":null}]}
//! data: {"choices":[{"index":0,"delta":{"reasoning_content":"The"},"finish_reason":null}]}
//! data: {"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"call_7780","type":"function","function":{"name":"search_pages","arguments":""}}]},"finish_reason":null}]}
//! data: {"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{\"query\":\""}}]},"finish_reason":null}]}
//! data: {"choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}],"usage":{"prompt_tokens":169,"completion_tokens":45}}
//! data: [DONE]
//! ```

use crate::config::ModelRoute;
use crate::error::{AgentError, AgentResult};
use crate::llm::{CancelToken, ChatMessage, ChatRequest, ChatRole, LlmClient, StreamDelta};
use crate::sse::SseParser;
use serde_json::{Value, json};
use std::io::Read;
use std::time::Duration;

pub struct OpenAiClient {
    pub route: ModelRoute,
}

impl OpenAiClient {
    pub fn new(route: ModelRoute) -> Self {
        Self { route }
    }
}

/// 构造 `/chat/completions` 请求体：
/// `{"model","messages","stream":true,"stream_options":{"include_usage":true},"max_tokens","temperature"}`，
/// 有工具时加 `"tools":[{"type":"function","function":{name,description,parameters}}]` 与 `"tool_choice":"auto"`。
/// 消息映射：Assistant 带 tool_calls 时输出 `tool_calls:[{id,type:"function",function:{name,arguments}}]`
/// （content 为空串时输出 `null`）；Tool 消息输出 `{"role":"tool","tool_call_id","content"}`。
pub fn build_request_body(req: &ChatRequest) -> Value {
    build_request_body_with_options(req, false, model_looks_like_reasoning(&req.model))
}

/// 按路由构造请求体：仅对本机/局域网/私有网（Ollama / vLLM / llama.cpp 等）发送
/// provider 扩展字段（`chat_template_kwargs` 与 `reasoning_effort`），远程标准端点
/// 只对已知推理模型发送 `reasoning_effort`，避免 gpt-4o 等严格服务端返回 400。
pub fn build_request_body_for_route(req: &ChatRequest, route: &ModelRoute) -> Value {
    let local = is_local_endpoint(&route.base_url);
    let reasoning = local
        || model_looks_like_reasoning(&route.model)
        || model_looks_like_reasoning(&req.model);
    build_request_body_with_options(req, local, reasoning)
}

fn is_local_endpoint(base_url: &str) -> bool {
    let Some((_, rest)) = base_url.split_once("://") else {
        return false;
    };
    let authority = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    if authority.is_empty() {
        return false;
    }
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let host = if let Some(bracketed) = host_port.strip_prefix('[') {
        bracketed.split(']').next().unwrap_or_default()
    } else {
        host_port.split(':').next().unwrap_or_default()
    };
    let host = host.to_ascii_lowercase();
    if host.is_empty() {
        return false;
    }
    if host == "localhost"
        || host.ends_with(".local")
        || host.ends_with(".lan")
        || host.ends_with(".internal")
    {
        return true;
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => {
                let octets = v4.octets();
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || (octets[0] == 100 && (64..=127).contains(&octets[1]))
            }
            std::net::IpAddr::V6(v6) => {
                let segments = v6.segments();
                v6.is_loopback()
                    || v6.is_unspecified()
                    || (segments[0] & 0xfe00) == 0xfc00
                    || (segments[0] & 0xffc0) == 0xfe80
            }
        };
    }
    // 无点主机名（如 Docker/K8s 服务名）通常也是本地/内网端点
    !host.contains('.')
}

fn model_looks_like_reasoning(model: &str) -> bool {
    let lower = model.trim().to_ascii_lowercase();
    let base = lower.rsplit('/').next().unwrap_or(&lower);
    base.starts_with("o1")
        || base.starts_with("o3")
        || base.starts_with("o4")
        || base.starts_with("gpt-5")
}

fn build_request_body_with_options(
    req: &ChatRequest,
    local_endpoint: bool,
    allow_reasoning: bool,
) -> Value {
    let mut messages = Vec::with_capacity(req.messages.len());
    for msg in &req.messages {
        messages.push(message_to_wire(msg));
    }
    let mut body = json!({
        "model": req.model,
        "messages": messages,
        "stream": true,
        "stream_options": {"include_usage": true},
        "max_tokens": req.max_tokens,
        "temperature": req.temperature,
    });
    if let Some(effort) = req.reasoning_effort
        && let Some(obj) = body.as_object_mut()
    {
        if allow_reasoning
            && let Some(raw) = effort.as_openai_str()
        {
            obj.insert("reasoning_effort".into(), Value::String(raw.into()));
        }
        if local_endpoint && effort == crate::config::ReasoningEffort::Off {
            obj.insert(
                "chat_template_kwargs".into(),
                json!({"enable_thinking": false}),
            );
        }
    }
    if !req.tools.is_empty() {
        let tools: Vec<Value> = req
            .tools
            .iter()
            .map(|t| {
                json!({
                    "type": "function",
                    "function": {
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.parameters,
                    }
                })
            })
            .collect();
        if let Some(obj) = body.as_object_mut() {
            obj.insert("tools".into(), Value::Array(tools));
            obj.insert("tool_choice".into(), Value::String("auto".into()));
        }
    }
    body
}

fn message_to_wire(msg: &ChatMessage) -> Value {
    match msg.role {
        ChatRole::System => json!({"role": "system", "content": msg.content}),
        ChatRole::User => json!({"role": "user", "content": msg.content}),
        ChatRole::Assistant => {
            let content = if msg.tool_calls.is_empty() || !msg.content.is_empty() {
                Value::String(msg.content.clone())
            } else {
                Value::Null
            };
            let mut out = json!({"role": "assistant", "content": content});
            if !msg.tool_calls.is_empty() {
                let calls: Vec<Value> = msg
                    .tool_calls
                    .iter()
                    .map(|c| {
                        json!({
                            "id": c.id,
                            "type": "function",
                            "function": {
                                "name": c.name,
                                "arguments": c.arguments,
                            }
                        })
                    })
                    .collect();
                if let Some(obj) = out.as_object_mut() {
                    obj.insert("tool_calls".into(), Value::Array(calls));
                }
            }
            out
        }
        ChatRole::Tool => json!({
            "role": "tool",
            "tool_call_id": msg.tool_call_id.clone().unwrap_or_default(),
            "content": msg.content,
        }),
    }
}

#[derive(Debug, Clone)]
struct ToolCallSlot {
    index: usize,
    id: String,
    name: String,
}

/// OpenAI 兼容流的工具调用身份状态：跨帧跟踪已分配的 `(index, id, name)`，
/// 兼容缺省/复用的 `index` 与非流式分片的完整工具调用。
#[derive(Debug, Default)]
pub struct OpenAiStreamState {
    slots: Vec<ToolCallSlot>,
    next_index: usize,
}

impl OpenAiStreamState {
    pub fn new() -> Self {
        Self::default()
    }

    fn next_free_index(&mut self) -> usize {
        let mut idx = self.next_index;
        while self.slots.iter().any(|s| s.index == idx) {
            idx = idx.saturating_add(1);
        }
        self.next_index = idx.saturating_add(1);
        idx
    }

    /// 返回 `(实际使用的 index, 是否应发射 ToolCallStart)`。
    fn resolve(&mut self, raw_index: Option<usize>, id: &str, name: &str) -> (usize, bool) {
        if let Some(index) = raw_index {
            if let Some(slot) = self.slots.iter_mut().find(|s| s.index == index) {
                let new_call = (!id.is_empty() && !slot.id.is_empty() && slot.id != id)
                    || (slot.id.is_empty()
                        && id.is_empty()
                        && !name.is_empty()
                        && !slot.name.is_empty()
                        && slot.name != name);
                if new_call {
                    let fresh = self.next_free_index();
                    self.slots.push(ToolCallSlot {
                        index: fresh,
                        id: id.to_string(),
                        name: name.to_string(),
                    });
                    return (fresh, true);
                }
                if slot.id.is_empty() && !id.is_empty() {
                    slot.id = id.to_string();
                }
                if slot.name.is_empty() && !name.is_empty() {
                    slot.name = name.to_string();
                }
                return (index, false);
            }
            if id.is_empty() && name.is_empty() {
                // 仅参数片段且无已登记调用：交给上层容错，不登记新调用
                return (index, false);
            }
            self.slots.push(ToolCallSlot {
                index,
                id: id.to_string(),
                name: name.to_string(),
            });
            self.next_index = self.next_index.max(index.saturating_add(1));
            return (index, true);
        }

        if !id.is_empty()
            && let Some(slot) = self
                .slots
                .iter_mut()
                .find(|s| !s.id.is_empty() && s.id == id)
        {
            if slot.name.is_empty() && !name.is_empty() {
                slot.name = name.to_string();
            }
            return (slot.index, false);
        }
        if !id.is_empty() || !name.is_empty() {
            let fresh = self.next_free_index();
            self.slots.push(ToolCallSlot {
                index: fresh,
                id: id.to_string(),
                name: name.to_string(),
            });
            return (fresh, true);
        }
        if let Some(slot) = self.slots.last() {
            (slot.index, false)
        } else {
            (0, false)
        }
    }
}

/// 解析单个 `data:` 负载为增量序列。
/// - `[DONE]` → 空 Vec；
/// - `delta.content` 非空 → Text；`delta.reasoning_content`（或 `reasoning`）非空 → Reasoning；
/// - `delta.tool_calls[i]`：按 `state` 分配/复用工具 index；带 `id`（或 `function.name`）且为新调用 → ToolCallStart；
///   `function.arguments` 非空 → ToolCallArgs；同一帧既开始又带参数时先 Start 后 Args；
/// - `finish_reason` 非 null → Finish；顶层 `usage` 存在 → Usage；
/// - 顶层 `error` 对象 → `AgentError::Protocol(message)`；非法 JSON → `AgentError::Protocol`。
pub fn parse_chunk(data: &str, state: &mut OpenAiStreamState) -> AgentResult<Vec<StreamDelta>> {
    let trimmed = data.trim();
    if trimmed == "[DONE]" {
        return Ok(Vec::new());
    }
    let value: Value = serde_json::from_str(trimmed)
        .map_err(|e| AgentError::Protocol(format!("invalid json: {e}")))?;
    if let Some(err) = value.get("error")
        && !err.is_null()
    {
        let message = err
            .get("message")
            .and_then(|m| m.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| err.to_string());
        return Err(AgentError::Protocol(message));
    }

    let mut out = Vec::new();
    let choice = value
        .get("choices")
        .and_then(|c| c.as_array())
        .and_then(|arr| arr.first());
    if let Some(choice) = choice {
        if let Some(delta) = choice.get("delta") {
            if let Some(text) = delta.get("content").and_then(|v| v.as_str())
                && !text.is_empty()
            {
                out.push(StreamDelta::Text(text.to_string()));
            }
            let reasoning = delta
                .get("reasoning_content")
                .and_then(|v| v.as_str())
                .or_else(|| delta.get("reasoning").and_then(|v| v.as_str()));
            if let Some(reasoning) = reasoning
                && !reasoning.is_empty()
            {
                out.push(StreamDelta::Reasoning(reasoning.to_string()));
            }
            if let Some(calls) = delta.get("tool_calls").and_then(|v| v.as_array()) {
                for tc in calls {
                    let raw_index = tc
                        .get("index")
                        .and_then(|v| v.as_u64())
                        .map(|v| v as usize);
                    let id = tc.get("id").and_then(|v| v.as_str()).unwrap_or("");
                    let name = tc
                        .get("function")
                        .and_then(|f| f.get("name"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let has_identity = !id.is_empty() || !name.is_empty();
                    let (index, start) = state.resolve(raw_index, id, name);
                    if start && has_identity {
                        out.push(StreamDelta::ToolCallStart {
                            index,
                            id: id.to_string(),
                            name: name.to_string(),
                        });
                    }
                    if let Some(args) = tc
                        .get("function")
                        .and_then(|f| f.get("arguments"))
                        .and_then(|v| v.as_str())
                        && !args.is_empty()
                    {
                        out.push(StreamDelta::ToolCallArgs {
                            index,
                            delta: args.to_string(),
                        });
                    }
                }
            }
        }
        if let Some(reason) = choice.get("finish_reason").and_then(|v| v.as_str())
            && !reason.is_empty()
        {
            out.push(StreamDelta::Finish {
                reason: reason.to_string(),
            });
        }
    }
    if let Some(usage) = value.get("usage")
        && !usage.is_null()
    {
        let prompt_tokens = usage
            .get("prompt_tokens")
            .and_then(|v| v.as_u64())
            .or_else(|| usage.get("input_tokens").and_then(|v| v.as_u64()))
            .unwrap_or(0);
        let completion_tokens = usage
            .get("completion_tokens")
            .and_then(|v| v.as_u64())
            .or_else(|| usage.get("output_tokens").and_then(|v| v.as_u64()))
            .unwrap_or(0);
        out.push(StreamDelta::Usage {
            prompt_tokens,
            completion_tokens,
        });
    }
    Ok(out)
}

impl LlmClient for OpenAiClient {
    /// HTTP：ureq 3 阻塞 POST `{base_url}/chat/completions`，`Accept: text/event-stream`，有 api_key 时 `Authorization: Bearer`；
    /// Agent 配置 `http_status_as_error(false)` + `timeout_per_read(route.read_timeout_secs)` + `timeout_connect(10s)`；
    /// 非 2xx → 读取最多 2KB 响应体 → `AgentError::Http("{status}: {body}")`；连接失败 → `AgentError::Http`；
    /// 以 4KB 缓冲循环 `read` 喂 `SseParser`，每次 read 前后检查 `cancel` → `AgentError::Cancelled`；
    /// 遇 `[DONE]` 结束；流提前 EOF 且未见 Finish 时补发 `Finish{reason:"eof"}`。
    fn stream_chat(
        &self,
        req: &ChatRequest,
        cancel: &CancelToken,
        on_delta: &mut dyn FnMut(StreamDelta),
    ) -> AgentResult<()> {
        let url = format!(
            "{}/chat/completions",
            self.route.base_url.trim_end_matches('/')
        );
        let body = build_request_body_for_route(req, &self.route).to_string();
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_per_read(Some(Duration::from_secs(self.route.read_timeout_secs)))
            .build()
            .into();
        let mut request = agent
            .post(&url)
            .header("content-type", "application/json")
            .header("accept", "text/event-stream");
        if let Some(key) = self.route.api_key.as_deref()
            && !key.is_empty()
        {
            request = request.header("authorization", format!("Bearer {key}"));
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
        let mut state = OpenAiStreamState::new();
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
                if handle_sse_payload(&ev.data, &mut state, &mut saw_finish, on_delta)? {
                    return Ok(());
                }
            }
        }
        if let Some(ev) = parser.finish()
            && handle_sse_payload(&ev.data, &mut state, &mut saw_finish, on_delta)?
        {
            return Ok(());
        }
        if !saw_finish {
            on_delta(StreamDelta::Finish {
                reason: "eof".into(),
            });
        }
        Ok(())
    }
}

/// 处理一个 SSE 帧的 data 负载；返回 `true` 表示收到 `[DONE]` 应结束读取。
fn handle_sse_payload(
    data: &str,
    state: &mut OpenAiStreamState,
    saw_finish: &mut bool,
    on_delta: &mut dyn FnMut(StreamDelta),
) -> AgentResult<bool> {
    if data.trim() == "[DONE]" {
        return Ok(true);
    }
    for delta in parse_chunk(data, state)? {
        if matches!(delta, StreamDelta::Finish { .. }) {
            *saw_finish = true;
        }
        on_delta(delta);
    }
    Ok(false)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::config::ModelRoute;
    use crate::llm::{ChatMessage, ToolCall, ToolSpec};

    fn req_with(messages: Vec<ChatMessage>, tools: Vec<ToolSpec>) -> ChatRequest {
        ChatRequest {
            model: "qwen-test".into(),
            messages,
            tools,
            max_tokens: 256,
            temperature: 0.2,
            reasoning_effort: None,
        }
    }

    #[test]
    fn request_body_basic_fields_and_no_tools() {
        let req = req_with(
            vec![ChatMessage::system("sys"), ChatMessage::user("hi")],
            vec![],
        );
        let body = build_request_body(&req);
        assert_eq!(body["model"], "qwen-test");
        assert_eq!(body["stream"], true);
        assert_eq!(body["stream_options"]["include_usage"], true);
        assert_eq!(body["max_tokens"], 256);
        assert_eq!(body["messages"][0]["role"], "system");
        assert_eq!(body["messages"][0]["content"], "sys");
        assert_eq!(body["messages"][1]["role"], "user");
        assert!(body.get("tools").is_none());
        assert!(body.get("tool_choice").is_none());
    }

    #[test]
    fn reasoning_effort_off_is_omitted_and_levels_are_mapped() {
        let local_route = ModelRoute {
            base_url: "http://127.0.0.1:11434/v1".into(),
            ..ModelRoute::default()
        };
        let remote_route = ModelRoute {
            base_url: "https://api.openai.com/v1".into(),
            model: "gpt-4o".into(),
            ..ModelRoute::default()
        };
        let mut req = req_with(vec![ChatMessage::user("hi")], vec![]);
        req.reasoning_effort = Some(crate::config::ReasoningEffort::Off);
        // 本机兼容端点：Off 通过 chat_template_kwargs 关闭思考
        let local_body = build_request_body_for_route(&req, &local_route);
        assert!(local_body.get("reasoning_effort").is_none());
        assert_eq!(local_body["chat_template_kwargs"]["enable_thinking"], false);
        // 默认/远程严格端点：不注入任何 provider 扩展字段
        let strict_body = build_request_body(&req);
        assert!(strict_body.get("reasoning_effort").is_none());
        assert!(strict_body.get("chat_template_kwargs").is_none());
        let remote_body = build_request_body_for_route(&req, &remote_route);
        assert!(remote_body.get("reasoning_effort").is_none());
        assert!(remote_body.get("chat_template_kwargs").is_none());

        for (effort, expected) in [
            (crate::config::ReasoningEffort::Low, "low"),
            (crate::config::ReasoningEffort::Medium, "medium"),
            (crate::config::ReasoningEffort::High, "high"),
        ] {
            let mut req = req_with(vec![ChatMessage::user("hi")], vec![]);
            req.reasoning_effort = Some(effort);
            let local_body = build_request_body_for_route(&req, &local_route);
            assert_eq!(local_body["reasoning_effort"], expected);
            assert!(local_body.get("chat_template_kwargs").is_none());
            // gpt-4o 非推理模型：不发送 reasoning_effort
            let remote_body = build_request_body_for_route(&req, &remote_route);
            assert!(remote_body.get("reasoning_effort").is_none());
            // 远程推理模型（o3）仍发送
            let mut reasoning_route = remote_route.clone();
            reasoning_route.model = "o3-mini".into();
            let reasoning_body = build_request_body_for_route(&req, &reasoning_route);
            assert_eq!(reasoning_body["reasoning_effort"], expected);
        }
    }

    #[test]
    fn tool_calls_without_index_allocate_sequential_indices() {
        let mut state = OpenAiStreamState::new();
        let first = parse_chunk(
            r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"id":"call_a","function":{"name":"read_page","arguments":"{\"a\":"}}]},"finish_reason":null}]}"#,
            &mut state,
        )
        .unwrap();
        assert_eq!(
            first,
            vec![
                StreamDelta::ToolCallStart {
                    index: 0,
                    id: "call_a".into(),
                    name: "read_page".into(),
                },
                StreamDelta::ToolCallArgs {
                    index: 0,
                    delta: "{\"a\":".into(),
                },
            ]
        );
        let fragment = parse_chunk(
            r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"function":{"arguments":"1}"}}]},"finish_reason":null}]}"#,
            &mut state,
        )
        .unwrap();
        assert_eq!(
            fragment,
            vec![StreamDelta::ToolCallArgs {
                index: 0,
                delta: "1}".into(),
            }]
        );
        let second = parse_chunk(
            r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"id":"call_b","function":{"name":"search_workspace","arguments":"{}"}}]},"finish_reason":null}]}"#,
            &mut state,
        )
        .unwrap();
        assert_eq!(
            second,
            vec![
                StreamDelta::ToolCallStart {
                    index: 1,
                    id: "call_b".into(),
                    name: "search_workspace".into(),
                },
                StreamDelta::ToolCallArgs {
                    index: 1,
                    delta: "{}".into(),
                },
            ]
        );
    }

    #[test]
    fn complete_tool_calls_reusing_index_with_new_id_get_fresh_index() {
        let mut state = OpenAiStreamState::new();
        let first = parse_chunk(
            r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"call_a","function":{"name":"read_page","arguments":"{}"}}]},"finish_reason":null}]}"#,
            &mut state,
        )
        .unwrap();
        assert_eq!(
            first,
            vec![
                StreamDelta::ToolCallStart {
                    index: 0,
                    id: "call_a".into(),
                    name: "read_page".into(),
                },
                StreamDelta::ToolCallArgs {
                    index: 0,
                    delta: "{}".into(),
                },
            ]
        );
        let second = parse_chunk(
            r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"call_b","function":{"name":"list_pages","arguments":"{}"}}]},"finish_reason":null}]}"#,
            &mut state,
        )
        .unwrap();
        assert_eq!(
            second,
            vec![
                StreamDelta::ToolCallStart {
                    index: 1,
                    id: "call_b".into(),
                    name: "list_pages".into(),
                },
                StreamDelta::ToolCallArgs {
                    index: 1,
                    delta: "{}".into(),
                },
            ]
        );
    }

    #[test]
    fn request_body_maps_assistant_tool_calls_and_tool_results() {
        let assistant = ChatMessage::assistant(
            "",
            vec![ToolCall {
                id: "call_1".into(),
                name: "search_pages".into(),
                arguments: "{\"query\":\"rust\"}".into(),
            }],
        );
        let tool = ChatMessage::tool_result("call_1", "{\"ok\":true}");
        let tools = vec![ToolSpec {
            name: "search_pages".into(),
            description: "search".into(),
            parameters: json!({"type": "object"}),
        }];
        let body = build_request_body(&req_with(
            vec![ChatMessage::user("q"), assistant, tool],
            tools,
        ));
        let a = &body["messages"][1];
        assert_eq!(a["role"], "assistant");
        assert!(a["content"].is_null());
        assert_eq!(a["tool_calls"][0]["id"], "call_1");
        assert_eq!(a["tool_calls"][0]["type"], "function");
        assert_eq!(a["tool_calls"][0]["function"]["name"], "search_pages");
        assert_eq!(
            a["tool_calls"][0]["function"]["arguments"],
            "{\"query\":\"rust\"}"
        );
        let t = &body["messages"][2];
        assert_eq!(t["role"], "tool");
        assert_eq!(t["tool_call_id"], "call_1");
        assert_eq!(t["content"], "{\"ok\":true}");
        assert_eq!(body["tools"][0]["type"], "function");
        assert_eq!(body["tools"][0]["function"]["name"], "search_pages");
        assert_eq!(body["tools"][0]["function"]["parameters"]["type"], "object");
        assert_eq!(body["tool_choice"], "auto");
    }

    #[test]
    fn assistant_with_text_and_tools_keeps_content() {
        let assistant = ChatMessage::assistant(
            "thinking...",
            vec![ToolCall {
                id: "c".into(),
                name: "n".into(),
                arguments: "{}".into(),
            }],
        );
        let body = build_request_body(&req_with(vec![assistant], vec![]));
        assert_eq!(body["messages"][0]["content"], "thinking...");
        assert!(body["messages"][0]["tool_calls"].is_array());
    }

    #[test]
    fn openai_compat_frame_sequence_replays_in_order() {
        let frames = [
            ": keep-alive",
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"\"},\"finish_reason\":null}]}",
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"reasoning_content\":\"The\"},\"finish_reason\":null}]}",
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_7780\",\"type\":\"function\",\"function\":{\"name\":\"search_pages\",\"arguments\":\"\"}}]},\"finish_reason\":null}]}",
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"{\\\"query\\\":\\\"\"}}]},\"finish_reason\":null}]}",
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"rust\\\"}\"}}]},\"finish_reason\":null}]}",
            "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"tool_calls\"}],\"usage\":{\"prompt_tokens\":169,\"completion_tokens\":45}}",
            "data: [DONE]",
        ];
        let mut parser = SseParser::new();
        let mut seen = OpenAiStreamState::new();
        let mut deltas = Vec::new();
        let mut raw = String::new();
        for line in frames {
            raw.push_str(line);
            raw.push_str("\n\n");
        }
        for ev in parser.push(raw.as_bytes()) {
            deltas.extend(parse_chunk(&ev.data, &mut seen).unwrap());
        }
        assert_eq!(
            deltas,
            vec![
                StreamDelta::Reasoning("The".into()),
                StreamDelta::ToolCallStart {
                    index: 0,
                    id: "call_7780".into(),
                    name: "search_pages".into(),
                },
                StreamDelta::ToolCallArgs {
                    index: 0,
                    delta: "{\"query\":\"".into(),
                },
                StreamDelta::ToolCallArgs {
                    index: 0,
                    delta: "rust\"}".into(),
                },
                StreamDelta::Finish {
                    reason: "tool_calls".into(),
                },
                StreamDelta::Usage {
                    prompt_tokens: 169,
                    completion_tokens: 45,
                },
            ]
        );
    }

    #[test]
    fn start_and_args_in_same_frame_emit_start_first() {
        let mut seen = OpenAiStreamState::new();
        let data = r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":1,"id":"call_a","function":{"name":"read_page","arguments":"{\"page_id\":"}}]},"finish_reason":null}]}"#;
        let out = parse_chunk(data, &mut seen).unwrap();
        assert_eq!(
            out,
            vec![
                StreamDelta::ToolCallStart {
                    index: 1,
                    id: "call_a".into(),
                    name: "read_page".into(),
                },
                StreamDelta::ToolCallArgs {
                    index: 1,
                    delta: "{\"page_id\":".into(),
                },
            ]
        );
        // 同一 index 后续帧不再重复 Start
        let next = r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":1,"id":"call_a","function":{"name":"read_page","arguments":"\"x\"}"}}]},"finish_reason":null}]}"#;
        let out2 = parse_chunk(next, &mut seen).unwrap();
        assert_eq!(
            out2,
            vec![StreamDelta::ToolCallArgs {
                index: 1,
                delta: "\"x\"}".into(),
            }]
        );
    }

    #[test]
    fn text_and_reasoning_content_variants() {
        let mut seen = OpenAiStreamState::new();
        let data = r#"{"choices":[{"index":0,"delta":{"content":"hi","reasoning":"step"},"finish_reason":"stop"}]}"#;
        let out = parse_chunk(data, &mut seen).unwrap();
        assert_eq!(
            out,
            vec![
                StreamDelta::Text("hi".into()),
                StreamDelta::Reasoning("step".into()),
                StreamDelta::Finish {
                    reason: "stop".into()
                },
            ]
        );
    }

    #[test]
    fn done_marker_returns_empty() {
        let mut seen = OpenAiStreamState::new();
        assert!(parse_chunk("[DONE]", &mut seen).unwrap().is_empty());
        assert!(parse_chunk("  [DONE]  ", &mut seen).unwrap().is_empty());
    }

    #[test]
    fn error_object_becomes_protocol_error() {
        let mut seen = OpenAiStreamState::new();
        let err = parse_chunk(
            r#"{"error":{"message":"model overloaded","type":"server_error"}}"#,
            &mut seen,
        )
        .unwrap_err();
        assert!(matches!(err, AgentError::Protocol(m) if m.contains("model overloaded")));
    }

    #[test]
    fn invalid_json_becomes_protocol_error() {
        let mut seen = OpenAiStreamState::new();
        let err = parse_chunk("{not json", &mut seen).unwrap_err();
        assert!(matches!(err, AgentError::Protocol(_)));
    }

    #[test]
    #[ignore = "requires a live local OpenAI-compatible endpoint"]
    fn live_local_stream() {
        let route = ModelRoute::from_env().unwrap_or_default();
        let client = OpenAiClient::new(route.clone());
        let req = ChatRequest {
            model: route.model,
            messages: vec![ChatMessage::user("用一句话介绍 Rust")],
            tools: Vec::new(),
            max_tokens: 128,
            temperature: 0.2,
            reasoning_effort: None,
        };
        let cancel = CancelToken::new();
        let mut deltas = Vec::new();
        client
            .stream_chat(&req, &cancel, &mut |d| deltas.push(d))
            .unwrap();
        assert!(deltas.iter().any(|d| matches!(d, StreamDelta::Text(_))));
        assert!(
            deltas
                .iter()
                .any(|d| matches!(d, StreamDelta::Finish { .. }))
        );
    }
}
