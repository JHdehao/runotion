//! Agentic 工具执行器：按白名单分发只读/写工具，写操作先记录快照再落库。

use super::schema::{
    BlockDraft, READ_TOOLS, TOOL_APPEND_BLOCKS, TOOL_CREATE_PAGE, TOOL_DELETE_BLOCK,
    TOOL_LIST_PAGES, TOOL_READ_PAGE, TOOL_RENAME_PAGE, TOOL_SEARCH_WORKSPACE, TOOL_UPDATE_BLOCK,
    WRITE_TOOLS, ToolContext, ToolOutput, parse_block_kind,
};
use crate::error::{AgentError, AgentResult};
use crate::retrieval::Citation;
use runotion_core::{
    Block, BlockKind, CoreError, CreatePageInput, Hlc, Id, Page, PageKind, PageStyle, RichText,
    Store, UpdatePagePatch, now_ms,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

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

/// 刷新块的更新时间与 HLC：HLC 基于旧值推进，保证严格大于旧 HLC（远端 LWW 可应用且 UI 时间戳更新）。
fn stamp_block_update(block: &mut Block) {
    let now = now_ms();
    block.updated_at = now;
    block.hlc = match Hlc::from_lex_string(&block.hlc) {
        Some(mut clock) => clock.tick(now).to_lex_string(),
        None => Hlc::new("runotion-agent").to_lex_string(),
    };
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
/// - `update_block`：保留 kind，替换 `content = RichText::from_plain(text)` 并刷新 `updated_at`/HLC，经 `store.upsert_block`；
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
            let (mut anchor, parent_block_id): (Option<Id>, Option<Id>) =
                match args.after_block_id.as_deref() {
                    Some(raw_id) => {
                        let id = Id::from_raw(raw_id);
                        let Some(target) = existing.iter().find(|b| b.id == id) else {
                            return Err(AgentError::Tool(format!(
                                "after_block_id not found in page: {raw_id}"
                            )));
                        };
                        (Some(id), target.parent_block_id.clone())
                    }
                    None => (
                        existing
                            .iter()
                            .rev()
                            .find(|b| b.parent_block_id.is_none())
                            .map(|b| b.id.clone()),
                        None,
                    ),
                };
            let mut drafts: Vec<(BlockKind, RichText)> = Vec::with_capacity(args.blocks.len());
            for draft in &args.blocks {
                drafts.push((parse_block_kind(draft)?, RichText::from_plain(&draft.text)));
            }
            ctx.recorder.touch_page(ctx.store, &page.id)?;
            let mut created_ids: Vec<Id> = Vec::with_capacity(drafts.len());
            for (kind, content) in drafts {
                let created = ctx.store.create_block(
                    &page.id,
                    parent_block_id.clone(),
                    anchor.as_ref(),
                    kind,
                    content,
                )?;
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
            stamp_block_update(&mut block);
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
