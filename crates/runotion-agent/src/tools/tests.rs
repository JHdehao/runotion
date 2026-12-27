#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;
use crate::agent::RunScope;
use crate::error::AgentError;
use crate::retrieval::HybridRetriever;
use crate::undo::{ChangesetRecorder, apply_tx_payload};
use runotion_core::{
    Block, BlockKind, CreatePageInput, Id, PageKind, PageStyle, RichText, SqliteStore, Store,
};
use serde_json::{Value, json};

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
fn update_block_refreshes_updated_at_and_hlc() {
    let store = SqliteStore::open_in_memory("t").unwrap();
    let page = create_page(&store, "P");
    let block_id = add_block(&store, &page, BlockKind::Paragraph, "old");
    // 模拟从远端同步来的旧块：时间戳与 HLC 都远落后于当前
    let mut stale = store.list_blocks(&page).unwrap().remove(0);
    stale.updated_at = 1;
    stale.hlc = "0000000000000001-00000000-old-device".into();
    store.upsert_block(&stale).unwrap();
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
    execute_tool(TOOL_UPDATE_BLOCK, &args, &mut ctx).unwrap();
    let blocks = store.list_blocks(&page).unwrap();
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].content.plain_text(), "new");
    assert!(blocks[0].updated_at > 1);
    assert!(blocks[0].hlc.as_str() > stale.hlc.as_str());
    assert_ne!(blocks[0].hlc, stale.hlc);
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

#[test]
fn append_blocks_after_nested_child_preserves_parent() {
    let store = SqliteStore::open_in_memory("t").unwrap();
    let page = create_page(&store, "P");
    let top = add_block(&store, &page, BlockKind::Paragraph, "top");
    let child = store
        .create_block(
            &page,
            Some(top.clone()),
            None,
            BlockKind::Paragraph,
            RichText::from_plain("child"),
        )
        .unwrap()
        .id;
    store
        .create_block(
            &page,
            Some(top.clone()),
            Some(&child),
            BlockKind::Paragraph,
            RichText::from_plain("child2"),
        )
        .unwrap();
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
        "after_block_id": child.as_str(),
        "blocks": [
            {"kind": "paragraph", "text": "x"},
            {"kind": "paragraph", "text": "y"}
        ]
    })
    .to_string();
    execute_tool(TOOL_APPEND_BLOCKS, &args, &mut ctx).unwrap();
    let blocks = store.list_blocks(&page).unwrap();
    let nested_texts: Vec<String> = blocks
        .iter()
        .filter(|b| b.parent_block_id.as_ref() == Some(&top))
        .map(|b| b.content.plain_text())
        .collect();
    assert_eq!(nested_texts, vec!["child", "x", "y", "child2"]);
}
