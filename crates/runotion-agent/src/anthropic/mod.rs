//! Anthropic Messages API 流式客户端。

use crate::config::{ANTHROPIC_VERSION, ModelRoute};
use crate::error::{AgentError, AgentResult};
use crate::llm::{CancelToken, ChatRequest, LlmClient, StreamDelta};
use crate::sse::SseParser;
use std::io::Read;
use std::time::Duration;

mod request;
mod stream;
#[cfg(test)]
mod tests;

pub use request::build_request_body;
pub use stream::{AnthropicStreamState, parse_event};

use stream::handle_sse_event;

pub struct AnthropicClient {
    pub route: ModelRoute,
}

impl AnthropicClient {
    pub fn new(route: ModelRoute) -> Self {
        Self { route }
    }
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
        // 流在 content_block_stop/message_stop 前结束（如连接截断）时，也交付已累积思考块
        for (_, block) in state.open_thinking.drain(..) {
            on_delta(StreamDelta::ThinkingBlock(block));
        }
        if !saw_finish {
            on_delta(StreamDelta::Finish {
                reason: "eof".into(),
            });
        }
        Ok(())
    }
}
