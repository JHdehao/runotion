//! 多模型路由：默认连接本机 OpenAI 兼容端点（Ollama / LM Studio / vLLM / llama.cpp），可切换 OpenAI / Anthropic。

use crate::error::{AgentError, AgentResult};
use serde::{Deserialize, Serialize};

pub const DEFAULT_LOCAL_BASE_URL: &str = "http://127.0.0.1:11434/v1";
pub const DEFAULT_LOCAL_MODEL: &str = "qwen2.5:14b";
pub const DEFAULT_ANTHROPIC_BASE_URL: &str = "https://api.anthropic.com/v1";
pub const ANTHROPIC_VERSION: &str = "2023-06-01";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    /// OpenAI Chat Completions 兼容协议（Ollama / LM Studio / vLLM / llama.cpp / OpenAI 官方）
    OpenAiCompat,
    /// Anthropic Messages 协议
    Anthropic,
}

impl ProviderKind {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "openai" | "openai_compat" | "local" | "ollama" => Some(Self::OpenAiCompat),
            "anthropic" | "claude" => Some(Self::Anthropic),
            _ => None,
        }
    }
}

/// 思考/推理强度档位（用于模型选择弹窗调节，支持 OpenAI `reasoning_effort` 与 Anthropic `thinking`）
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningEffort {
    Off,
    Low,
    #[default]
    Medium,
    High,
}

impl ReasoningEffort {
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "关闭",
            Self::Low => "低",
            Self::Medium => "中",
            Self::High => "高",
        }
    }

    pub fn as_openai_str(self) -> &'static str {
        match self {
            Self::Off => "none",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }

    pub fn anthropic_budget(self) -> Option<u32> {
        match self {
            Self::Off => None,
            Self::Low => Some(1024),
            Self::Medium => Some(4096),
            Self::High => Some(10000),
        }
    }
}

/// 一条模型路由（UI 模型设置面板的一行）
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelRoute {
    pub label: String,
    pub provider: ProviderKind,
    /// 不含尾部 `/` 的 API 根，例如 `http://127.0.0.1:11434/v1`
    pub base_url: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    pub max_tokens: u32,
    pub temperature: f32,
    /// 单次读超时（秒）：流式期间两帧间最长等待
    pub read_timeout_secs: u64,
    /// 思考强度档位（缺省为中）
    #[serde(default)]
    pub reasoning_effort: ReasoningEffort,
}

impl Default for ModelRoute {
    fn default() -> Self {
        Self::local_default()
    }
}

impl ModelRoute {
    pub fn local_default() -> Self {
        Self {
            label: "Local LLM".to_string(),
            provider: ProviderKind::OpenAiCompat,
            base_url: DEFAULT_LOCAL_BASE_URL.to_string(),
            model: DEFAULT_LOCAL_MODEL.to_string(),
            api_key: None,
            max_tokens: 4096,
            temperature: 0.4,
            read_timeout_secs: 120,
            reasoning_effort: ReasoningEffort::Medium,
        }
    }

    /// 读取环境变量覆盖：`RUNOTION_LLM_PROVIDER` / `RUNOTION_LLM_BASE_URL` /
    /// `RUNOTION_LLM_MODEL` / `RUNOTION_LLM_API_KEY`（缺省回落本地模型端点）。
    pub fn from_env() -> AgentResult<Self> {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    /// 可注入的查找函数，便于测试
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> AgentResult<Self> {
        let mut route = Self::local_default();
        if let Some(raw) = lookup("RUNOTION_LLM_PROVIDER") {
            route.provider = ProviderKind::parse(&raw)
                .ok_or_else(|| AgentError::Config(format!("unknown provider: {raw}")))?;
            if route.provider == ProviderKind::Anthropic {
                route.label = "Anthropic".to_string();
                route.base_url = DEFAULT_ANTHROPIC_BASE_URL.to_string();
                route.model = "claude-sonnet-4-5".to_string();
            }
        }
        if let Some(url) = lookup("RUNOTION_LLM_BASE_URL") {
            route.base_url = url.trim_end_matches('/').to_string();
        }
        if let Some(model) = lookup("RUNOTION_LLM_MODEL") {
            route.model = model;
        }
        route.api_key = lookup("RUNOTION_LLM_API_KEY").filter(|k| !k.is_empty());
        route.validate()?;
        Ok(route)
    }

    pub fn validate(&self) -> AgentResult<()> {
        if self.base_url.is_empty() || self.model.is_empty() {
            return Err(AgentError::Config(
                "base_url/model must not be empty".into(),
            ));
        }
        if self.provider == ProviderKind::Anthropic && self.api_key.is_none() {
            return Err(AgentError::Config(
                "anthropic route requires api_key".into(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn default_route_is_local_openai_compat() {
        let r = ModelRoute::from_lookup(|_| None).unwrap();
        assert_eq!(r.provider, ProviderKind::OpenAiCompat);
        assert_eq!(r.base_url, DEFAULT_LOCAL_BASE_URL);
        assert_eq!(r.model, DEFAULT_LOCAL_MODEL);
    }

    #[test]
    fn anthropic_requires_key() {
        let err =
            ModelRoute::from_lookup(|k| (k == "RUNOTION_LLM_PROVIDER").then(|| "claude".into()));
        assert!(matches!(err, Err(AgentError::Config(_))));
        let ok = ModelRoute::from_lookup(|k| match k {
            "RUNOTION_LLM_PROVIDER" => Some("anthropic".into()),
            "RUNOTION_LLM_API_KEY" => Some("sk-test".into()),
            "RUNOTION_LLM_BASE_URL" => Some("https://x.example/v1/".into()),
            _ => None,
        })
        .unwrap();
        assert_eq!(ok.base_url, "https://x.example/v1");
    }
}
