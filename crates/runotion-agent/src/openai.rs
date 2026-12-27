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
/// 常规端点使用 `{"model","messages","stream":true,"stream_options":{"include_usage":true},"max_tokens","temperature"}`；
/// 远程推理模型（o1/o3/o4/gpt-5）改用 `max_completion_tokens` 并省略 `temperature`；
/// 有工具时加 `"tools":[{"type":"function","function":{name,description,parameters}}]` 与 `"tool_choice":"auto"`。
/// 消息映射：Assistant 带 tool_calls 时输出 `tool_calls:[{id,type:"function",function:{name,arguments}}]`
/// （content 为空串时输出 `null`）；Tool 消息输出 `{"role":"tool","tool_call_id","content"}`。
pub fn build_request_body(req: &ChatRequest) -> Value {
    let reasoning = model_looks_like_reasoning(&req.model);
    build_request_body_with_options(req, false, reasoning, reasoning)
}

/// 按路由构造请求体：仅对本机/局域网/私有网（Ollama / vLLM / llama.cpp 等）发送
/// provider 扩展字段（`chat_template_kwargs` 与 `reasoning_effort`），远程标准端点
/// 只对已知推理模型发送 `reasoning_effort`，避免 gpt-4o 等严格服务端返回 400。
pub fn build_request_body_for_route(req: &ChatRequest, route: &ModelRoute) -> Value {
    let local = is_local_endpoint(&route.base_url);
    let model_reasoning =
        model_looks_like_reasoning(&route.model) || model_looks_like_reasoning(&req.model);
    let reasoning = local || model_reasoning;
    // 远程推理模型受官方 Chat Completions 参数约束；本机兼容端点仍接受常规字段。
    let remote_reasoning = !local && model_reasoning;
    build_request_body_with_options(req, local, reasoning, remote_reasoning)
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
    remote_reasoning: bool,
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
    });
    if let Some(obj) = body.as_object_mut() {
        if remote_reasoning {
            // 官方 o1/o3/o4/gpt-5 拒绝 max_tokens 与非默认 temperature
            obj.insert("max_completion_tokens".into(), json!(req.max_tokens));
        } else {
            obj.insert("max_tokens".into(), json!(req.max_tokens));
            obj.insert("temperature".into(), json!(req.temperature));
        }
    }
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
    /// 是否已发射 ToolCallStart（必须等 name 非空后才会启动）
    started: bool,
    /// name 到达前缓存的参数片段，启动时紧随 ToolCallStart 之后补发
    pending_args: String,
}

/// `resolve` 的结果：携带是否需要发射 Start、补发的历史参数以及是否可直接发射 Args。
#[derive(Debug)]
struct ResolvedCall {
    index: usize,
    start: Option<(String, String)>,
    pending_args: Option<String>,
    ready: bool,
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

    fn push_slot(&mut self, index: usize, id: &str, name: &str) -> ResolvedCall {
        let started = !name.is_empty();
        let start = started.then(|| (id.to_string(), name.to_string()));
        self.slots.push(ToolCallSlot {
            index,
            id: id.to_string(),
            name: name.to_string(),
            started,
            pending_args: String::new(),
        });
        ResolvedCall {
            index,
            start,
            pending_args: None,
            ready: started,
        }
    }

    fn activate_slot(slot: &mut ToolCallSlot) -> ResolvedCall {
        let start = if !slot.started && !slot.name.is_empty() {
            slot.started = true;
            Some((slot.id.clone(), slot.name.clone()))
        } else {
            None
        };
        let pending_args = if start.is_some() && !slot.pending_args.is_empty() {
            Some(std::mem::take(&mut slot.pending_args))
        } else {
            None
        };
        ResolvedCall {
            index: slot.index,
            start,
            pending_args,
            ready: slot.started,
        }
    }

    /// 解析并登记工具调用槽位。仅当 name 非空时才返回 `start`，
    /// 未启动槽位的参数通过 `buffer_args` 暂存。
    fn resolve(&mut self, raw_index: Option<usize>, id: &str, name: &str) -> ResolvedCall {
        if let Some(index) = raw_index {
            if let Some(pos) = self.slots.iter().position(|s| s.index == index) {
                let new_call = {
                    let slot = &self.slots[pos];
                    (!id.is_empty() && !slot.id.is_empty() && slot.id != id)
                        || (slot.id.is_empty()
                            && id.is_empty()
                            && !name.is_empty()
                            && !slot.name.is_empty()
                            && slot.name != name)
                };
                if new_call {
                    let fresh = self.next_free_index();
                    return self.push_slot(fresh, id, name);
                }
                let slot = &mut self.slots[pos];
                if slot.id.is_empty() && !id.is_empty() {
                    slot.id = id.to_string();
                }
                if slot.name.is_empty() && !name.is_empty() {
                    slot.name = name.to_string();
                }
                return Self::activate_slot(slot);
            }
            self.next_index = self.next_index.max(index.saturating_add(1));
            if id.is_empty() && name.is_empty() {
                // 仅参数片段且无已登记调用：先建未启动占位并缓存参数，
                // 等真实 id/name 到达后再升级启动，避免产生匿名空名调用。
                self.slots.push(ToolCallSlot {
                    index,
                    id: String::new(),
                    name: String::new(),
                    started: false,
                    pending_args: String::new(),
                });
                return ResolvedCall {
                    index,
                    start: None,
                    pending_args: None,
                    ready: false,
                };
            }
            return self.push_slot(index, id, name);
        }

        if !id.is_empty()
            && let Some(pos) = self
                .slots
                .iter()
                .position(|s| !s.id.is_empty() && s.id == id)
        {
            let slot = &mut self.slots[pos];
            if slot.name.is_empty() && !name.is_empty() {
                slot.name = name.to_string();
            }
            return Self::activate_slot(slot);
        }
        if !id.is_empty() || !name.is_empty() {
            let fresh = self.next_free_index();
            return self.push_slot(fresh, id, name);
        }
        if let Some(slot) = self.slots.last() {
            return ResolvedCall {
                index: slot.index,
                start: None,
                pending_args: None,
                ready: slot.started,
            };
        }
        ResolvedCall {
            index: 0,
            start: None,
            pending_args: None,
            ready: true,
        }
    }

    fn buffer_args(&mut self, index: usize, args: &str) {
        if let Some(slot) = self.slots.iter_mut().find(|s| s.index == index) {
            slot.pending_args.push_str(args);
        }
    }
}

/// 解析单个 `data:` 负载为增量序列。
/// - `[DONE]` → 空 Vec；
/// - `delta.content` 非空 → Text；`delta.reasoning_content`（或 `reasoning`）非空 → Reasoning；
/// - `delta.tool_calls[i]`：按 `state` 分配/复用工具 index；仅当 `function.name` 非空且为新调用 → ToolCallStart；
///   `function.arguments` 非空 → ToolCallArgs（name 未到达前缓存，随 Start 之后补发）；同一帧既开始又带参数时先 Start 后 Args；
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
                    let resolved = state.resolve(raw_index, id, name);
                    if let Some((start_id, start_name)) = resolved.start {
                        out.push(StreamDelta::ToolCallStart {
                            index: resolved.index,
                            id: start_id,
                            name: start_name,
                        });
                    }
                    if let Some(pending) = resolved.pending_args {
                        out.push(StreamDelta::ToolCallArgs {
                            index: resolved.index,
                            delta: pending,
                        });
                    }
                    if let Some(args) = tc
                        .get("function")
                        .and_then(|f| f.get("arguments"))
                        .and_then(|v| v.as_str())
                        && !args.is_empty()
                    {
                        if resolved.ready {
                            out.push(StreamDelta::ToolCallArgs {
                                index: resolved.index,
                                delta: args.to_string(),
                            });
                        } else {
                            state.buffer_args(resolved.index, args);
                        }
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
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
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
    fn remote_reasoning_route_uses_max_completion_tokens_without_temperature() {
        let mut req = req_with(vec![ChatMessage::user("hi")], vec![]);
        req.model = "o3-mini".into();
        let remote_reasoning = ModelRoute {
            base_url: "https://api.openai.com/v1".into(),
            model: "o3-mini".into(),
            ..ModelRoute::default()
        };
        let body = build_request_body_for_route(&req, &remote_reasoning);
        assert_eq!(body["max_completion_tokens"], 256);
        assert!(body.get("max_tokens").is_none());
        assert!(body.get("temperature").is_none());
        // build_request_body 同样按模型名识别远程推理模型
        let direct = build_request_body(&req);
        assert_eq!(direct["max_completion_tokens"], 256);
        assert!(direct.get("max_tokens").is_none());
        assert!(direct.get("temperature").is_none());

        // 本机兼容端点即使模型名形似推理模型也保留常规字段
        let local_route = ModelRoute {
            base_url: "http://127.0.0.1:11434/v1".into(),
            model: "o3-mini".into(),
            ..ModelRoute::default()
        };
        let local_body = build_request_body_for_route(&req, &local_route);
        assert_eq!(local_body["max_tokens"], 256);
        assert!(local_body.get("max_completion_tokens").is_none());
        assert!(local_body.get("temperature").is_some());

        // 远程非推理模型保持原字段
        let remote_regular = ModelRoute {
            base_url: "https://api.openai.com/v1".into(),
            model: "gpt-4o".into(),
            ..ModelRoute::default()
        };
        let regular_req = req_with(vec![ChatMessage::user("hi")], vec![]);
        let regular_body = build_request_body_for_route(&regular_req, &remote_regular);
        assert_eq!(regular_body["max_tokens"], 256);
        assert!(regular_body.get("max_completion_tokens").is_none());
        assert!(regular_body.get("temperature").is_some());
    }

    #[test]
    fn tool_call_start_waits_for_name_and_flushes_buffered_args() {
        let mut state = OpenAiStreamState::new();
        // 先到 id 与参数片段、缺 name：不得发射空 name 的 Start，参数先缓冲
        let first = parse_chunk(
            r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"call_a","function":{"arguments":"{\"page_id\":"}}]},"finish_reason":null}]}"#,
            &mut state,
        )
        .unwrap();
        assert!(first.is_empty());
        // name 到达后先发 Start，再按顺序补发缓存参数与本帧参数
        let second = parse_chunk(
            r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"name":"read_page","arguments":"\"p1\"}"}}]},"finish_reason":null}]}"#,
            &mut state,
        )
        .unwrap();
        assert_eq!(
            second,
            vec![
                StreamDelta::ToolCallStart {
                    index: 0,
                    id: "call_a".into(),
                    name: "read_page".into(),
                },
                StreamDelta::ToolCallArgs {
                    index: 0,
                    delta: "{\"page_id\":".into(),
                },
                StreamDelta::ToolCallArgs {
                    index: 0,
                    delta: "\"p1\"}".into(),
                },
            ]
        );
    }

    #[test]
    fn args_only_fragment_before_identity_buffers_until_real_start() {
        let mut state = OpenAiStreamState::new();
        // 无 id/name 的纯参数片段：不登记空名调用也不直接输出
        let first = parse_chunk(
            r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{}"}}]},"finish_reason":null}]}"#,
            &mut state,
        )
        .unwrap();
        assert!(first.is_empty());
        // 真实身份到达时携带完整 id/name 启动并补发缓存参数
        let second = parse_chunk(
            r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"call_real","function":{"name":"list_pages"}}]},"finish_reason":null}]}"#,
            &mut state,
        )
        .unwrap();
        assert_eq!(
            second,
            vec![
                StreamDelta::ToolCallStart {
                    index: 0,
                    id: "call_real".into(),
                    name: "list_pages".into(),
                },
                StreamDelta::ToolCallArgs {
                    index: 0,
                    delta: "{}".into(),
                },
            ]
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
