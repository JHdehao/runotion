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

/// 将 `runotion_core::Id`（UUIDv7 字符串）映射为 AG-UI `ThreadId`；非法 ID 返回 `None`。
pub fn try_thread_id_from(id: &runotion_core::Id) -> Option<ThreadId> {
    uuid::Uuid::parse_str(id.as_str())
        .ok()
        .map(ThreadId::from)
}

fn fnv1a64(bytes: &[u8], seed: u64) -> u64 {
    let mut hash = seed;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// 非法 ID 的确定性兜底映射：同一原始字符串始终映射到同一 `ThreadId`，
/// 避免随机 ID 导致同一运行的事件散落到 UI 未打开的线程。
fn deterministic_thread_id(raw: &str) -> ThreadId {
    let hi = fnv1a64(raw.as_bytes(), 0xcbf2_9ce4_8422_2325);
    let lo = fnv1a64(raw.as_bytes(), 0x8422_2325_cbf2_9ce4);
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&hi.to_be_bytes());
    bytes[8..].copy_from_slice(&lo.to_be_bytes());
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    ThreadId::from(uuid::Uuid::from_bytes(bytes))
}

/// 将 `runotion_core::Id`（UUIDv7 字符串）映射为 AG-UI `ThreadId`。
pub fn thread_id_from(id: &runotion_core::Id) -> ThreadId {
    try_thread_id_from(id).unwrap_or_else(|| deterministic_thread_id(id.as_str()))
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
    let tool_call_id = tool_call_id(id);
    tool_start_id(&tool_call_id, name, parent)
}

/// 已持有 `ToolCallId` 时直接构造开始事件（避免重复解析 provider ID）。
pub fn tool_start_id(
    tool_call_id: &ToolCallId,
    name: &str,
    parent: Option<&MessageId>,
) -> AgUiEvent {
    Event::ToolCallStart(ToolCallStartEvent {
        base: base(),
        tool_call_id: tool_call_id.clone(),
        tool_call_name: name.to_string(),
        parent_message_id: parent.cloned(),
    })
}

pub fn tool_args(id: &str, delta: impl Into<String>) -> AgUiEvent {
    let tool_call_id = tool_call_id(id);
    tool_args_id(&tool_call_id, delta)
}

/// 已持有 `ToolCallId` 时直接构造参数增量事件（流式热路径，避免重复解析与临时 JSON 分配）。
pub fn tool_args_id(tool_call_id: &ToolCallId, delta: impl Into<String>) -> AgUiEvent {
    Event::ToolCallArgs(ToolCallArgsEvent {
        base: base(),
        tool_call_id: tool_call_id.clone(),
        delta: delta.into(),
    })
}

pub fn tool_end(id: &str) -> AgUiEvent {
    let tool_call_id = tool_call_id(id);
    tool_end_id(&tool_call_id)
}

/// 已持有 `ToolCallId` 时直接构造结束事件。
pub fn tool_end_id(tool_call_id: &ToolCallId) -> AgUiEvent {
    Event::ToolCallEnd(ToolCallEndEvent {
        base: base(),
        tool_call_id: tool_call_id.clone(),
    })
}

pub fn tool_result(id: &str, content: impl Into<String>) -> AgUiEvent {
    let tool_call_id = tool_call_id(id);
    tool_result_id(&tool_call_id, content)
}

/// 已持有 `ToolCallId` 时直接构造工具结果事件。
pub fn tool_result_id(tool_call_id: &ToolCallId, content: impl Into<String>) -> AgUiEvent {
    Event::ToolCallResult(ToolCallResultEvent {
        base: base(),
        message_id: MessageId::random(),
        tool_call_id: tool_call_id.clone(),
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    /// `ToolCallId` 反序列化接受任意 JSON 字符串；同一上游 ID 在
    /// start/args/end/result 四个事件里必须得到同一个 ToolCallId。
    #[test]
    fn tool_call_id_is_stable_across_events_for_arbitrary_provider_ids() {
        for raw in [
            "toolu_01ABCdef",
            "call_abc-123",
            "call_550e8400",
            "",
            "任意-id",
        ] {
            let id = tool_call_id(raw);
            assert_eq!(id, tool_call_id(raw));
            let parent = MessageId::random();
            match tool_start(raw, "read_page", Some(&parent)) {
                Event::ToolCallStart(e) => assert_eq!(e.tool_call_id, id),
                _ => panic!("expected ToolCallStart"),
            }
            match tool_args(raw, "{}") {
                Event::ToolCallArgs(e) => assert_eq!(e.tool_call_id, id),
                _ => panic!("expected ToolCallArgs"),
            }
            match tool_end(raw) {
                Event::ToolCallEnd(e) => assert_eq!(e.tool_call_id, id),
                _ => panic!("expected ToolCallEnd"),
            }
            match tool_result(raw, "ok") {
                Event::ToolCallResult(e) => assert_eq!(e.tool_call_id, id),
                _ => panic!("expected ToolCallResult"),
            }
        }
    }

    #[test]
    fn invalid_thread_id_uses_deterministic_fallback() {
        let raw = runotion_core::Id::from_raw("not-a-uuid");
        assert!(try_thread_id_from(&raw).is_none());
        assert_eq!(thread_id_from(&raw), thread_id_from(&raw));
        let valid = runotion_core::Id::new();
        assert!(try_thread_id_from(&valid).is_some());
    }
}
