//! Agentic 工具声明、参数草稿与公共类型。

use crate::agent::RunScope;
use crate::error::{AgentError, AgentResult};
use crate::llm::ToolSpec;
use crate::retrieval::{Citation, Retriever};
use crate::undo::ChangesetRecorder;
use runotion_core::{BlockKind, Store};
use serde::Deserialize;
use serde_json::json;

pub const TOOL_SEARCH_WORKSPACE: &str = "search_workspace";
pub const TOOL_LIST_PAGES: &str = "list_pages";
pub const TOOL_READ_PAGE: &str = "read_page";
pub const TOOL_APPEND_BLOCKS: &str = "append_blocks";
pub const TOOL_UPDATE_BLOCK: &str = "update_block";
pub const TOOL_DELETE_BLOCK: &str = "delete_block";
pub const TOOL_CREATE_PAGE: &str = "create_page";
pub const TOOL_RENAME_PAGE: &str = "rename_page";

pub const READ_TOOLS: &[&str] = &[TOOL_SEARCH_WORKSPACE, TOOL_LIST_PAGES, TOOL_READ_PAGE];
pub const WRITE_TOOLS: &[&str] = &[
    TOOL_APPEND_BLOCKS,
    TOOL_UPDATE_BLOCK,
    TOOL_DELETE_BLOCK,
    TOOL_CREATE_PAGE,
    TOOL_RENAME_PAGE,
];

/// 模型输出的块草稿（`append_blocks` / `create_page.blocks` 元素）
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct BlockDraft {
    /// paragraph | heading | bulleted_list | numbered_list | todo | toggle | quote | callout | divider | code
    pub kind: String,
    #[serde(default)]
    pub text: String,
    /// heading 级别 1-3（缺省 2）
    #[serde(default)]
    pub level: Option<u8>,
    /// todo 勾选态（缺省 false）
    #[serde(default)]
    pub checked: Option<bool>,
    /// code 语言（缺省 "plain"）
    #[serde(default)]
    pub language: Option<String>,
}

/// 工具执行上下文
pub struct ToolContext<'a> {
    pub store: &'a dyn Store,
    pub retriever: &'a dyn Retriever,
    pub scope: &'a RunScope,
    pub recorder: &'a mut ChangesetRecorder,
    pub allow_writes: bool,
}

/// 工具执行结果：`content` 为回灌给模型的 JSON 字符串；`citations` 合入本次运行溯源卡片
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ToolOutput {
    pub content: String,
    pub citations: Vec<Citation>,
}

/// 生成暴露给模型的工具声明；`allow_writes = false` 时只含 `READ_TOOLS`。
pub fn tool_specs(allow_writes: bool) -> Vec<ToolSpec> {
    let mut specs = vec![
        ToolSpec {
            name: TOOL_SEARCH_WORKSPACE.into(),
            description:
                "在用户的 Runotion 工作区中全文检索页面与块，返回 page_id/block_id/标题/片段。"
                    .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "query": {"type": "string", "description": "检索关键词"},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 20}
                },
                "required": ["query"]
            }),
        },
        ToolSpec {
            name: TOOL_LIST_PAGES.into(),
            description: "列出工作区全部未删除页面（id、标题、父页面 id）。".into(),
            parameters: json!({"type": "object", "properties": {}}),
        },
        ToolSpec {
            name: TOOL_READ_PAGE.into(),
            description:
                "读取一个页面的标题与全部块（含 block_id、类型、纯文本），编辑前应先读取。".into(),
            parameters: json!({
                "type": "object",
                "properties": {"page_id": {"type": "string"}},
                "required": ["page_id"]
            }),
        },
    ];
    if allow_writes {
        let block_draft = json!({
            "type": "object",
            "properties": {
                "kind": {"type": "string", "enum": ["paragraph","heading","bulleted_list","numbered_list","todo","toggle","quote","callout","divider","code"]},
                "text": {"type": "string"},
                "level": {"type": "integer", "minimum": 1, "maximum": 3},
                "checked": {"type": "boolean"},
                "language": {"type": "string"}
            },
            "required": ["kind"]
        });
        specs.extend([
            ToolSpec {
                name: TOOL_APPEND_BLOCKS.into(),
                description: "在页面中插入新块：给 after_block_id 则插在该块之后，否则追加到页尾。"
                    .into(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "page_id": {"type": "string"},
                        "after_block_id": {"type": "string"},
                        "blocks": {"type": "array", "items": block_draft, "minItems": 1}
                    },
                    "required": ["page_id", "blocks"]
                }),
            },
            ToolSpec {
                name: TOOL_UPDATE_BLOCK.into(),
                description: "改写某个块的纯文本内容（保留块类型）。".into(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "page_id": {"type": "string"},
                        "block_id": {"type": "string"},
                        "text": {"type": "string"}
                    },
                    "required": ["page_id", "block_id", "text"]
                }),
            },
            ToolSpec {
                name: TOOL_DELETE_BLOCK.into(),
                description: "删除页面中的一个块。".into(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "page_id": {"type": "string"},
                        "block_id": {"type": "string"}
                    },
                    "required": ["page_id", "block_id"]
                }),
            },
            ToolSpec {
                name: TOOL_CREATE_PAGE.into(),
                description: "新建页面（可选父页面、图标与初始块）。".into(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "title": {"type": "string"},
                        "parent_id": {"type": "string"},
                        "icon": {"type": "string"},
                        "blocks": {"type": "array", "items": block_draft}
                    },
                    "required": ["title"]
                }),
            },
            ToolSpec {
                name: TOOL_RENAME_PAGE.into(),
                description: "修改页面标题。".into(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "page_id": {"type": "string"},
                        "title": {"type": "string"}
                    },
                    "required": ["page_id", "title"]
                }),
            },
        ]);
    }
    specs
}

/// 草稿 → 领域块类型。未知 kind 返回 `AgentError::Tool`。
/// 映射：heading→Heading{level: clamp(1..=3, 缺省 2)}；todo→Todo{checked}；toggle→Toggle{collapsed:false}；
/// callout→Callout{icon:"💡", color:"default"}；code→Code{language 缺省 "plain"}；其余一一对应。
pub fn parse_block_kind(draft: &BlockDraft) -> AgentResult<BlockKind> {
    let kind = match draft.kind.as_str() {
        "paragraph" => BlockKind::Paragraph,
        "heading" => BlockKind::Heading {
            level: draft.level.unwrap_or(2).clamp(1, 3),
        },
        "bulleted_list" => BlockKind::BulletedList,
        "numbered_list" => BlockKind::NumberedList,
        "todo" => BlockKind::Todo {
            checked: draft.checked.unwrap_or(false),
        },
        "toggle" => BlockKind::Toggle { collapsed: false },
        "quote" => BlockKind::Quote,
        "callout" => BlockKind::Callout {
            icon: "💡".into(),
            color: "default".into(),
        },
        "divider" => BlockKind::Divider,
        "code" => BlockKind::Code {
            language: draft
                .language
                .clone()
                .filter(|l| !l.is_empty())
                .unwrap_or_else(|| "plain".into()),
        },
        other => {
            return Err(AgentError::Tool(format!("unknown block kind: {other}")));
        }
    };
    Ok(kind)
}
