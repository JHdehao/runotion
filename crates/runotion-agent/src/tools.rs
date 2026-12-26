//! AI Agentic 工具白名单与执行器：模型只能通过本文件声明的工具读写工作区，
//! 所有写操作先 `ChangesetRecorder::touch_page` 再落库，保证一次运行可原子回滚。
//!
//! 【P2-2 施工区】`tool_specs` 的工具名/参数 Schema 与 `execute_tool` 签名为 AGY 契约，禁止改动；
//! 函数体由 CC 实现。

use crate::agent::RunScope;
use crate::error::{AgentError, AgentResult};
use crate::llm::ToolSpec;
use crate::retrieval::{Citation, Retriever};
use crate::undo::ChangesetRecorder;
use runotion_core::{
    Block, BlockKind, CoreError, CreatePageInput, Id, Page, PageKind, PageStyle, RichText, Store,
    UpdatePagePatch,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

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

#[derive(Deserialize)]
struct EmptyArgs {}

#[derive(Deserialize)]
struct SearchArgs {
    query: String,
    #[serde(default)]
    limit: Option<i64>,
}

#[derive(Deserialize)]
struct ReadPageArgs {
    page_id: String,
}

#[derive(Deserialize)]
struct AppendBlocksArgs {
    page_id: String,
    #[serde(default)]
    after_block_id: Option<String>,
    blocks: Vec<BlockDraft>,
}

#[derive(Deserialize)]
struct UpdateBlockArgs {
    page_id: String,
    block_id: String,
    text: String,
}

#[derive(Deserialize)]
struct DeleteBlockArgs {
    page_id: String,
    block_id: String,
}

#[derive(Deserialize)]
struct CreatePageArgs {
    title: String,
    #[serde(default)]
    parent_id: Option<String>,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    blocks: Vec<BlockDraft>,
}

#[derive(Deserialize)]
struct RenamePageArgs {
    page_id: String,
    title: String,
}

fn parse_args<T: DeserializeOwned>(value: &Value) -> AgentResult<T> {
    serde_json::from_value(value.clone())
        .map_err(|e| AgentError::Tool(format!("invalid arguments: {e}")))
}

fn require_active_page(store: &dyn Store, raw_id: &str) -> AgentResult<Page> {
    let id = Id::from_raw(raw_id);
    match store.get_page(&id) {
        Ok(page) => {
            if page.trashed_at.is_some() {
                Err(AgentError::Tool(format!("page is in trash: {raw_id}")))
            } else {
                Ok(page)
            }
        }
        Err(CoreError::NotFound { .. }) => {
            Err(AgentError::Tool(format!("page not found: {raw_id}")))
        }
        Err(e) => Err(AgentError::from(e)),
    }
}

fn require_block(store: &dyn Store, page_id: &Id, raw_block_id: &str) -> AgentResult<Block> {
    let block_id = Id::from_raw(raw_block_id);
    store
        .list_blocks(page_id)?
        .into_iter()
        .find(|b| b.id == block_id)
        .ok_or_else(|| {
            AgentError::Tool(format!(
                "block not found in page {}: {raw_block_id}",
                page_id.as_str()
            ))
        })
}

fn truncate_chars(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// 执行一次工具调用。
///
/// 实现要求（CC）：
/// - 未知工具名、或 `allow_writes=false` 时调用写工具 → `AgentError::Tool`（引擎会把错误回灌模型，不中断运行）；
/// - `args_json` 空串视为 `{}`；参数反序列化失败 → `AgentError::Tool("invalid arguments: ...")`；
/// - `search_workspace`：走 `ctx.retriever.retrieve(store, query, scope, limit 缺省 8 上限 20)`，结果同时放入 `citations`；
///   content = `{"results":[{"page_id","block_id","title","snippet"}]}`；
/// - `list_pages`：content = `{"pages":[{"page_id","title","parent_id","icon"}]}`；
/// - `read_page`：content = `{"page_id","title","blocks":[{"block_id","kind","text","parent_block_id"}]}`（kind 用 `kind_name()`，
///   Todo 额外带 `"checked"`），并给出一条该页 Citation（snippet 为前 160 字符正文）；
/// - 所有写工具：校验 page 存在且未进回收站、block 属于该 page，然后先 `ctx.recorder.touch_page` 再写库，
///   并 `ctx.recorder.note(...)` 记录中文动作描述（如「在《标题》追加 3 个块」）；
/// - `append_blocks`：按顺序逐个 `store.create_block`，后一个插在前一个之后；content = `{"created_block_ids":[...]}`；
/// - `update_block`：保留 kind，替换 `content = RichText::from_plain(text)`，经 `store.upsert_block`；
/// - `delete_block`：`store.delete_block`；
/// - `create_page`：`store.create_page`（kind Page，parent 可选），`ctx.recorder.record_created`，再依次创建初始块；
///   content = `{"page_id": "...", "created_block_ids":[...]}`；
/// - `rename_page`：`store.update_page(title)`；
/// - 写工具 content 一律含 `"ok": true`。
pub fn execute_tool(
    name: &str,
    args_json: &str,
    ctx: &mut ToolContext<'_>,
) -> AgentResult<ToolOutput> {
    if !READ_TOOLS.contains(&name) && !WRITE_TOOLS.contains(&name) {
        return Err(AgentError::Tool(format!("unknown tool: {name}")));
    }
    if WRITE_TOOLS.contains(&name) && !ctx.allow_writes {
        return Err(AgentError::Tool(format!(
            "write tool not allowed in read-only mode: {name}"
        )));
    }
    let trimmed = args_json.trim();
    let raw = if trimmed.is_empty() { "{}" } else { trimmed };
    let value: Value = serde_json::from_str(raw)
        .map_err(|e| AgentError::Tool(format!("invalid arguments: {e}")))?;

    match name {
        TOOL_SEARCH_WORKSPACE => {
            let args: SearchArgs = parse_args(&value)?;
            let limit = args.limit.unwrap_or(8).clamp(1, 20) as usize;
            let citations = ctx
                .retriever
                .retrieve(ctx.store, &args.query, ctx.scope, limit)?;
            let results: Vec<Value> = citations
                .iter()
                .map(|c| {
                    json!({
                        "page_id": c.page_id.as_str(),
                        "block_id": c.block_id.as_ref().map(|b| b.as_str()),
                        "title": c.title,
                        "snippet": c.snippet,
                    })
                })
                .collect();
            let content = json!({"results": results}).to_string();
            Ok(ToolOutput { content, citations })
        }
        TOOL_LIST_PAGES => {
            let _: EmptyArgs = parse_args(&value)?;
            let pages = ctx.store.list_all_active_pages()?;
            let arr: Vec<Value> = pages
                .iter()
                .map(|p| {
                    json!({
                        "page_id": p.id.as_str(),
                        "title": p.title,
                        "parent_id": p.parent_id.as_ref().map(|id| id.as_str()),
                        "icon": p.icon,
                    })
                })
                .collect();
            Ok(ToolOutput {
                content: json!({"pages": arr}).to_string(),
                citations: Vec::new(),
            })
        }
        TOOL_READ_PAGE => {
            let args: ReadPageArgs = parse_args(&value)?;
            let page = require_active_page(ctx.store, &args.page_id)?;
            let blocks = ctx.store.list_blocks(&page.id)?;
            let mut blocks_json: Vec<Value> = Vec::with_capacity(blocks.len());
            let mut body = String::new();
            for block in &blocks {
                let text = block.content.plain_text();
                if !text.is_empty() {
                    if !body.is_empty() {
                        body.push('\n');
                    }
                    body.push_str(&text);
                }
                let mut obj = Map::new();
                obj.insert("block_id".into(), json!(block.id.as_str()));
                obj.insert("kind".into(), json!(block.kind.kind_name()));
                obj.insert("text".into(), json!(text));
                obj.insert(
                    "parent_block_id".into(),
                    json!(block.parent_block_id.as_ref().map(|id| id.as_str())),
                );
                if let BlockKind::Todo { checked } = &block.kind {
                    obj.insert("checked".into(), json!(checked));
                }
                blocks_json.push(Value::Object(obj));
            }
            let snippet = truncate_chars(&body, 160);
            let citations = vec![Citation {
                page_id: page.id.clone(),
                block_id: None,
                title: page.title.clone(),
                snippet,
                score: 0.0,
            }];
            let content = json!({
                "page_id": page.id.as_str(),
                "title": page.title,
                "blocks": blocks_json,
            })
            .to_string();
            Ok(ToolOutput { content, citations })
        }
        TOOL_APPEND_BLOCKS => {
            let args: AppendBlocksArgs = parse_args(&value)?;
            let page = require_active_page(ctx.store, &args.page_id)?;
            if args.blocks.is_empty() {
                return Err(AgentError::Tool("blocks must not be empty".into()));
            }
            let existing = ctx.store.list_blocks(&page.id)?;
            let mut anchor: Option<Id> = match args.after_block_id.as_deref() {
                Some(raw_id) => {
                    let id = Id::from_raw(raw_id);
                    if !existing.iter().any(|b| b.id == id) {
                        return Err(AgentError::Tool(format!(
                            "after_block_id not found in page: {raw_id}"
                        )));
                    }
                    Some(id)
                }
                None => existing.last().map(|b| b.id.clone()),
            };
            let mut drafts: Vec<(BlockKind, RichText)> = Vec::with_capacity(args.blocks.len());
            for draft in &args.blocks {
                drafts.push((parse_block_kind(draft)?, RichText::from_plain(&draft.text)));
            }
            ctx.recorder.touch_page(ctx.store, &page.id)?;
            let mut created_ids: Vec<Id> = Vec::with_capacity(drafts.len());
            for (kind, content) in drafts {
                let created =
                    ctx.store
                        .create_block(&page.id, None, anchor.as_ref(), kind, content)?;
                anchor = Some(created.id.clone());
                created_ids.push(created.id);
            }
            ctx.recorder.note(format!(
                "在《{}》追加 {} 个块",
                page.title,
                created_ids.len()
            ));
            let ids: Vec<&str> = created_ids.iter().map(|id| id.as_str()).collect();
            let content = json!({
                "ok": true,
                "created_block_ids": ids,
            })
            .to_string();
            Ok(ToolOutput {
                content,
                citations: Vec::new(),
            })
        }
        TOOL_UPDATE_BLOCK => {
            let args: UpdateBlockArgs = parse_args(&value)?;
            let page = require_active_page(ctx.store, &args.page_id)?;
            let mut block = require_block(ctx.store, &page.id, &args.block_id)?;
            ctx.recorder.touch_page(ctx.store, &page.id)?;
            block.content = RichText::from_plain(&args.text);
            let saved = ctx.store.upsert_block(&block)?;
            ctx.recorder.note(format!(
                "更新《{}》中的 {} 块",
                page.title,
                saved.kind.kind_name()
            ));
            let content = json!({
                "ok": true,
                "block_id": saved.id.as_str(),
            })
            .to_string();
            Ok(ToolOutput {
                content,
                citations: Vec::new(),
            })
        }
        TOOL_DELETE_BLOCK => {
            let args: DeleteBlockArgs = parse_args(&value)?;
            let page = require_active_page(ctx.store, &args.page_id)?;
            let block = require_block(ctx.store, &page.id, &args.block_id)?;
            ctx.recorder.touch_page(ctx.store, &page.id)?;
            ctx.store.delete_block(&block.id)?;
            ctx.recorder.note(format!(
                "删除《{}》中的 {} 块",
                page.title,
                block.kind.kind_name()
            ));
            let content = json!({
                "ok": true,
                "block_id": block.id.as_str(),
            })
            .to_string();
            Ok(ToolOutput {
                content,
                citations: Vec::new(),
            })
        }
        TOOL_CREATE_PAGE => {
            let args: CreatePageArgs = parse_args(&value)?;
            let parent_id = match args.parent_id.as_deref().filter(|s| !s.is_empty()) {
                Some(raw_id) => Some(require_active_page(ctx.store, raw_id)?.id),
                None => None,
            };
            let mut drafts: Vec<(BlockKind, RichText)> = Vec::with_capacity(args.blocks.len());
            for draft in &args.blocks {
                drafts.push((parse_block_kind(draft)?, RichText::from_plain(&draft.text)));
            }
            let page = ctx.store.create_page(CreatePageInput {
                parent_id,
                kind: PageKind::Page,
                title: args.title.clone(),
                icon: args.icon.clone(),
                cover: None,
                style: PageStyle::default(),
                after_id: None,
            })?;
            ctx.recorder.record_created(&page.id);
            let mut anchor: Option<Id> = None;
            let mut created_ids: Vec<Id> = Vec::with_capacity(drafts.len());
            for (kind, content) in drafts {
                let created =
                    ctx.store
                        .create_block(&page.id, None, anchor.as_ref(), kind, content)?;
                anchor = Some(created.id.clone());
                created_ids.push(created.id);
            }
            ctx.recorder.note(format!(
                "新建页面《{}》（{} 个块）",
                args.title,
                created_ids.len()
            ));
            let ids: Vec<&str> = created_ids.iter().map(|id| id.as_str()).collect();
            let content = json!({
                "ok": true,
                "page_id": page.id.as_str(),
                "created_block_ids": ids,
            })
            .to_string();
            Ok(ToolOutput {
                content,
                citations: Vec::new(),
            })
        }
        TOOL_RENAME_PAGE => {
            let args: RenamePageArgs = parse_args(&value)?;
            let page = require_active_page(ctx.store, &args.page_id)?;
            ctx.recorder.touch_page(ctx.store, &page.id)?;
            let updated = ctx.store.update_page(
                &page.id,
                UpdatePagePatch {
                    title: Some(args.title.clone()),
                    ..Default::default()
                },
            )?;
            ctx.recorder
                .note(format!("重命名《{}》为《{}》", page.title, updated.title));
            let content = json!({
                "ok": true,
                "page_id": updated.id.as_str(),
                "title": updated.title,
            })
            .to_string();
            Ok(ToolOutput {
                content,
                citations: Vec::new(),
            })
        }
        _ => Err(AgentError::Tool(format!("unknown tool: {name}"))),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::retrieval::HybridRetriever;
    use crate::undo::apply_tx_payload;
    use runotion_core::SqliteStore;

    fn create_page(store: &SqliteStore, title: &str) -> Id {
        store
            .create_page(CreatePageInput {
                parent_id: None,
                kind: PageKind::Page,
                title: title.into(),
                icon: None,
                cover: None,
                style: PageStyle::default(),
                after_id: None,
            })
            .unwrap()
            .id
    }

    fn add_block(store: &SqliteStore, page_id: &Id, kind: BlockKind, text: &str) -> Id {
        let anchor = store
            .list_blocks(page_id)
            .unwrap()
            .last()
            .map(|b| b.id.clone());
        store
            .create_block(
                page_id,
                None,
                anchor.as_ref(),
                kind,
                RichText::from_plain(text),
            )
            .unwrap()
            .id
    }

    fn texts(blocks: &[Block]) -> Vec<String> {
        blocks.iter().map(|b| b.content.plain_text()).collect()
    }

    #[test]
    fn parse_block_kind_covers_all_drafts_and_rejects_unknown() {
        let draft = |kind: &str, level, checked, language| BlockDraft {
            kind: kind.into(),
            text: String::new(),
            level,
            checked,
            language,
        };
        assert_eq!(
            parse_block_kind(&draft("paragraph", None, None, None)).unwrap(),
            BlockKind::Paragraph
        );
        assert_eq!(
            parse_block_kind(&draft("heading", None, None, None)).unwrap(),
            BlockKind::Heading { level: 2 }
        );
        assert_eq!(
            parse_block_kind(&draft("heading", Some(9), None, None)).unwrap(),
            BlockKind::Heading { level: 3 }
        );
        assert_eq!(
            parse_block_kind(&draft("todo", None, Some(true), None)).unwrap(),
            BlockKind::Todo { checked: true }
        );
        assert_eq!(
            parse_block_kind(&draft("toggle", None, None, None)).unwrap(),
            BlockKind::Toggle { collapsed: false }
        );
        assert_eq!(
            parse_block_kind(&draft("callout", None, None, None)).unwrap(),
            BlockKind::Callout {
                icon: "💡".into(),
                color: "default".into()
            }
        );
        assert_eq!(
            parse_block_kind(&draft("code", None, None, None)).unwrap(),
            BlockKind::Code {
                language: "plain".into()
            }
        );
        assert_eq!(
            parse_block_kind(&draft("code", None, None, Some("rust".into()))).unwrap(),
            BlockKind::Code {
                language: "rust".into()
            }
        );
        assert_eq!(
            parse_block_kind(&draft("divider", None, None, None)).unwrap(),
            BlockKind::Divider
        );
        let err = parse_block_kind(&draft("weird", None, None, None)).unwrap_err();
        assert!(matches!(err, AgentError::Tool(_)));
    }

    #[test]
    fn read_only_mode_rejects_write_tools() {
        let store = SqliteStore::open_in_memory("t").unwrap();
        let page = create_page(&store, "P");
        let retriever = HybridRetriever::default();
        let scope = RunScope::Workspace;
        let mut recorder = ChangesetRecorder::new();
        let ok = {
            let mut ctx = ToolContext {
                store: &store,
                retriever: &retriever,
                scope: &scope,
                recorder: &mut recorder,
                allow_writes: false,
            };
            let args = json!({
                "page_id": page.as_str(),
                "blocks": [{"kind": "paragraph", "text": "x"}]
            })
            .to_string();
            let err = execute_tool(TOOL_APPEND_BLOCKS, &args, &mut ctx).unwrap_err();
            assert!(matches!(err, AgentError::Tool(_)));
            // 只读工具仍可用
            execute_tool(TOOL_LIST_PAGES, "", &mut ctx).unwrap()
        };
        assert!(store.list_blocks(&page).unwrap().is_empty());
        assert!(recorder.is_empty());
        assert!(ok.content.contains("P"));
    }

    #[test]
    fn unknown_tool_and_empty_args_behave_consistently() {
        let store = SqliteStore::open_in_memory("t").unwrap();
        let retriever = HybridRetriever::default();
        let scope = RunScope::Workspace;
        let mut recorder = ChangesetRecorder::new();
        let mut ctx = ToolContext {
            store: &store,
            retriever: &retriever,
            scope: &scope,
            recorder: &mut recorder,
            allow_writes: true,
        };
        let err = execute_tool("rm_rf", "{}", &mut ctx).unwrap_err();
        assert!(matches!(err, AgentError::Tool(m) if m.contains("unknown tool")));
        let listing = execute_tool(TOOL_LIST_PAGES, "", &mut ctx).unwrap();
        assert!(listing.content.contains("\"pages\""));
        let err = execute_tool(TOOL_READ_PAGE, "", &mut ctx).unwrap_err();
        assert!(matches!(err, AgentError::Tool(m) if m.contains("invalid arguments")));
        let err = execute_tool(TOOL_READ_PAGE, "{bad json", &mut ctx).unwrap_err();
        assert!(matches!(err, AgentError::Tool(m) if m.contains("invalid arguments")));
    }

    #[test]
    fn read_page_output_contains_block_ids_and_citation() {
        let store = SqliteStore::open_in_memory("t").unwrap();
        let page = create_page(&store, "Page A");
        let b1 = add_block(&store, &page, BlockKind::Paragraph, "first");
        let b2 = add_block(&store, &page, BlockKind::Todo { checked: true }, "second");
        let retriever = HybridRetriever::default();
        let scope = RunScope::Workspace;
        let mut recorder = ChangesetRecorder::new();
        let mut ctx = ToolContext {
            store: &store,
            retriever: &retriever,
            scope: &scope,
            recorder: &mut recorder,
            allow_writes: true,
        };
        let args = json!({"page_id": page.as_str()}).to_string();
        let out = execute_tool(TOOL_READ_PAGE, &args, &mut ctx).unwrap();
        let v: Value = serde_json::from_str(&out.content).unwrap();
        assert_eq!(v["page_id"], page.as_str());
        assert_eq!(v["title"], "Page A");
        assert_eq!(v["blocks"][0]["block_id"], b1.as_str());
        assert_eq!(v["blocks"][0]["kind"], "paragraph");
        assert_eq!(v["blocks"][0]["text"], "first");
        assert_eq!(v["blocks"][1]["block_id"], b2.as_str());
        assert_eq!(v["blocks"][1]["kind"], "todo");
        assert_eq!(v["blocks"][1]["checked"], true);
        assert_eq!(out.citations.len(), 1);
        assert_eq!(out.citations[0].page_id, page);
        assert_eq!(out.citations[0].snippet, "first\nsecond");
    }

    #[test]
    fn append_blocks_keeps_order_with_and_without_anchor() {
        let store = SqliteStore::open_in_memory("t").unwrap();
        let page = create_page(&store, "P");
        let retriever = HybridRetriever::default();
        let scope = RunScope::Workspace;
        let mut recorder = ChangesetRecorder::new();
        let mut ctx = ToolContext {
            store: &store,
            retriever: &retriever,
            scope: &scope,
            recorder: &mut recorder,
            allow_writes: true,
        };
        // 空页追加 a、b
        let args = json!({
            "page_id": page.as_str(),
            "blocks": [{"kind": "paragraph", "text": "a"}, {"kind": "paragraph", "text": "b"}]
        })
        .to_string();
        let out = execute_tool(TOOL_APPEND_BLOCKS, &args, &mut ctx).unwrap();
        let v: Value = serde_json::from_str(&out.content).unwrap();
        assert_eq!(v["ok"], true);
        let a_id = v["created_block_ids"][0].as_str().unwrap().to_string();
        // 无 after_block_id 追加到页尾：c、d
        let args = json!({
            "page_id": page.as_str(),
            "blocks": [{"kind": "paragraph", "text": "c"}, {"kind": "paragraph", "text": "d"}]
        })
        .to_string();
        execute_tool(TOOL_APPEND_BLOCKS, &args, &mut ctx).unwrap();
        // 在 a 之后插入 x、y
        let args = json!({
            "page_id": page.as_str(),
            "after_block_id": a_id,
            "blocks": [{"kind": "paragraph", "text": "x"}, {"kind": "paragraph", "text": "y"}]
        })
        .to_string();
        execute_tool(TOOL_APPEND_BLOCKS, &args, &mut ctx).unwrap();
        let blocks = store.list_blocks(&page).unwrap();
        assert_eq!(texts(&blocks), vec!["a", "x", "y", "b", "c", "d"]);
    }

    #[test]
    fn update_block_preserves_kind() {
        let store = SqliteStore::open_in_memory("t").unwrap();
        let page = create_page(&store, "P");
        let block_id = add_block(&store, &page, BlockKind::Heading { level: 2 }, "old");
        let retriever = HybridRetriever::default();
        let scope = RunScope::Workspace;
        let mut recorder = ChangesetRecorder::new();
        let mut ctx = ToolContext {
            store: &store,
            retriever: &retriever,
            scope: &scope,
            recorder: &mut recorder,
            allow_writes: true,
        };
        let args = json!({
            "page_id": page.as_str(),
            "block_id": block_id.as_str(),
            "text": "new"
        })
        .to_string();
        let out = execute_tool(TOOL_UPDATE_BLOCK, &args, &mut ctx).unwrap();
        let v: Value = serde_json::from_str(&out.content).unwrap();
        assert_eq!(v["ok"], true);
        let blocks = store.list_blocks(&page).unwrap();
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].id, block_id);
        assert_eq!(blocks[0].kind, BlockKind::Heading { level: 2 });
        assert_eq!(blocks[0].content.plain_text(), "new");
    }

    #[test]
    fn create_page_records_created_and_writes_initial_blocks() {
        let store = SqliteStore::open_in_memory("t").unwrap();
        let parent = create_page(&store, "Parent");
        let retriever = HybridRetriever::default();
        let scope = RunScope::Workspace;
        let mut recorder = ChangesetRecorder::new();
        let mut ctx = ToolContext {
            store: &store,
            retriever: &retriever,
            scope: &scope,
            recorder: &mut recorder,
            allow_writes: true,
        };
        let args = json!({
            "title": "New Page",
            "parent_id": parent.as_str(),
            "icon": "📄",
            "blocks": [
                {"kind": "heading", "text": "Title", "level": 1},
                {"kind": "todo", "text": "Do it", "checked": true}
            ]
        })
        .to_string();
        let out = execute_tool(TOOL_CREATE_PAGE, &args, &mut ctx).unwrap();
        let v: Value = serde_json::from_str(&out.content).unwrap();
        assert_eq!(v["ok"], true);
        let new_id = Id::from_raw(v["page_id"].as_str().unwrap());
        let page = store.get_page(&new_id).unwrap();
        assert_eq!(page.title, "New Page");
        assert_eq!(page.parent_id, Some(parent));
        assert_eq!(page.icon.as_deref(), Some("📄"));
        let blocks = store.list_blocks(&new_id).unwrap();
        assert_eq!(texts(&blocks), vec!["Title", "Do it"]);
        assert_eq!(blocks[0].kind, BlockKind::Heading { level: 1 });
        assert_eq!(blocks[1].kind, BlockKind::Todo { checked: true });
        assert_eq!(recorder.created_pages(), &[new_id]);
    }

    #[test]
    fn write_operations_undo_restores_original_page() {
        let store = SqliteStore::open_in_memory("t").unwrap();
        let page = create_page(&store, "Original");
        let orig_id = add_block(&store, &page, BlockKind::Paragraph, "orig");
        let delete_id = add_block(&store, &page, BlockKind::Paragraph, "to delete");
        let retriever = HybridRetriever::default();
        let scope = RunScope::Workspace;
        let mut recorder = ChangesetRecorder::new();
        {
            let mut ctx = ToolContext {
                store: &store,
                retriever: &retriever,
                scope: &scope,
                recorder: &mut recorder,
                allow_writes: true,
            };
            let append = json!({
                "page_id": page.as_str(),
                "blocks": [{"kind": "paragraph", "text": "added"}]
            })
            .to_string();
            execute_tool(TOOL_APPEND_BLOCKS, &append, &mut ctx).unwrap();
            let update = json!({
                "page_id": page.as_str(),
                "block_id": orig_id.as_str(),
                "text": "changed"
            })
            .to_string();
            execute_tool(TOOL_UPDATE_BLOCK, &update, &mut ctx).unwrap();
            let delete = json!({
                "page_id": page.as_str(),
                "block_id": delete_id.as_str()
            })
            .to_string();
            execute_tool(TOOL_DELETE_BLOCK, &delete, &mut ctx).unwrap();
            let rename = json!({
                "page_id": page.as_str(),
                "title": "Renamed"
            })
            .to_string();
            execute_tool(TOOL_RENAME_PAGE, &rename, &mut ctx).unwrap();
        }
        assert_eq!(
            texts(&store.list_blocks(&page).unwrap()),
            vec!["changed", "added"]
        );
        assert_eq!(store.get_page(&page).unwrap().title, "Renamed");

        let (undo, redo) = recorder.build_payloads(&store).unwrap().unwrap();
        apply_tx_payload(&store, &undo, None).unwrap();
        assert_eq!(store.get_page(&page).unwrap().title, "Original");
        assert_eq!(
            texts(&store.list_blocks(&page).unwrap()),
            vec!["orig", "to delete"]
        );
        apply_tx_payload(&store, &redo, None).unwrap();
        assert_eq!(
            texts(&store.list_blocks(&page).unwrap()),
            vec!["changed", "added"]
        );
    }

    #[test]
    fn missing_trashed_pages_and_foreign_blocks_return_tool_errors() {
        let store = SqliteStore::open_in_memory("t").unwrap();
        let page = create_page(&store, "P");
        let other = create_page(&store, "Other");
        let other_block = add_block(&store, &other, BlockKind::Paragraph, "foreign");
        let trashed = create_page(&store, "Trashed");
        store.trash_page(&trashed).unwrap();
        let retriever = HybridRetriever::default();
        let scope = RunScope::Workspace;
        let mut recorder = ChangesetRecorder::new();
        let mut ctx = ToolContext {
            store: &store,
            retriever: &retriever,
            scope: &scope,
            recorder: &mut recorder,
            allow_writes: true,
        };
        // 不存在的页
        let missing = json!({"page_id": "no-such-page"}).to_string();
        assert!(matches!(
            execute_tool(TOOL_READ_PAGE, &missing, &mut ctx).unwrap_err(),
            AgentError::Tool(_)
        ));
        // 已进回收站
        let trashed_args = json!({"page_id": trashed.as_str()}).to_string();
        assert!(matches!(
            execute_tool(TOOL_READ_PAGE, &trashed_args, &mut ctx).unwrap_err(),
            AgentError::Tool(_)
        ));
        // 块不属于该页
        let foreign = json!({
            "page_id": page.as_str(),
            "block_id": other_block.as_str(),
            "text": "x"
        })
        .to_string();
        assert!(matches!(
            execute_tool(TOOL_UPDATE_BLOCK, &foreign, &mut ctx).unwrap_err(),
            AgentError::Tool(_)
        ));
        // after_block_id 不在页内
        let bad_anchor = json!({
            "page_id": page.as_str(),
            "after_block_id": other_block.as_str(),
            "blocks": [{"kind": "paragraph", "text": "x"}]
        })
        .to_string();
        assert!(matches!(
            execute_tool(TOOL_APPEND_BLOCKS, &bad_anchor, &mut ctx).unwrap_err(),
            AgentError::Tool(_)
        ));
        assert!(store.list_blocks(&page).unwrap().is_empty());
        assert!(recorder.is_empty());
    }

    #[test]
    fn search_workspace_wraps_retriever_results_and_citations() {
        let store = SqliteStore::open_in_memory("t").unwrap();
        let page = create_page(&store, "Rust Notes");
        let block_id = add_block(&store, &page, BlockKind::Paragraph, "borrowing rules");
        let retriever = HybridRetriever::default();
        let scope = RunScope::Workspace;
        let mut recorder = ChangesetRecorder::new();
        let mut ctx = ToolContext {
            store: &store,
            retriever: &retriever,
            scope: &scope,
            recorder: &mut recorder,
            allow_writes: true,
        };
        let args = json!({"query": "borrowing", "limit": 100}).to_string();
        let out = execute_tool(TOOL_SEARCH_WORKSPACE, &args, &mut ctx).unwrap();
        let v: Value = serde_json::from_str(&out.content).unwrap();
        assert!(v["results"].as_array().unwrap().len() <= 20);
        assert!(!out.citations.is_empty());
        assert!(
            out.citations
                .iter()
                .any(|c| c.page_id == page && c.block_id.as_ref() == Some(&block_id))
        );
    }
}
