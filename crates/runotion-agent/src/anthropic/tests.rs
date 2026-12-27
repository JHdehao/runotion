#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;
use crate::error::AgentError;
use crate::llm::{ChatMessage, ChatRequest, StreamDelta, ThinkingBlock, ToolCall, ToolSpec};
use serde_json::json;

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
fn thinking_budget_is_clamped_and_temperature_is_omitted() {
    let cases = [
        (crate::config::ReasoningEffort::Low, 1024_u64),
        (crate::config::ReasoningEffort::Medium, 2048),
        (crate::config::ReasoningEffort::High, 2048),
    ];
    for (effort, expected) in cases {
        let mut req = req_with(vec![ChatMessage::user("hi")], vec![]);
        req.max_tokens = 4096;
        req.reasoning_effort = Some(effort);
        let body = build_request_body(&req);
        assert_eq!(body["thinking"]["type"], "enabled");
        assert_eq!(body["thinking"]["budget_tokens"], expected);
        let budget = body["thinking"]["budget_tokens"].as_u64().unwrap();
        assert!(budget < 4096);
        // 必须为可见回答预留真实空间（至少一半 max_tokens）
        assert!(budget <= 4096 / 2);
        assert!(body.get("temperature").is_none());
    }

    // max_tokens 过小导致预算不足 1024：不开启 thinking，保留 temperature
    let mut small = req_with(vec![ChatMessage::user("hi")], vec![]);
    small.max_tokens = 1024;
    small.reasoning_effort = Some(crate::config::ReasoningEffort::Medium);
    let body = build_request_body(&small);
    assert!(body.get("thinking").is_none());
    assert!((body["temperature"].as_f64().unwrap() - 0.3).abs() < 1e-6);

    // Off 不开启 thinking
    let mut off = req_with(vec![ChatMessage::user("hi")], vec![]);
    off.reasoning_effort = Some(crate::config::ReasoningEffort::Off);
    assert!(build_request_body(&off).get("thinking").is_none());
}

#[test]
fn thinking_blocks_with_signature_replay_before_text_and_tool_use() {
    let thinking = ThinkingBlock::thinking("先读页面", "sig-abc");
    let assistant = ChatMessage::assistant(
        "hello",
        vec![ToolCall {
            id: "toolu_1".into(),
            name: "read_page".into(),
            arguments: "{}".into(),
        }],
    )
    .with_thinking_blocks(vec![thinking.clone(), ThinkingBlock::redacted("opaque")]);
    let mut req = req_with(
        vec![
            ChatMessage::user("q"),
            assistant,
            ChatMessage::tool_result("toolu_1", "result"),
        ],
        vec![ToolSpec {
            name: "read_page".into(),
            description: "read".into(),
            parameters: json!({"type": "object"}),
        }],
    );
    req.max_tokens = 4096;
    req.reasoning_effort = Some(crate::config::ReasoningEffort::Medium);
    let body = build_request_body(&req);
    let content = body["messages"][1]["content"].as_array().unwrap();
    assert_eq!(content[0]["type"], "thinking");
    assert_eq!(content[0]["thinking"], "先读页面");
    assert_eq!(content[0]["signature"], "sig-abc");
    assert_eq!(content[1]["type"], "redacted_thinking");
    assert_eq!(content[1]["data"], "opaque");
    assert_eq!(content[2]["type"], "text");
    assert_eq!(content[3]["type"], "tool_use");
    assert!(body.get("temperature").is_none());
}

#[test]
fn thinking_is_disabled_when_tool_history_has_no_replayable_blocks() {
    let assistant = ChatMessage::assistant(
        "",
        vec![ToolCall {
            id: "toolu_1".into(),
            name: "read_page".into(),
            arguments: "{}".into(),
        }],
    );
    let mut req = req_with(
        vec![
            ChatMessage::user("q"),
            assistant,
            ChatMessage::tool_result("toolu_1", "result"),
        ],
        vec![ToolSpec {
            name: "read_page".into(),
            description: "read".into(),
            parameters: json!({"type": "object"}),
        }],
    );
    req.reasoning_effort = Some(crate::config::ReasoningEffort::Medium);
    let body = build_request_body(&req);
    assert!(body.get("thinking").is_none());
    assert!((body["temperature"].as_f64().unwrap() - 0.3).abs() < 1e-6);
    assert_eq!(body["messages"][1]["content"][0]["type"], "tool_use");
}

#[test]
fn parse_collects_thinking_block_and_signature_on_stop() {
    let mut state = AnthropicStreamState::default();
    assert!(
        parse_event(
            "content_block_start",
            r#"{"index":0,"content_block":{"type":"thinking","thinking":""}}"#,
            &mut state
        )
        .unwrap()
        .is_empty()
    );
    let d1 = parse_event(
        "content_block_delta",
        r#"{"index":0,"delta":{"type":"thinking_delta","thinking":"思"}}"#,
        &mut state,
    )
    .unwrap();
    assert_eq!(d1, vec![StreamDelta::Reasoning("思".into())]);
    let d2 = parse_event(
        "content_block_delta",
        r#"{"index":0,"delta":{"type":"thinking_delta","thinking":"考"}}"#,
        &mut state,
    )
    .unwrap();
    assert_eq!(d2, vec![StreamDelta::Reasoning("考".into())]);
    let sig = parse_event(
        "content_block_delta",
        r#"{"index":0,"delta":{"type":"signature_delta","signature":"sig-xyz"}}"#,
        &mut state,
    )
    .unwrap();
    assert!(sig.is_empty());
    let stop = parse_event("content_block_stop", r#"{"index":0}"#, &mut state).unwrap();
    assert_eq!(
        stop,
        vec![StreamDelta::ThinkingBlock(ThinkingBlock::thinking(
            "思考", "sig-xyz"
        ))]
    );
    assert!(state.open_thinking.is_empty());

    let redacted = parse_event(
        "content_block_start",
        r#"{"index":1,"content_block":{"type":"redacted_thinking","data":"opaque"}}"#,
        &mut state,
    )
    .unwrap();
    assert_eq!(
        redacted,
        vec![StreamDelta::ThinkingBlock(ThinkingBlock::redacted(
            "opaque"
        ))]
    );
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
    // 空 assistant 占位消息被跳过：q + 合并工具结果 + next
    assert_eq!(msgs.len(), 3);
    assert_eq!(msgs[1]["role"], "user");
    let results = msgs[1]["content"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0]["tool_use_id"], "t1");
    assert_eq!(results[1]["tool_use_id"], "t2");
    assert_eq!(msgs[2]["content"], "next");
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

#[test]
fn input_json_delta_without_tool_block_mapping_is_protocol_error() {
    let mut state = AnthropicStreamState::default();
    // block 0 是文本块，工具 content_block_start 缺失时不能把参数路由到 tool index 0
    assert!(
        parse_event(
            "content_block_start",
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#,
            &mut state,
        )
        .unwrap()
        .is_empty()
    );
    let err = parse_event(
        "content_block_delta",
        r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"q\":"}}"#,
        &mut state,
    )
    .unwrap_err();
    assert!(matches!(err, AgentError::Protocol(m) if m.contains("unknown tool block")));
}
