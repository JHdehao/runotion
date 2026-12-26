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
        }
    }
    pub fn tool_result(tool_call_id: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::Tool,
            content: content.into(),
            tool_calls: Vec::new(),
            tool_call_id: Some(tool_call_id.into()),
        }
    }
    fn plain(role: ChatRole, text: impl Into<String>) -> Self {
        Self {
            role,
            content: text.into(),
            tool_calls: Vec::new(),
            tool_call_id: None,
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
