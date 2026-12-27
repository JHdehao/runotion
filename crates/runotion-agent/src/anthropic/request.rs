//! Anthropic `/messages` 请求体构造。

use crate::llm::{ChatRequest, ChatRole, ThinkingBlock};
use serde_json::{Value, json};

/// Anthropic 要求 `budget_tokens >= 1024` 且严格小于 `max_tokens`
const ANTHROPIC_MIN_THINKING_BUDGET: u32 = 1024;

/// 本次请求实际生效的 thinking budget（按 route.max_tokens 上限钳制）。
///
/// 若历史中含 `tool_use` 的助手消息缺少可回放的思考块（如切换路由后的旧历史），
/// 开启 thinking 会触发 400，此时返回 `None`（关闭 thinking）。
fn effective_thinking_budget(req: &ChatRequest) -> Option<u32> {
    let budget = req.reasoning_effort?.anthropic_budget()?;
    if req.messages.iter().any(|m| {
        m.role == ChatRole::Assistant && !m.tool_calls.is_empty() && m.thinking_blocks.is_empty()
    }) {
        return None;
    }
    // Anthropic 将 thinking tokens 计入 max_tokens；为正文/工具调用预留一半空间，
    // 避免思考耗尽预算后立刻触发 stop_reason = max_tokens 而没有任何可见输出。
    let budget = budget.min(req.max_tokens / 2);
    (budget >= ANTHROPIC_MIN_THINKING_BUDGET).then_some(budget)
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

    let thinking_budget = effective_thinking_budget(req);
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
                // 开启 thinking 时，带签名的思考块必须原样放在 assistant content 最前
                if thinking_budget.is_some() {
                    blocks.extend(msg.thinking_blocks.iter().map(ThinkingBlock::to_wire));
                }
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
                if blocks.is_empty() {
                    // Anthropic Messages API 要求 assistant content 非空；
                    // 空内容且无工具调用的占位消息必须整条跳过。
                    i += 1;
                    continue;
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
    if let Some(budget) = thinking_budget
        && let Some(obj) = body.as_object_mut()
    {
        obj.insert(
            "thinking".into(),
            json!({"type": "enabled", "budget_tokens": budget}),
        );
        // 开启 thinking 时 temperature 只能为 1（或省略）
        obj.remove("temperature");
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
