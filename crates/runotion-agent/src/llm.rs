//! 与供应商无关的 LLM 流式契约：Agent 引擎只依赖本文件的类型与 `LlmClient` Trait。

use crate::config::ReasoningEffort;
use crate::error::AgentResult;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// 跨线程取消令牌（UI 线程点「停止生成」→ 流式读循环下一帧立即退出）
#[derive(Clone, Debug, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatRole {
    System,
    User,
    Assistant,
    Tool,
}

/// Anthropic 完整思考块（`thinking` / `redacted_thinking`，含签名）。
///
/// 开启 extended thinking 后，工具调用续轮必须把上一轮助手消息里的思考块
/// **原样**回传（含 `signature`），否则 Messages API 返回 HTTP 400。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThinkingBlock {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub thinking: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub signature: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub data: String,
}

impl ThinkingBlock {
    pub fn thinking(text: impl Into<String>, signature: impl Into<String>) -> Self {
        Self {
            kind: "thinking".into(),
            thinking: text.into(),
            signature: signature.into(),
            data: String::new(),
        }
    }

    pub fn redacted(data: impl Into<String>) -> Self {
        Self {
            kind: "redacted_thinking".into(),
            thinking: String::new(),
            signature: String::new(),
            data: data.into(),
        }
    }

    /// 还原为 Anthropic Messages 线格式块
    pub fn to_wire(&self) -> Value {
        if self.kind == "redacted_thinking" {
            serde_json::json!({"type": "redacted_thinking", "data": self.data})
        } else {
            serde_json::json!({
                "type": "thinking",
                "thinking": self.thinking,
                "signature": self.signature,
            })
        }
    }
}

/// 助手消息中的一次完整工具调用
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// 原始 JSON 参数字符串（由流式增量拼接而成）
    pub arguments: String,
}

/// 统一对话消息（客户端各自转成 OpenAI / Anthropic 线格式）
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: ChatRole,
    pub content: String,
    /// 仅 `Assistant`：本轮发起的工具调用
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    /// 仅 `Tool`：对应的工具调用 ID
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    /// 仅 `Assistant`：Anthropic 思考块（含签名），工具续轮时需原样回放
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub thinking_blocks: Vec<ThinkingBlock>,
}

impl ChatMessage {
    pub fn system(text: impl Into<String>) -> Self {
        Self::plain(ChatRole::System, text)
    }
    pub fn user(text: impl Into<String>) -> Self {
        Self::plain(ChatRole::User, text)
    }
    pub fn assistant(text: impl Into<String>, tool_calls: Vec<ToolCall>) -> Self {
        Self {
            role: ChatRole::Assistant,
            content: text.into(),
            tool_calls,
            tool_call_id: None,
            thinking_blocks: Vec::new(),
        }
    }
    pub fn tool_result(tool_call_id: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::Tool,
            content: content.into(),
            tool_calls: Vec::new(),
            tool_call_id: Some(tool_call_id.into()),
            thinking_blocks: Vec::new(),
        }
    }
    /// 追加 Anthropic 思考块（链式构造，兼容既有 `assistant()` 调用方）
    pub fn with_thinking_blocks(mut self, blocks: Vec<ThinkingBlock>) -> Self {
        self.thinking_blocks = blocks;
        self
    }
    fn plain(role: ChatRole, text: impl Into<String>) -> Self {
        Self {
            role,
            content: text.into(),
            tool_calls: Vec::new(),
            tool_call_id: None,
            thinking_blocks: Vec::new(),
        }
    }
}

/// 暴露给模型的工具声明（JSON Schema 参数）
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

/// 一次流式对话请求
#[derive(Clone, Debug, PartialEq)]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<ChatMessage>,
    pub tools: Vec<ToolSpec>,
    pub max_tokens: u32,
    pub temperature: f32,
    pub reasoning_effort: Option<ReasoningEffort>,
}

/// 流式增量（供应商无关）。`index` 为同一轮内并行工具调用的序号。
#[derive(Clone, Debug, PartialEq)]
pub enum StreamDelta {
    /// 正文增量
    Text(String),
    /// 推理/思考增量（OpenAI 兼容 `reasoning_content` / Anthropic `thinking_delta`）
    Reasoning(String),
    /// Anthropic 完整思考块（含签名/redacted 数据），续轮时须原样回放
    ThinkingBlock(ThinkingBlock),
    /// 新工具调用开始（id 与 name 首帧即给出）
    ToolCallStart {
        index: usize,
        id: String,
        name: String,
    },
    /// 工具调用参数 JSON 片段
    ToolCallArgs { index: usize, delta: String },
    /// 本轮结束：`stop` / `tool_calls` / `length` / Anthropic `end_turn`/`tool_use` 等原样透传
    Finish { reason: String },
    /// Token 用量（可选）
    Usage {
        prompt_tokens: u64,
        completion_tokens: u64,
    },
}

/// 流式 LLM 客户端：阻塞式读取（在 `rune::task::spawn` 后台线程运行），
/// 每解析出一个增量就回调 `on_delta`；每帧之间必须检查 `cancel`，取消时返回 `AgentError::Cancelled`。
pub trait LlmClient: Send + Sync {
    fn stream_chat(
        &self,
        req: &ChatRequest,
        cancel: &CancelToken,
        on_delta: &mut dyn FnMut(StreamDelta),
    ) -> AgentResult<()>;
}

/// 测试替身：按轮次回放预置增量脚本（每次 `stream_chat` 消费一轮），并记录收到的请求。
#[derive(Debug, Default)]
pub struct ScriptedLlm {
    rounds: std::sync::Mutex<std::collections::VecDeque<Vec<StreamDelta>>>,
    requests: std::sync::Mutex<Vec<ChatRequest>>,
}

impl ScriptedLlm {
    pub fn new(rounds: Vec<Vec<StreamDelta>>) -> Self {
        Self {
            rounds: std::sync::Mutex::new(rounds.into()),
            requests: std::sync::Mutex::new(Vec::new()),
        }
    }

    pub fn requests(&self) -> Vec<ChatRequest> {
        self.requests.lock().map(|r| r.clone()).unwrap_or_default()
    }
}

impl LlmClient for ScriptedLlm {
    fn stream_chat(
        &self,
        req: &ChatRequest,
        cancel: &CancelToken,
        on_delta: &mut dyn FnMut(StreamDelta),
    ) -> AgentResult<()> {
        if let Ok(mut r) = self.requests.lock() {
            r.push(req.clone());
        }
        let round = self
            .rounds
            .lock()
            .ok()
            .and_then(|mut q| q.pop_front())
            .ok_or_else(|| crate::AgentError::Protocol("scripted llm exhausted".into()))?;
        for d in round {
            if cancel.is_cancelled() {
                return Err(crate::AgentError::Cancelled);
            }
            on_delta(d);
        }
        Ok(())
    }
}
