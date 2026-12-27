//! AI Agentic 工具白名单与执行器：模型只能通过本模块声明的工具读写工作区，
//! 所有写操作先 `ChangesetRecorder::touch_page` 再落库，保证一次运行可原子回滚。
//!
//! 【P2-2 施工区】`tool_specs` 的工具名/参数 Schema 与 `execute_tool` 签名为 AGY 契约，禁止改动。

mod exec;
mod schema;

#[cfg(test)]
mod tests;

pub use exec::execute_tool;
pub use schema::*;
