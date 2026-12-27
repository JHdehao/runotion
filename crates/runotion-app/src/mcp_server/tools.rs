//! MCP JSON-RPC 分发、内置工具桥接与扩展数据库/反向链接/导出工具

use super::OnWriteCallback;
use runotion_agent::agent::RunScope;
use runotion_agent::retrieval::HybridRetriever;
use runotion_agent::tools::{ToolContext, execute_tool, tool_specs};
use runotion_agent::undo::ChangesetRecorder;
use runotion_core::{
    BlockKind, DbViewConfig, Id, PageKind, PropertyType, PropertyValue, SqliteStore, Store,
    TxSource, render_page_markdown,
};
use serde_json::{Value, json};

pub(super) fn dispatch_rpc(
    req: &Value,
    store: &SqliteStore,
    retriever: &HybridRetriever,
    on_write: Option<&OnWriteCallback>,
) -> (u16, &'static str, String) {
    let id = req.get("id").cloned();
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

    // JSON-RPC 通知（无 id）
    if id.is_none() || method.starts_with("notifications/") {
        return (202, "Accepted", String::new());
    }
    let req_id = id.unwrap_or(Value::Null);

    match method {
        "initialize" => {
            let result = json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {
                    "tools": { "listChanged": false }
                },
                "serverInfo": {
                    "name": "runotion",
                    "version": "0.1.0"
                }
            });
            (200, "OK", json_rpc_ok(req_id, result).to_string())
        }
        "ping" => (200, "OK", json_rpc_ok(req_id, json!({})).to_string()),
        "tools/list" => {
            let mut tools: Vec<Value> = tool_specs(true)
                .into_iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "description": t.description,
                        "inputSchema": t.parameters,
                    })
                })
                .collect();
            tools.extend(extended_mcp_tool_specs());
            (
                200,
                "OK",
                json_rpc_ok(req_id, json!({ "tools": tools })).to_string(),
            )
        }
        "tools/call" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return (
                    200,
                    "OK",
                    json_rpc_error(req_id, -32602, "missing params.name").to_string(),
                );
            };
            let args_val = params.get("arguments").cloned().unwrap_or_else(|| json!({}));

            // 扩展 MCP 工具（数据库查询/行写入、反向链接、单页 Markdown 导出）
            if let Some(ext_res) = execute_extended_mcp_tool(name, &args_val, store, on_write) {
                let result = match ext_res {
                    Ok(text) => json!({
                        "content": [{ "type": "text", "text": text }],
                        "isError": false,
                    }),
                    Err(e) => json!({
                        "content": [{ "type": "text", "text": format!("error: {e}") }],
                        "isError": true,
                    }),
                };
                return (200, "OK", json_rpc_ok(req_id, result).to_string());
            }

            let args_str = args_val.to_string();

            let mut recorder = ChangesetRecorder::default();
            let scope = RunScope::Workspace;
            let mut ctx = ToolContext {
                store,
                retriever,
                scope: &scope,
                recorder: &mut recorder,
                allow_writes: true,
            };

            match execute_tool(name, &args_str, &mut ctx) {
                Ok(out) => {
                    if !recorder.is_empty() {
                        let record_result = (|| -> Result<(), String> {
                            let Some((undo_json, redo_json)) = recorder
                                .build_payloads(store)
                                .map_err(|e| format!("构建撤销事务失败：{e}"))?
                            else {
                                return Ok(());
                            };
                            let summary = format!("MCP 工具：{name}");
                            store
                                .record_tx(
                                    TxSource::AiAgent {
                                        thread_id: Id::new(),
                                        summary: summary.clone(),
                                    },
                                    summary,
                                    undo_json,
                                    redo_json,
                                )
                                .map_err(|e| format!("写入事务日志失败：{e}"))?;
                            Ok(())
                        })();
                        if let Err(e) = record_result {
                            let result = json!({
                                "content": [{
                                    "type": "text",
                                    "text": format!("error: {e}"),
                                }],
                                "isError": true,
                            });
                            return (200, "OK", json_rpc_ok(req_id, result).to_string());
                        }
                        if let Some(cb) = on_write {
                            cb();
                        }
                    }
                    let result = json!({
                        "content": [{
                            "type": "text",
                            "text": out.content,
                        }],
                        "isError": false,
                    });
                    (200, "OK", json_rpc_ok(req_id, result).to_string())
                }
                Err(e) => {
                    let result = json!({
                        "content": [{
                            "type": "text",
                            "text": format!("error: {e}"),
                        }],
                        "isError": true,
                    });
                    (200, "OK", json_rpc_ok(req_id, result).to_string())
                }
            }
        }
        _ => (
            200,
            "OK",
            json_rpc_error(req_id, -32601, &format!("method not found: {method}")).to_string(),
        ),
    }
}

pub(super) fn extended_mcp_tool_specs() -> Vec<Value> {
    vec![
        json!({
            "name": "query_database",
            "description": "Query a Runotion database by database_id with optional quick_search filter; returns properties and computed rows.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "database_id": { "type": "string" },
                    "quick_search": { "type": "string" }
                },
                "required": ["database_id"]
            }
        }),
        json!({
            "name": "upsert_database_row",
            "description": "Create a new row in a Runotion database or update an existing row's property values by property name.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "database_id": { "type": "string" },
                    "row_id": { "type": "string", "description": "Optional existing row page ID to update; omit to create a new row." },
                    "title": { "type": "string" },
                    "values": { "type": "object", "description": "Map of property name -> string/number/bool value." }
                },
                "required": ["database_id"]
            }
        }),
        json!({
            "name": "list_backlinks",
            "description": "Find all workspace pages linking to a target page_id via [[Title]] wikilinks or SubPage blocks.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "page_id": { "type": "string" }
                },
                "required": ["page_id"]
            }
        }),
        json!({
            "name": "export_page_markdown",
            "description": "Render a Runotion page or database as clean standard Markdown.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "page_id": { "type": "string" }
                },
                "required": ["page_id"]
            }
        }),
    ]
}

fn json_val_to_property_value(
    pt: PropertyType,
    v: &Value,
) -> Result<PropertyValue, String> {
    if v.is_null() {
        return Ok(PropertyValue::Empty);
    }
    match pt {
        PropertyType::Number => v
            .as_f64()
            .or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
            .filter(|value| value.is_finite())
            .map(|value| PropertyValue::Number { value })
            .ok_or_else(|| "expected finite number".to_string()),
        PropertyType::Checkbox => match v {
            Value::Bool(value) => Ok(PropertyValue::Checkbox { value: *value }),
            Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
                "true" | "1" | "yes" | "checked" => {
                    Ok(PropertyValue::Checkbox { value: true })
                }
                "false" | "0" | "no" | "unchecked" | "" => {
                    Ok(PropertyValue::Checkbox { value: false })
                }
                _ => Err("expected boolean for Checkbox".to_string()),
            },
            _ => Err("expected boolean for Checkbox".to_string()),
        },
        PropertyType::Status => v
            .as_str()
            .map(|s| PropertyValue::Status {
                value: s.to_string(),
            })
            .ok_or_else(|| "expected string for Status".to_string()),
        PropertyType::Select => v
            .as_str()
            .map(|s| PropertyValue::Select {
                value: s.to_string(),
            })
            .ok_or_else(|| "expected string for Select".to_string()),
        PropertyType::Url => v
            .as_str()
            .map(|s| PropertyValue::Url {
                value: s.to_string(),
            })
            .ok_or_else(|| "expected string for Url".to_string()),
        PropertyType::Email => v
            .as_str()
            .map(|s| PropertyValue::Email {
                value: s.to_string(),
            })
            .ok_or_else(|| "expected string for Email".to_string()),
        PropertyType::Phone => v
            .as_str()
            .map(|s| PropertyValue::Phone {
                value: s.to_string(),
            })
            .ok_or_else(|| "expected string for Phone".to_string()),
        PropertyType::Date => match v {
            Value::String(s) => Ok(PropertyValue::Date {
                start: s.trim().to_string(),
                end: None,
            }),
            Value::Object(map) => {
                let start = map
                    .get("start")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "date object requires string field \"start\"".to_string())?;
                let end = match map.get("end") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(end)) => Some(end.clone()),
                    Some(_) => {
                        return Err("date object field \"end\" must be a string".to_string());
                    }
                };
                Ok(PropertyValue::Date {
                    start: start.trim().to_string(),
                    end,
                })
            }
            _ => Err("expected date string or { \"start\": ..., \"end\": ... }".to_string()),
        },
        PropertyType::MultiSelect => {
            let arr = v
                .as_array()
                .ok_or_else(|| "expected array of strings for MultiSelect".to_string())?;
            let mut values = Vec::with_capacity(arr.len());
            for item in arr {
                let s = item
                    .as_str()
                    .ok_or_else(|| "MultiSelect values must be strings".to_string())?;
                values.push(s.to_string());
            }
            Ok(PropertyValue::MultiSelect { values })
        }
        _ => v
            .as_str()
            .map(|s| PropertyValue::Text {
                value: s.to_string(),
            })
            .ok_or_else(|| "expected string".to_string()),
    }
}

fn execute_extended_mcp_tool(
    name: &str,
    args: &Value,
    store: &SqliteStore,
    on_write: Option<&OnWriteCallback>,
) -> Option<Result<String, String>> {
    match name {
        "query_database" => Some((|| {
            let db_id = args
                .get("database_id")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing database_id".to_string())?;
            let db = store
                .get_page(&Id::from_raw(db_id))
                .map_err(|e| e.to_string())?;
            if db.kind != PageKind::Database {
                return Err("database_id is not a database page".to_string());
            }
            let q = args.get("quick_search").and_then(Value::as_str);
            let qr = store
                .query_database(&Id::from_raw(db_id), &DbViewConfig::default(), q)
                .map_err(|e| e.to_string())?;
            let props: Vec<Value> = qr
                .properties
                .iter()
                .map(|p| json!({ "id": p.id, "name": p.name, "type": format!("{:?}", p.prop_type) }))
                .collect();
            let rows: Vec<Value> = qr
                .rows
                .iter()
                .map(|r| {
                    let mut map = serde_json::Map::new();
                    for p in &qr.properties {
                        let val = if p.prop_type == PropertyType::Title {
                            r.page.title.clone()
                        } else {
                            r.values
                                .get(&p.id)
                                .map(|v| v.display_text())
                                .unwrap_or_default()
                        };
                        map.insert(p.name.clone(), Value::String(val));
                    }
                    json!({ "row_id": r.page.id, "title": r.page.title, "values": map })
                })
                .collect();
            Ok(json!({ "database_id": db_id, "properties": props, "rows": rows }).to_string())
        })()),
        "upsert_database_row" => Some((|| {
            let db_id_raw = args
                .get("database_id")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing database_id".to_string())?;
            let db_id = Id::from_raw(db_id_raw);
            let db_page = store.get_page(&db_id).map_err(|e| e.to_string())?;
            if db_page.kind != PageKind::Database {
                return Err("database_id is not a database page".to_string());
            }
            let props = store
                .list_db_properties(&db_id)
                .map_err(|e| e.to_string())?;
            let mut pairs: Vec<(Id, PropertyValue)> = Vec::new();
            if let Some(values) = args.get("values")
                && !values.is_null()
            {
                let obj = values
                    .as_object()
                    .ok_or_else(|| "values must be an object".to_string())?;
                for (k, v) in obj {
                    let Some(p) = props
                        .iter()
                        .find(|p| p.name.eq_ignore_ascii_case(k))
                    else {
                        return Err(format!("unknown property: {k}"));
                    };
                    if p.prop_type == PropertyType::Title {
                        return Err(format!(
                            "property \"{}\" is the title; use the title field",
                            p.name
                        ));
                    }
                    if p.prop_type.is_computed() {
                        return Err(format!(
                            "property \"{}\" is computed and read-only",
                            p.name
                        ));
                    }
                    let value = json_val_to_property_value(p.prop_type, v)
                        .map_err(|e| format!("property \"{}\": {e}", p.name))?;
                    pairs.push((p.id.clone(), value));
                }
            }
            let requested_row = match args.get("row_id").and_then(Value::as_str) {
                Some(raw) if !raw.trim().is_empty() => {
                    let rid = Id::from_raw(raw);
                    let row_page = store.get_page(&rid).map_err(|e| e.to_string())?;
                    if row_page.kind != PageKind::Row
                        || row_page.parent_id.as_ref() != Some(&db_id)
                    {
                        return Err(
                            "row_id does not belong to database_id (expected a Row page with matching parent)"
                                .to_string(),
                        );
                    }
                    Some(rid)
                }
                _ => None,
            };

            let mut recorder = ChangesetRecorder::default();
            let mut created_page_id: Option<Id> = None;
            type RowUpdateRollback = (Id, Option<String>, Vec<(Id, Option<PropertyValue>)>);
            let mut update_rollback: Option<RowUpdateRollback> = None;
            let row_id = if let Some(rid) = requested_row {
                recorder
                    .touch_page(store, &rid)
                    .map_err(|e| e.to_string())?;
                recorder.note("更新数据库行");
                let original_title = store.get_page(&rid).ok().map(|p| p.title);
                let original_values = store
                    .list_db_rows(&db_id)
                    .ok()
                    .and_then(|rows| rows.into_iter().find(|r| r.page.id == rid))
                    .map(|r| r.values)
                    .unwrap_or_default();
                let mut applied_title = false;
                let mut applied_pairs: Vec<(Id, Option<PropertyValue>)> = Vec::new();
                let mut failure: Option<String> = None;
                if let Some(title) = args.get("title").and_then(Value::as_str) {
                    match store.update_page(
                        &rid,
                        runotion_core::UpdatePagePatch {
                            title: Some(title.to_string()),
                            ..Default::default()
                        },
                    ) {
                        Ok(_) => applied_title = true,
                        Err(e) => failure = Some(format!("更新行标题失败：{e}")),
                    }
                }
                if failure.is_none() {
                    for (pid, pv) in &pairs {
                        match store.set_row_value(&rid, pid, pv) {
                            Ok(()) => applied_pairs
                                .push((pid.clone(), original_values.get(pid).cloned())),
                            Err(e) => {
                                failure = Some(format!("更新属性值失败：{e}"));
                                break;
                            }
                        }
                    }
                }
                if let Some(err) = failure {
                    let rollback_err = rollback_row_update(
                        store,
                        &rid,
                        if applied_title { original_title.clone() } else { None },
                        &applied_pairs,
                    );
                    let suffix = rollback_err
                        .map(|r| format!("；回滚失败：{r}"))
                        .unwrap_or_default();
                    return Err(format!("{err}{suffix}"));
                }
                update_rollback = Some((
                    rid.clone(),
                    if applied_title { original_title } else { None },
                    applied_pairs,
                ));
                rid
            } else {
                let title = args
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or("New Item")
                    .to_string();
                let created = store
                    .create_db_row(&db_id, title, &pairs)
                    .map_err(|e| e.to_string())?;
                let created_id = created.page.id.clone();
                recorder.record_created(&created_id);
                recorder.note("新建数据库行");
                created_page_id = Some(created_id.clone());
                created_id
            };
            let record_result = (|| -> Result<(), String> {
                if let Some((undo_json, redo_json)) = recorder
                    .build_payloads(store)
                    .map_err(|e| format!("构建撤销事务失败：{e}"))?
                {
                    let summary = "MCP 工具：upsert_database_row".to_string();
                    store
                        .record_tx(
                            TxSource::AiAgent {
                                thread_id: Id::new(),
                                summary: summary.clone(),
                            },
                            summary,
                            undo_json,
                            redo_json,
                        )
                        .map_err(|e| format!("写入事务日志失败：{e}"))?;
                }
                Ok(())
            })();
            if let Err(err) = record_result {
                let rollback_note = if let Some(cid) = created_page_id {
                    match store.purge_page(&cid) {
                        Ok(()) => String::new(),
                        Err(e) => format!("（回滚失败：{e}）"),
                    }
                } else if let Some((rid, original_title, applied_pairs)) = update_rollback {
                    rollback_row_update(store, &rid, original_title, &applied_pairs)
                        .map(|e| format!("（回滚失败：{e}）"))
                        .unwrap_or_default()
                } else {
                    String::new()
                };
                return Err(format!("{err}{rollback_note}"));
            }
            if let Some(cb) = on_write {
                cb();
            }
            Ok(json!({ "ok": true, "database_id": db_id, "row_id": row_id }).to_string())
        })()),
        "list_backlinks" => Some((|| {
            let pid_raw = args
                .get("page_id")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing page_id".to_string())?;
            let target_id = Id::from_raw(pid_raw);
            let target_page = store.get_page(&target_id).map_err(|e| e.to_string())?;
            let target_lower = target_page.title.trim().to_lowercase();
            let mut hits = Vec::new();
            for p in store.list_all_active_pages().map_err(|e| e.to_string())? {
                if p.id == target_id || p.kind == PageKind::Row {
                    continue;
                }
                let blocks = store.list_blocks(&p.id).unwrap_or_default();
                for b in &blocks {
                    let is_sub = matches!(
                        &b.kind,
                        BlockKind::SubPage { target_page_id } if target_page_id == &target_id
                    );
                    let plain = b.content.plain_text();
                    let is_wiki = !target_lower.is_empty()
                        && crate::state::wikilinks::extract_wikilink_titles(&plain)
                            .iter()
                            .any(|t| t.to_lowercase() == target_lower);
                    if is_sub || is_wiki {
                        hits.push(json!({
                            "source_page_id": p.id,
                            "source_title": p.title,
                            "snippet": plain,
                        }));
                        break;
                    }
                }
            }
            Ok(json!({ "page_id": target_id, "backlinks": hits }).to_string())
        })()),
        "export_page_markdown" => Some((|| {
            let pid_raw = args
                .get("page_id")
                .and_then(Value::as_str)
                .ok_or_else(|| "missing page_id".to_string())?;
            let page = store
                .get_page(&Id::from_raw(pid_raw))
                .map_err(|e| e.to_string())?;
            render_page_markdown(store, &page).map_err(|e| e.to_string())
        })()),
        _ => None,
    }
}

/// 回滚 upsert_database_row 更新分支已应用的标题/属性写入，返回首个回滚错误
fn rollback_row_update(
    store: &SqliteStore,
    row_id: &Id,
    original_title: Option<String>,
    applied_pairs: &[(Id, Option<PropertyValue>)],
) -> Option<String> {
    let mut first_err: Option<String> = None;
    for (pid, old) in applied_pairs.iter().rev() {
        let restore = old.clone().unwrap_or(PropertyValue::Empty);
        if let Err(e) = store.set_row_value(row_id, pid, &restore)
            && first_err.is_none()
        {
            first_err = Some(e.to_string());
        }
    }
    if let Some(title) = original_title
        && let Err(e) = store.update_page(
            row_id,
            runotion_core::UpdatePagePatch {
                title: Some(title),
                ..Default::default()
            },
        )
        && first_err.is_none()
    {
        first_err = Some(e.to_string());
    }
    first_err
}

pub(super) fn json_rpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    })
}

pub(super) fn json_rpc_error(id: Value, code: i32, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message,
        }
    })
}
