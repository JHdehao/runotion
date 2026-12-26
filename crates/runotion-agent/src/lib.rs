//! Runotion 进程内 AG-UI 原生 Agent 引擎（Phase 2）
//!
//! - `config`：多模型路由（本地 OpenAI 兼容 / OpenAI / Anthropic）
//! - `llm`：供应商无关流式契约 `LlmClient` + `StreamDelta`
//! - `sse` / `openai` / `anthropic`：纯 Rust（ureq + rustls/ring）阻塞式 SSE 客户端，可交叉编译 iOS
//! - `retrieval`：FTS5 + 向量 RRF 混合检索 Citations
//! - `tools`：Agentic 工具白名单与执行器
//! - `undo`：AI 变更多页原子 Undo 桥接
//! - `agent`：主循环，发射 `ag_ui_core::event::Event`

pub mod agent;
pub mod anthropic;
pub mod config;
pub mod error;
pub mod events;
pub mod llm;
pub mod openai;
pub mod retrieval;
pub mod sse;
pub mod tools;
pub mod undo;

pub use agent::{AgentEngine, RunInput, RunMode, RunOutcome, RunScope, client_for};
pub use config::{ModelRoute, ProviderKind, ReasoningEffort};
pub use error::{AgentError, AgentResult};
pub use events::{AgUiEvent, CUSTOM_CHANGESET, CUSTOM_CITATIONS};
pub use llm::{CancelToken, ChatMessage, ChatRole, LlmClient, StreamDelta, ToolCall};
pub use retrieval::{Citation, HybridRetriever, Retriever};
pub use runotion_core::Id;
pub use undo::{ChangesetNotice, apply_tx_payload};
