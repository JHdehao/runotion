use runotion_core::CoreError;
use thiserror::Error;

pub type AgentResult<T> = Result<T, AgentError>;

#[derive(Debug, Error)]
pub enum AgentError {
    /// 网络/HTTP 传输层失败（连接拒绝、超时、非 2xx 状态码等）
    #[error("http error: {0}")]
    Http(String),

    /// 上游 LLM 流协议解析失败（SSE 帧或 JSON 结构不符合预期）
    #[error("protocol error: {0}")]
    Protocol(String),

    /// 工具调用失败（参数非法、目标不存在、越权工具名）
    #[error("tool error: {0}")]
    Tool(String),

    /// 模型路由配置非法（缺 API Key、未知 provider 等）
    #[error("config error: {0}")]
    Config(String),

    /// 用户中途取消运行
    #[error("run cancelled")]
    Cancelled,

    /// 超过最大自主推理轮数
    #[error("max agent steps exceeded: {0}")]
    MaxSteps(usize),

    #[error(transparent)]
    Core(#[from] CoreError),

    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
}

impl AgentError {
    /// AG-UI `RunError.code` 稳定错误码
    pub fn code(&self) -> &'static str {
        match self {
            Self::Http(_) => "http",
            Self::Protocol(_) => "protocol",
            Self::Tool(_) => "tool",
            Self::Config(_) => "config",
            Self::Cancelled => "cancelled",
            Self::MaxSteps(_) => "max_steps",
            Self::Core(_) => "core",
            Self::Serialization(_) => "serialization",
        }
    }
}
