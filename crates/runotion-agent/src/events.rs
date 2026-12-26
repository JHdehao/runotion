//! AG-UI 标准事件构造器 + Runotion 自定义事件名（UI 侧按 `CUSTOM_*` 常量分派）。

use ag_ui_core::JsonValue;
use ag_ui_core::event::{
    BaseEvent, CustomEvent, Event, RunErrorEvent, RunFinishedEvent, RunStartedEvent,
    StepFinishedEvent, StepStartedEvent, TextMessageContentEvent, TextMessageEndEvent,
    TextMessageStartEvent, ThinkingTextMessageContentEvent, ThinkingTextMessageEndEvent,
    ThinkingTextMessageStartEvent, ToolCallArgsEvent, ToolCallEndEvent, ToolCallResultEvent,
    ToolCallStartEvent,
};
use ag_ui_core::types::ids::{MessageId, RunId, ThreadId, ToolCallId};
use ag_ui_core::types::message::Role;

pub type AgUiEvent = Event<JsonValue>;
/// 供 UI 侧 `match` 变体使用（避免下游直接依赖 ag-ui-core）
pub use ag_ui_core::event::Event as AgUiEventKind;

/// 检索溯源卡片：`value = { "items": [Citation...] }`
pub const CUSTOM_CITATIONS: &str = "runotion.citations";
/// AI 变更已原子落库并可一键回滚：`value = ChangesetNotice`
pub const CUSTOM_CHANGESET: &str = "runotion.changeset";

fn base() -> BaseEvent {
    BaseEvent {
        timestamp: Some(runotion_core::now_ms() as f64),
        raw_event: None,
    }
}

/// 上游模型给出的工具调用 ID 原样透传为 AG-UI `ToolCallId`
pub fn tool_call_id(raw: &str) -> ToolCallId {
    serde_json::from_value(JsonValue::String(raw.to_string()))
        .unwrap_or_else(|_| ToolCallId::random())
}

/// 将 `runotion_core::Id`（UUIDv7 字符串）映射为 AG-UI `ThreadId`
pub fn thread_id_from(id: &runotion_core::Id) -> ThreadId {
    uuid::Uuid::parse_str(id.as_str())
        .map(ThreadId::from)
        .unwrap_or_else(|_| ThreadId::random())
}

pub fn run_started(thread_id: &ThreadId, run_id: &RunId) -> AgUiEvent {
    Event::RunStarted(RunStartedEvent {
        base: base(),
        thread_id: thread_id.clone(),
        run_id: run_id.clone(),
    })
}

pub fn run_finished(thread_id: &ThreadId, run_id: &RunId, result: Option<JsonValue>) -> AgUiEvent {
    Event::RunFinished(RunFinishedEvent {
        base: base(),
        thread_id: thread_id.clone(),
        run_id: run_id.clone(),
        result,
    })
}

pub fn run_error(message: impl Into<String>, code: &str) -> AgUiEvent {
    Event::RunError(RunErrorEvent {
        base: base(),
        message: message.into(),
        code: Some(code.to_string()),
    })
}

pub fn step_started(name: impl Into<String>) -> AgUiEvent {
    Event::StepStarted(StepStartedEvent {
        base: base(),
        step_name: name.into(),
    })
}

pub fn step_finished(name: impl Into<String>) -> AgUiEvent {
    Event::StepFinished(StepFinishedEvent {
        base: base(),
        step_name: name.into(),
    })
}

pub fn text_start(message_id: &MessageId) -> AgUiEvent {
    Event::TextMessageStart(TextMessageStartEvent {
        base: base(),
        message_id: message_id.clone(),
        role: Role::Assistant,
    })
}

pub fn text_content(message_id: &MessageId, delta: impl Into<String>) -> AgUiEvent {
    Event::TextMessageContent(TextMessageContentEvent {
        base: base(),
        message_id: message_id.clone(),
        delta: delta.into(),
    })
}

pub fn text_end(message_id: &MessageId) -> AgUiEvent {
    Event::TextMessageEnd(TextMessageEndEvent {
        base: base(),
        message_id: message_id.clone(),
    })
}

pub fn thinking_start() -> AgUiEvent {
    Event::ThinkingTextMessageStart(ThinkingTextMessageStartEvent { base: base() })
}

pub fn thinking_content(delta: impl Into<String>) -> AgUiEvent {
    Event::ThinkingTextMessageContent(ThinkingTextMessageContentEvent {
        base: base(),
        delta: delta.into(),
    })
}

pub fn thinking_end() -> AgUiEvent {
    Event::ThinkingTextMessageEnd(ThinkingTextMessageEndEvent { base: base() })
}

pub fn tool_start(id: &str, name: &str, parent: Option<&MessageId>) -> AgUiEvent {
    Event::ToolCallStart(ToolCallStartEvent {
        base: base(),
        tool_call_id: tool_call_id(id),
        tool_call_name: name.to_string(),
        parent_message_id: parent.cloned(),
    })
}

pub fn tool_args(id: &str, delta: impl Into<String>) -> AgUiEvent {
    Event::ToolCallArgs(ToolCallArgsEvent {
        base: base(),
        tool_call_id: tool_call_id(id),
        delta: delta.into(),
    })
}

pub fn tool_end(id: &str) -> AgUiEvent {
    Event::ToolCallEnd(ToolCallEndEvent {
        base: base(),
        tool_call_id: tool_call_id(id),
    })
}

pub fn tool_result(id: &str, content: impl Into<String>) -> AgUiEvent {
    Event::ToolCallResult(ToolCallResultEvent {
        base: base(),
        message_id: MessageId::random(),
        tool_call_id: tool_call_id(id),
        content: content.into(),
        role: Role::Tool,
    })
}

pub fn custom(name: &str, value: JsonValue) -> AgUiEvent {
    Event::Custom(CustomEvent {
        base: base(),
        name: name.to_string(),
        value,
    })
}
