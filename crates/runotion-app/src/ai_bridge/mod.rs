//! UI ↔ `runotion-agent` 桥：后台线程运行 `AgentEngine`，AG-UI 事件经 `AppHandle::update`
//! 逐条回灌到 UI 线程的归约器 `AppState::apply_ai_event`，实现真流式打字、工具轨迹、Citations 与
//! AI 改库后的视图刷新。无 `AppHandle`（无头测试 / 截图场景）时同步执行，走同一条归约链路。

use crate::state::{AiChatMessage, AiScope, AppState};
use rune::AppHandle;
use runotion_agent::agent::RunMode;
use runotion_agent::llm::ScriptedLlm;
use runotion_agent::{
    AgUiEvent, AgentEngine, CUSTOM_CHANGESET, CUSTOM_CITATIONS, CancelToken, ChangesetNotice,
    ChatMessage, ChatRole, Citation, HybridRetriever, ModelRoute, RunInput, RunOutcome, RunScope,
    StreamDelta,
};
use runotion_core::{
    AiMessageRecord, AiThread, Id, PropertyValue, SqliteStore, Store, now_ms,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const PREF_AI_ROUTE: &str = "ai.route";
pub const PREF_AI_ALLOW_WRITES: &str = "ai.allow_writes";

/// 持久化到 `ai_messages.meta_json` 的扩展字段（工具轨迹 + Citations 溯源）
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PersistedMessageMeta {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_steps: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub citations: Vec<(Id, String)>,
}

type UiJob = Box<dyn FnOnce(&mut AppState) + Send>;
type UiDispatch = Arc<dyn Fn(UiJob) + Send + Sync>;

/// 运行目标：侧栏/全屏对话的某条助手消息、正文 Inline AI 草稿，或数据库 AI Autofill 单元格
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunTarget {
    Chat {
        msg_idx: usize,
    },
    Inline,
    Autofill {
        database_id: Id,
        row_id: Id,
        property_id: Id,
    },
}

pub struct ActiveRun {
    pub seq: u64,
    pub cancel: CancelToken,
    pub target: RunTarget,
    got_text: bool,
    autofill_buf: String,
    /// (tool_call_id, tool_steps 下标, 工具名)
    tools: Vec<(String, usize, String)>,
}

pub struct AiRuntime {
    pub engine: Arc<AgentEngine>,
    pub route: ModelRoute,
    /// 界面按钮/标签展示的精简重点模型名（防止小窗口溢出）
    pub route_label: String,
    /// 完整模型路由描述（供悬停提示与设置页展示）
    pub route_full_label: String,
    pub thread_id: Id,
    /// 发给模型的对话历史（含工具调用与结果）
    pub history: Vec<ChatMessage>,
    /// Agentic 自主写库开关
    pub allow_writes: bool,
    /// 当前路由的 API Key 是否已安全存入系统钥匙串（而非明文落盘 SQLite）
    pub api_key_in_keychain: bool,
    /// 离线回放模式（测试/截图场景保持离线，不发起网络请求）
    pub offline_demo: bool,
    pub active: Option<ActiveRun>,
    dispatch: Option<UiDispatch>,
    next_seq: u64,
}

const THINKING_PLACEHOLDER: &str = "✦ 正在思考…";

fn has_env_route_override() -> bool {
    [
        "RUNOTION_LLM_PROVIDER",
        "RUNOTION_LLM_BASE_URL",
        "RUNOTION_LLM_MODEL",
        "RUNOTION_LLM_API_KEY",
    ]
    .iter()
    .any(|k| std::env::var(k).ok().is_some_and(|v| !v.trim().is_empty()))
}

mod model_label;
pub use model_label::compact_model_name;

impl AiRuntime {
    fn with_engine(engine: AgentEngine, offline_demo: bool) -> Self {
        let route = engine.route.clone();
        Self {
            route_label: compact_model_name(&route),
            route_full_label: format!("{} · {}", route.label, route.model),
            route,
            engine: Arc::new(engine),
            thread_id: Id::new(),
            history: Vec::new(),
            allow_writes: true,
            api_key_in_keychain: false,
            offline_demo,
            active: None,
            dispatch: None,
            next_seq: 0,
        }
    }

    /// 生产：优先环境变量覆盖，否则读取 SQLite `app_prefs` + 系统钥匙串，缺省连接本地 OpenAI 兼容端点
    pub fn from_store_and_env(store: &SqliteStore) -> Self {
        let (route, key_in_kc) = if has_env_route_override() {
            (ModelRoute::from_env().unwrap_or_default(), false)
        } else {
            crate::state::keychain::load_route_with_keychain(store)
                .filter(|(r, _)| r.validate().is_ok())
                .unwrap_or_else(|| (ModelRoute::default(), false))
        };
        let allow_writes = store
            .get_pref(PREF_AI_ALLOW_WRITES)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<bool>(&raw).ok())
            .unwrap_or(true);
        let mut rt = Self::with_engine(AgentEngine::new(route), false);
        rt.allow_writes = allow_writes;
        rt.api_key_in_keychain = key_in_kc;
        rt
    }

    /// 离线回放引擎（测试与截图场景）：预置流式增量，仍经过完整 AG-UI 事件链路
    pub fn offline_demo() -> Self {
        let reply = [
            "基于当前页上下文整理的要点：\n",
            "1. 明确核心目标与边界，聚焦最关键的个人知识沉淀；\n",
            "2. 拆解为可执行待办，并用内置 AI 持续复盘迭代。",
        ];
        let round: Vec<StreamDelta> = std::iter::once(StreamDelta::Reasoning("梳理上下文".into()))
            .chain(reply.iter().map(|t| StreamDelta::Text((*t).to_string())))
            .chain(std::iter::once(StreamDelta::Finish {
                reason: "stop".into(),
            }))
            .collect();
        let llm = Arc::new(ScriptedLlm::new(vec![round; 64]));
        let route = ModelRoute {
            label: "离线演示".into(),
            ..Default::default()
        };
        let mut rt = Self::with_engine(
            AgentEngine::with_parts(llm, Arc::new(HybridRetriever::default()), route),
            true,
        );
        rt.route_label = "离线演示".into();
        rt.route_full_label = "离线演示引擎".into();
        rt
    }

    /// 离线带工具轨迹演示引擎（供全屏 AI Home 截图与测试验证工具折叠与 Citations）
    pub fn offline_tool_demo() -> Self {
        let rounds = vec![
            vec![
                StreamDelta::ToolCallStart {
                    index: 0,
                    id: "demo-c1".into(),
                    name: "search_workspace".into(),
                },
                StreamDelta::ToolCallArgs {
                    index: 0,
                    delta: r#"{"query":"Runotion"}"#.into(),
                },
                StreamDelta::Finish {
                    reason: "tool_calls".into(),
                },
            ],
            vec![
                StreamDelta::Text(
                    "已检索全库并整理当前核心结论：\n1. Runotion 采用本地 SQLite WAL + FTS5 离线优先架构；\n2. 内置 AG-UI 引擎支持流式问答、Citations 溯源与 ⌘Z 原子撤销。".into(),
                ),
                StreamDelta::Finish {
                    reason: "stop".into(),
                },
            ],
        ];
        let llm = Arc::new(ScriptedLlm::new(rounds));
        let route = ModelRoute {
            label: "Local LLM".into(),
            ..Default::default()
        };
        Self::with_engine(
            AgentEngine::with_parts(llm, Arc::new(HybridRetriever::default()), route),
            true,
        )
    }

    /// 测试专用：注入自定义脚本化 LLM
    #[cfg(test)]
    pub fn from_scripted_rounds(rounds: Vec<Vec<StreamDelta>>) -> Self {
        let llm = Arc::new(ScriptedLlm::new(rounds));
        Self::with_engine(
            AgentEngine::with_parts(
                llm,
                Arc::new(HybridRetriever::default()),
                ModelRoute::default(),
            ),
            true,
        )
    }

    /// 应用新的模型路由与写库开关（热生效）
    pub fn apply_route(&mut self, route: ModelRoute, allow_writes: bool) {
        self.route_label = compact_model_name(&route);
        self.route_full_label = format!("{} · {}", route.label, route.model);
        self.allow_writes = allow_writes;
        self.route = route.clone();
        if !self.offline_demo {
            self.engine = Arc::new(AgentEngine::new(route));
        }
    }

    /// 桌面/移动端启动时注入，之后 AI 运行转入后台线程
    pub fn attach_handle(&mut self, handle: AppHandle<AppState>) {
        self.dispatch = Some(Arc::new(move |job: UiJob| {
            handle.update(move |s: &mut AppState, _tx| job(s));
        }));
    }

    /// 若已 attach `AppHandle` 则派发到 UI 线程并返回 `true`；无头测试返回 `false`
    pub fn dispatch_ui(&self, job: Box<dyn FnOnce(&mut AppState) + Send>) -> bool {
        match &self.dispatch {
            Some(dispatch) => {
                dispatch(job);
                true
            }
            None => false,
        }
    }

    /// 获取可克隆的 UI 派发器（供后台异步任务回灌状态）
    #[allow(clippy::type_complexity)]
    pub fn ui_dispatcher(
        &self,
    ) -> Option<Arc<dyn Fn(Box<dyn FnOnce(&mut AppState) + Send>) + Send + Sync>> {
        self.dispatch.clone()
    }

    pub fn is_running(&self) -> bool {
        self.active.is_some()
    }

    pub fn is_chat_running(&self) -> bool {
        matches!(
            self.active.as_ref().map(|r| &r.target),
            Some(RunTarget::Chat { .. })
        )
    }
}

fn tool_running_label(name: &str) -> String {
    let label = match name {
        "search_workspace" => "检索工作区",
        "list_pages" => "列出页面",
        "read_page" => "读取页面",
        "append_blocks" => "写入新块",
        "update_block" => "改写块",
        "delete_block" => "删除块",
        "create_page" => "新建页面",
        "rename_page" => "重命名页面",
        other => other,
    };
    format!("{label}…")
}

fn tool_done_label(name: &str, content: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(content).unwrap_or_default();
    if v.get("ok").and_then(|o| o.as_bool()) == Some(false) {
        let err = v.get("error").and_then(|e| e.as_str()).unwrap_or("失败");
        return format!("✗ {name}：{err}");
    }
    let count = |key: &str| v.get(key).and_then(|a| a.as_array()).map_or(0, Vec::len);
    match name {
        "search_workspace" => format!("检索工作区 → {} 条命中", count("results")),
        "list_pages" => format!("列出页面 → {} 个", count("pages")),
        "read_page" => format!(
            "读取《{}》",
            v.get("title").and_then(|t| t.as_str()).unwrap_or("页面")
        ),
        "append_blocks" => format!("写入 {} 个新块 ✓", count("created_block_ids")),
        "update_block" => "改写块 ✓".to_string(),
        "delete_block" => "删除块 ✓".to_string(),
        "create_page" => "新建页面 ✓".to_string(),
        "rename_page" => "重命名页面 ✓".to_string(),
        other => format!("{other} ✓"),
    }
}

fn make_thread_title(prompt: &str) -> String {
    let trimmed = prompt.trim().replace('\n', " ");
    if trimmed.chars().count() <= 24 {
        trimmed
    } else {
        let mut out: String = trimmed.chars().take(24).collect();
        out.push('…');
        out
    }
}

fn scope_to_json(scope: &AiScope) -> String {
    match scope {
        AiScope::CurrentPage => r#"{"kind":"current_page"}"#.to_string(),
        AiScope::AllWorkspace => r#"{"kind":"workspace"}"#.to_string(),
    }
}

impl AppState {
    pub fn reload_ai_threads(&mut self) {
        self.ai_threads = self.store.list_ai_threads(30).unwrap_or_default();
    }

    /// 开启全新 AI 对话（尚未发送前不写入数据库）
    pub fn start_new_ai_thread(&mut self) {
        self.stop_ai();
        self.ai.active = None;
        self.ai.thread_id = Id::new();
        self.ai.history.clear();
        self.ai_messages = vec![Self::welcome_ai_message()];
        self.ai_thread_persisted = false;
        self.ai_threads_drawer_open = false;
    }

    /// 切换到已持久化的历史 AI 会话，并恢复多轮模型上下文
    pub fn select_ai_thread(&mut self, thread_id: &Id) {
        self.stop_ai();
        self.ai.active = None;
        self.ai.thread_id = thread_id.clone();
        self.ai.history.clear();
        self.ai_messages.clear();

        let records = self.store.list_ai_messages(thread_id).unwrap_or_default();
        if records.is_empty() {
            self.ai_messages.push(Self::welcome_ai_message());
        } else {
            for rec in records {
                let meta: PersistedMessageMeta =
                    serde_json::from_str(&rec.meta_json).unwrap_or_default();
                let role: &'static str = if rec.role == "user" {
                    "user"
                } else {
                    "assistant"
                };
                if role == "user" {
                    self.ai.history.push(ChatMessage::user(&rec.content));
                } else {
                    self.ai
                        .history
                        .push(ChatMessage::assistant(&rec.content, Vec::new()));
                }
                self.ai_messages.push(AiChatMessage {
                    role,
                    text: rec.content,
                    tool_steps: meta.tool_steps,
                    tools_expanded: false,
                    citation_page_ids: meta.citations,
                    streaming: false,
                });
            }
        }
        self.ai_thread_persisted = true;
        self.ai_threads_drawer_open = false;
    }

    /// 删除指定 AI 会话（级联删除消息）
    pub fn delete_ai_thread(&mut self, thread_id: &Id) {
        let deleting_active = &self.ai.thread_id == thread_id;
        let _ = self.store.delete_ai_thread(thread_id);
        self.reload_ai_threads();
        if deleting_active {
            self.start_new_ai_thread();
        }
    }

    pub fn toggle_ai_message_tools(&mut self, msg_idx: usize) {
        if let Some(m) = self.ai_messages.get_mut(msg_idx) {
            m.tools_expanded = !m.tools_expanded;
        }
    }

    fn ai_scope_for_run(&self) -> RunScope {
        match (&self.ai_scope, &self.active_page_id) {
            (AiScope::CurrentPage, Some(pid)) => RunScope::CurrentPage(pid.clone()),
            _ => RunScope::Workspace,
        }
    }

    /// 右侧 / 全屏 AI 助手发消息：真流式 + Agentic 工具自主操控 + SQLite 会话持久化 + 文件附件注入
    pub fn send_ai_chat(&mut self, quick_prompt: Option<&str>) {
        let text = quick_prompt
            .map(str::to_string)
            .unwrap_or_else(|| self.ai_input.text.clone());
        let q_raw = text.trim().to_string();
        let attachments = std::mem::take(&mut self.ai_attachments);
        if q_raw.is_empty() && attachments.is_empty() {
            return;
        }

        // 组装展示给用户的消息与带附件正文的模型输入
        let display_q = if attachments.is_empty() {
            q_raw.clone()
        } else {
            let names: Vec<String> = attachments
                .iter()
                .map(|a| format!("[附件: {}]", a.name))
                .collect();
            if q_raw.is_empty() {
                names.join(" ")
            } else {
                format!("{}\n{}", names.join(" "), q_raw)
            }
        };

        let mut model_q = if q_raw.is_empty() {
            "请阅读并总结以下附加文件内容。".to_string()
        } else {
            q_raw
        };
        if !attachments.is_empty() {
            model_q.push_str("\n\n《用户上传附件》\n");
            for a in &attachments {
                model_q.push_str(&format!("\n--- 文件：{}（{} 字节）---\n", a.name, a.size_bytes));
                if let Some(body) = &a.content_preview {
                    model_q.push_str(body);
                    model_q.push('\n');
                } else {
                    model_q.push_str("（二进制或非纯文本文件，已记录路径与元信息）\n");
                }
            }
        }

        let was_focused = self.ai_input.focused;
        self.ai_input = rune::TextEdit::new("");
        self.ai_input.focused = was_focused;
        self.ai_threads_drawer_open = false;
        // 写库前先落盘编辑缓冲，确保 AI 读到最新正文
        self.flush_edits_to_store();

        let ts = now_ms();
        if !self.ai_thread_persisted {
            let thread = AiThread {
                id: self.ai.thread_id.clone(),
                title: make_thread_title(&display_q),
                scope_json: scope_to_json(&self.ai_scope),
                created_at: ts,
                updated_at: ts,
            };
            if self.store.upsert_ai_thread(&thread).is_ok() {
                self.ai_thread_persisted = true;
            }
        }
        let _ = self.store.append_ai_message(&AiMessageRecord {
            id: Id::new(),
            thread_id: self.ai.thread_id.clone(),
            role: "user".to_string(),
            content: display_q.clone(),
            meta_json: "{}".to_string(),
            tx_id: None,
            created_at: ts,
        });
        self.reload_ai_threads();

        self.ai_messages.push(AiChatMessage {
            role: "user",
            text: display_q,
            tool_steps: Vec::new(),
            tools_expanded: false,
            citation_page_ids: Vec::new(),
            streaming: false,
        });
        self.ai_messages.push(AiChatMessage {
            role: "assistant",
            text: THINKING_PLACEHOLDER.to_string(),
            tool_steps: Vec::new(),
            tools_expanded: true,
            citation_page_ids: Vec::new(),
            streaming: true,
        });
        let msg_idx = self.ai_messages.len() - 1;
        let input = RunInput {
            thread_id: self.ai.thread_id.clone(),
            history: self.ai.history.clone(),
            user_text: model_q,
            scope: self.ai_scope_for_run(),
            mode: RunMode::Chat,
            allow_writes: self.ai.allow_writes,
        };
        self.start_ai_run(RunTarget::Chat { msg_idx }, input);
    }

    /// 正文 Inline AI：流式生成紫光 Diff 草稿（不写库，采纳后才落事务）
    pub fn trigger_inline_ai_preview(&mut self, preset_instruction: Option<&str>) {
        let instruction = preset_instruction
            .map(str::to_string)
            .or_else(|| self.inline_ai.as_ref().map(|a| a.prompt.text.clone()))
            .unwrap_or_default();
        let instruction = instruction.trim().to_string();
        let Some(anchor_id) = self.inline_ai.as_ref().map(|a| a.anchor_block_id.clone()) else {
            return;
        };
        if instruction.is_empty() {
            return;
        }
        self.flush_edits_to_store();
        let anchor_text = self
            .active_blocks
            .iter()
            .find(|b| b.id == anchor_id)
            .map(|b| b.content.plain_text())
            .unwrap_or_default();
        let user_text = if anchor_text.trim().is_empty() {
            instruction
        } else {
            format!("{instruction}\n\n【当前块原文】\n{anchor_text}")
        };
        if let Some(ai) = &mut self.inline_ai {
            ai.draft_preview = Some(String::new());
            ai.generating = true;
        }
        let input = RunInput {
            thread_id: Id::new(),
            history: Vec::new(),
            user_text,
            scope: self.ai_scope_for_run(),
            mode: RunMode::InlineDraft,
            allow_writes: false,
        };
        self.start_ai_run(RunTarget::Inline, input);
    }

    /// 数据库 AI Autofill：按该列 AI 提示词与当前行上下文自动生成单元格值
    pub fn trigger_ai_autofill_cell(&mut self, database_id: &Id, row_id: &Id, property_id: &Id) {
        self.flush_peek_edits();
        let props = self.store.list_db_properties(database_id).unwrap_or_default();
        let Some(prop) = props.iter().find(|p| &p.id == property_id) else {
            return;
        };
        let prompt = prop
            .ai_autofill
            .as_ref()
            .map(|a| a.prompt.clone())
            .unwrap_or_else(|| format!("请为「{}」列生成简洁的一句话内容", prop.name));

        let row_title = self
            .store
            .get_page(row_id)
            .map(|p| p.title)
            .unwrap_or_default();
        let row_body: String = self
            .store
            .list_blocks(row_id)
            .unwrap_or_default()
            .into_iter()
            .map(|b| b.content.plain_text())
            .filter(|s| !s.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n");

        let user_text = format!(
            "你是数据库 AI Autofill 助手。只输出最终填入「{}」单元格的一句精炼文本（不超过 40 字，不要加前缀或引号）。\n要求：{prompt}\n记录标题：{row_title}\n记录正文：{row_body}",
            prop.name
        );
        self.status_toast = Some(format!("✦ 正在 AI 自动填充「{}」…", prop.name));
        let input = RunInput {
            thread_id: Id::new(),
            history: Vec::new(),
            user_text,
            scope: RunScope::CurrentPage(row_id.clone()),
            mode: RunMode::InlineDraft,
            allow_writes: false,
        };
        self.start_ai_run(
            RunTarget::Autofill {
                database_id: database_id.clone(),
                row_id: row_id.clone(),
                property_id: property_id.clone(),
            },
            input,
        );
    }

    /// 数据库整列 AI Autofill：为当前列首个空缺单元格（或第一行）触发 AI 填充
    pub fn trigger_ai_autofill_column(&mut self, database_id: &Id, property_id: &Id) {
        let rows = self.store.list_db_rows(database_id).unwrap_or_default();
        let target_row = rows
            .iter()
            .find(|r| {
                r.values
                    .get(property_id)
                    .is_none_or(PropertyValue::is_empty)
            })
            .or_else(|| rows.first());
        if let Some(row) = target_row {
            let rid = row.page.id.clone();
            self.trigger_ai_autofill_cell(database_id, &rid, property_id);
        }
    }

    /// 「停止生成」
    pub fn stop_ai(&mut self) {
        if let Some(run) = &self.ai.active {
            run.cancel.cancel();
        }
    }

    fn start_ai_run(&mut self, target: RunTarget, input: RunInput) {
        self.stop_ai();
        // 若上一次运行仍在进行，先完整收尾其 UI 状态（streaming/generating/Toast/持久化），
        // 避免直接覆盖 active 导致旧运行的事件被 seq 过滤后界面永远停在生成中
        if let Some(prev_seq) = self.ai.active.as_ref().map(|r| r.seq) {
            self.finish_ai_run(
                prev_seq,
                Err("已被新的 AI 请求中断 / superseded by a new AI request".to_string()),
            );
        }
        self.ai.next_seq += 1;
        let seq = self.ai.next_seq;
        let cancel = CancelToken::new();
        self.ai.active = Some(ActiveRun {
            seq,
            cancel: cancel.clone(),
            target,
            got_text: false,
            autofill_buf: String::new(),
            tools: Vec::new(),
        });
        let engine = Arc::clone(&self.ai.engine);
        let store = Arc::clone(&self.store);

        if let Some(dispatch) = self.ai.dispatch.clone() {
            let spawned = rune::task::spawn("runotion-ai", move || {
                let ev_dispatch = Arc::clone(&dispatch);
                let result = engine.run(store.as_ref(), input, &cancel, &mut |ev| {
                    ev_dispatch(Box::new(move |s: &mut AppState| s.apply_ai_event(seq, ev)));
                });
                let result = result.map_err(|e| e.to_string());
                dispatch(Box::new(move |s: &mut AppState| {
                    s.finish_ai_run(seq, result)
                }));
            });
            if let Err(e) = spawned {
                self.finish_ai_run(seq, Err(format!("无法启动 AI 线程：{e}")));
            }
        } else {
            let mut events = Vec::new();
            let result = engine.run(store.as_ref(), input, &cancel, &mut |ev| events.push(ev));
            for ev in events {
                self.apply_ai_event(seq, ev);
            }
            self.finish_ai_run(seq, result.map_err(|e| e.to_string()));
        }
    }

    /// AG-UI 事件归约器（UI 线程）
    pub fn apply_ai_event(&mut self, seq: u64, ev: AgUiEvent) {
        use ag_ui_core_event::*;
        let mut refresh = false;
        {
            let Some(run) = self.ai.active.as_mut().filter(|r| r.seq == seq) else {
                return;
            };
            let is_autofill = matches!(run.target, RunTarget::Autofill { .. });
            let msg = match &run.target {
                RunTarget::Chat { msg_idx } => self.ai_messages.get_mut(*msg_idx),
                RunTarget::Inline | RunTarget::Autofill { .. } => None,
            };
            match ev {
                Event::TextMessageContent(e) => {
                    if let Some(m) = msg {
                        if !run.got_text {
                            m.text.clear();
                        }
                        m.text.push_str(&e.delta);
                    } else if is_autofill {
                        run.autofill_buf.push_str(&e.delta);
                    } else if let Some(ai) = &mut self.inline_ai {
                        ai.draft_preview
                            .get_or_insert_with(String::new)
                            .push_str(&e.delta);
                    }
                    run.got_text = true;
                }
                Event::ToolCallStart(e) => {
                    if let Some(m) = msg {
                        m.tool_steps.push(tool_running_label(&e.tool_call_name));
                        m.tools_expanded = true;
                        run.tools.push((
                            e.tool_call_id.to_string(),
                            m.tool_steps.len() - 1,
                            e.tool_call_name,
                        ));
                    }
                }
                Event::ToolCallResult(e) => {
                    let id = e.tool_call_id.to_string();
                    if let (Some(m), Some((_, idx, name))) =
                        (msg, run.tools.iter().find(|t| t.0 == id))
                        && let Some(slot) = m.tool_steps.get_mut(*idx)
                    {
                        *slot = tool_done_label(name, &e.content);
                    }
                }
                Event::Custom(c) if c.name == CUSTOM_CITATIONS => {
                    if let Some(m) = msg {
                        let items: Vec<Citation> = c
                            .value
                            .get("items")
                            .cloned()
                            .and_then(|v| serde_json::from_value(v).ok())
                            .unwrap_or_default();
                        m.citation_page_ids.clear();
                        for it in items {
                            if !m.citation_page_ids.iter().any(|(id, _)| id == &it.page_id) {
                                m.citation_page_ids.push((it.page_id, it.title));
                            }
                        }
                    }
                }
                Event::Custom(c) if c.name == CUSTOM_CHANGESET => {
                    if let Ok(n) = serde_json::from_value::<ChangesetNotice>(c.value) {
                        self.status_toast = Some(format!("{}（⌘Z 一键撤销）", n.summary));
                    }
                    refresh = true;
                }
                Event::RunError(e) => {
                    let cancelled = e.code.as_deref() == Some("cancelled");
                    if let Some(m) = msg {
                        if !run.got_text {
                            m.text.clear();
                        }
                        if cancelled {
                            m.text.push_str(if m.text.is_empty() {
                                "（已停止生成）"
                            } else {
                                "\n（已停止生成）"
                            });
                        } else {
                            if !m.text.is_empty() {
                                m.text.push_str("\n\n");
                            }
                            m.text
                                .push_str(&format!("⚠ AI 引擎暂不可用：{}", e.message));
                        }
                        m.streaming = false;
                    } else {
                        if let Some(ai) = &mut self.inline_ai {
                            ai.generating = false;
                            if ai.draft_preview.as_deref().is_some_and(str::is_empty) {
                                ai.draft_preview = None;
                            }
                        }
                        if !cancelled {
                            self.status_toast = Some(format!("AI 生成失败：{}", e.message));
                        }
                    }
                }
                Event::RunFinished(_) => {
                    if let Some(m) = msg {
                        m.streaming = false;
                    } else if let Some(ai) = &mut self.inline_ai {
                        ai.generating = false;
                    }
                }
                _ => {}
            }
        }
        if refresh {
            // AI 已改库：不回写旧编辑缓冲，直接从存储刷新
            self.refresh_from_store();
        }
    }

    /// 运行结束（后台线程最后一条回灌）
    pub fn finish_ai_run(&mut self, seq: u64, result: Result<RunOutcome, String>) {
        let Some(run) = self.ai.active.take_if(|r| r.seq == seq) else {
            return;
        };
        match run.target {
            RunTarget::Chat { msg_idx } => {
                let mut assistant_history_text: Option<String> = None;
                if let Some(m) = self.ai_messages.get_mut(msg_idx) {
                    m.streaming = false;
                    match &result {
                        Ok(_) => {
                            if m.text == THINKING_PLACEHOLDER {
                                m.text = "（无回复）".to_string();
                            }
                        }
                        Err(e) => {
                            let err = e.trim();
                            if m.text == THINKING_PLACEHOLDER || m.text.trim().is_empty() {
                                m.text = format!("⚠ AI 运行失败：{err}");
                            } else if !m.text.contains(err) {
                                m.text.push_str(&format!("\n\n⚠ AI 运行失败：{err}"));
                            }
                        }
                    }
                    if m.text.trim().is_empty() {
                        m.text = "（无回复）".to_string();
                    }
                    // 执行完毕后如无工具失败则默认折叠轨迹，保持 Notion 极简密度
                    let has_err = m.tool_steps.iter().any(|s| s.starts_with('✗'));
                    if !has_err && !m.tool_steps.is_empty() {
                        m.tools_expanded = false;
                    }
                    let meta = PersistedMessageMeta {
                        tool_steps: m.tool_steps.clone(),
                        citations: m.citation_page_ids.clone(),
                    };
                    let meta_json = serde_json::to_string(&meta).unwrap_or_else(|_| "{}".into());
                    let _ = self.store.append_ai_message(&AiMessageRecord {
                        id: Id::new(),
                        thread_id: self.ai.thread_id.clone(),
                        role: "assistant".to_string(),
                        content: m.text.clone(),
                        meta_json,
                        tx_id: None,
                        created_at: now_ms(),
                    });
                    assistant_history_text = Some(m.text.clone());
                }
                match result {
                    Ok(outcome) => self.ai.history.extend(outcome.new_messages),
                    Err(_) => {
                        // 取消/失败路径 outcome.new_messages 会被丢弃：
                        // 手动补回本轮用户消息与助手（部分/错误）文本，保持活跃历史与 SQLite 会话一致
                        let user_display = self
                            .ai_messages
                            .get(..msg_idx)
                            .and_then(|msgs| msgs.iter().rev().find(|m| m.role == "user"))
                            .map(|m| m.text.clone());
                        if let Some(user_text) = user_display
                            && self
                                .ai
                                .history
                                .last()
                                .is_none_or(|h| {
                                    h.role != ChatRole::User || h.content != user_text
                                })
                        {
                            self.ai.history.push(ChatMessage::user(user_text));
                        }
                        if let Some(text) = assistant_history_text
                            && !text.trim().is_empty()
                            && text != THINKING_PLACEHOLDER
                        {
                            self.ai
                                .history
                                .push(ChatMessage::assistant(text, Vec::new()));
                        }
                    }
                }
                self.reload_ai_threads();
            }
            RunTarget::Inline => {
                if let Some(ai) = &mut self.inline_ai {
                    ai.generating = false;
                    if ai.draft_preview.as_deref().is_some_and(str::is_empty) {
                        ai.draft_preview = None;
                    }
                }
            }
            RunTarget::Autofill {
                database_id,
                row_id,
                property_id,
            } => {
                let first_line = run
                    .autofill_buf
                    .lines()
                    .map(str::trim)
                    .find(|l| !l.is_empty())
                    .unwrap_or("")
                    .to_string();
                match result {
                    Err(e) => {
                        // 失败/取消路径即使收到部分流式文本也不落盘，保留错误提示
                        self.status_toast = Some(format!("AI 自动填充失败：{e}"));
                    }
                    Ok(_) if first_line.is_empty() => {
                        self.status_toast = Some("AI 自动填充未返回有效内容".to_string());
                    }
                    Ok(_) => {
                        let val = PropertyValue::Text {
                            value: first_line.clone(),
                        };
                        match self.store.set_row_value(&row_id, &property_id, &val) {
                            Ok(()) => {
                                if let Some(peek) = &mut self.row_peek
                                    && peek.row_id == row_id
                                {
                                    peek.prop_edits.insert(
                                        property_id.clone(),
                                        rune::TextEdit::new(&first_line),
                                    );
                                    peek.prop_baselines
                                        .insert(property_id.clone(), first_line.clone());
                                }
                                self.refresh_row_peek_values();
                                if self.active_page_id.as_ref() == Some(&database_id) {
                                    self.reload_active_database();
                                }
                                self.rebuild_inline_db_cache();
                                self.status_toast =
                                    Some("✦ AI 自动填充已完成".to_string());
                            }
                            Err(e) => {
                                self.status_toast =
                                    Some(format!("AI 自动填充保存失败：{e}"));
                            }
                        }
                    }
                }
            }
        }
    }
}

/// `ag_ui_core::event` 经 agent 重导出路径的别名，避免 app 直接依赖 ag-ui-core
mod ag_ui_core_event {
    pub use runotion_agent::events::AgUiEventKind as Event;
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use runotion_core::Store;

    #[test]
    fn offline_chat_streams_into_message_and_history() {
        let mut st = AppState::new_in_memory().unwrap();
        let before = st.ai_messages.len();
        st.send_ai_chat(Some("总结当前页"));
        assert_eq!(st.ai_messages.len(), before + 2);
        let reply = st.ai_messages.last().unwrap();
        assert!(reply.text.starts_with("基于当前页上下文"));
        assert!(!reply.streaming);
        assert!(!st.ai.is_running());
        // user + assistant 回写进模型历史
        assert_eq!(st.ai.history.len(), 2);
    }

    #[test]
    fn inline_draft_streams_then_accepts() {
        let mut st = AppState::new_in_memory().unwrap();
        let bid = st.active_blocks[0].id.clone();
        st.open_inline_ai(&bid, "改写");
        st.trigger_inline_ai_preview(Some("润色"));
        let ai = st.inline_ai.as_ref().unwrap();
        assert!(!ai.generating);
        assert!(ai.draft_preview.as_deref().unwrap().contains("可执行待办"));
    }

    #[test]
    fn agentic_write_refreshes_view_and_undo_rolls_back() {
        let mut st = AppState::new_in_memory().unwrap();
        let pid = st.active_page_id.clone().unwrap();
        let n0 = st.active_blocks.len();
        let args = serde_json::json!({
            "page_id": pid.as_str(),
            "blocks": [{"kind": "todo", "text": "AI 待办"}]
        })
        .to_string();
        let llm = Arc::new(ScriptedLlm::new(vec![
            vec![
                StreamDelta::ToolCallStart {
                    index: 0,
                    id: "c1".into(),
                    name: "append_blocks".into(),
                },
                StreamDelta::ToolCallArgs {
                    index: 0,
                    delta: args,
                },
                StreamDelta::Finish {
                    reason: "tool_calls".into(),
                },
            ],
            vec![
                StreamDelta::Text("已添加".into()),
                StreamDelta::Finish {
                    reason: "stop".into(),
                },
            ],
        ]));
        st.ai = AiRuntime::with_engine(
            AgentEngine::with_parts(
                llm,
                Arc::new(HybridRetriever::default()),
                ModelRoute::default(),
            ),
            true,
        );
        st.send_ai_chat(Some("加一条待办"));

        assert_eq!(st.active_blocks.len(), n0 + 1);
        let reply = st.ai_messages.last().unwrap();
        assert_eq!(reply.text, "已添加");
        assert_eq!(reply.tool_steps, vec!["写入 1 个新块 ✓".to_string()]);
        assert!(st.status_toast.as_deref().unwrap().contains("撤销"));

        st.undo();
        assert_eq!(st.active_blocks.len(), n0);
        assert_eq!(st.store.list_blocks(&pid).unwrap().len(), n0);
    }

    #[test]
    fn finish_ai_run_error_updates_placeholder_persists_and_records_history() {
        let mut st = AppState::new_in_memory().unwrap();
        st.send_ai_chat(Some("初始化会话"));
        let thread_id = st.ai.thread_id.clone();
        st.ai_messages.push(AiChatMessage {
            role: "user",
            text: "第二轮问题".to_string(),
            tool_steps: Vec::new(),
            tools_expanded: false,
            citation_page_ids: Vec::new(),
            streaming: false,
        });
        st.ai_messages.push(AiChatMessage {
            role: "assistant",
            text: THINKING_PLACEHOLDER.to_string(),
            tool_steps: Vec::new(),
            tools_expanded: false,
            citation_page_ids: Vec::new(),
            streaming: true,
        });
        let msg_idx = st.ai_messages.len() - 1;
        st.ai.active = Some(ActiveRun {
            seq: 77,
            cancel: CancelToken::new(),
            target: RunTarget::Chat { msg_idx },
            got_text: false,
            autofill_buf: String::new(),
            tools: Vec::new(),
        });
        st.finish_ai_run(77, Err("网络中断".to_string()));

        let reply = &st.ai_messages[msg_idx];
        assert!(!reply.streaming);
        assert!(reply.text.contains("⚠ AI 运行失败：网络中断"));
        let saved = st.store.list_ai_messages(&thread_id).unwrap();
        assert_eq!(
            saved.last().map(|m| m.role.as_str()),
            Some("assistant")
        );
        assert!(saved.last().unwrap().content.contains("网络中断"));
        let last2: Vec<_> = st.ai.history.iter().rev().take(2).collect();
        assert_eq!(last2[1].role, ChatRole::User);
        assert_eq!(last2[1].content, "第二轮问题");
        assert_eq!(last2[0].role, ChatRole::Assistant);
        assert!(last2[0].content.contains("网络中断"));
    }

    #[test]
    fn starting_new_run_finishes_superseded_chat_run() {
        let mut st = AppState::new_in_memory().unwrap();
        st.send_ai_chat(Some("第一次请求"));
        st.ai_messages.push(AiChatMessage {
            role: "user",
            text: "被中断的问题".to_string(),
            tool_steps: Vec::new(),
            tools_expanded: false,
            citation_page_ids: Vec::new(),
            streaming: false,
        });
        st.ai_messages.push(AiChatMessage {
            role: "assistant",
            text: "部分输出".to_string(),
            tool_steps: Vec::new(),
            tools_expanded: false,
            citation_page_ids: Vec::new(),
            streaming: true,
        });
        let msg_idx = st.ai_messages.len() - 1;
        st.ai.active = Some(ActiveRun {
            seq: 88,
            cancel: CancelToken::new(),
            target: RunTarget::Chat { msg_idx },
            got_text: true,
            autofill_buf: String::new(),
            tools: Vec::new(),
        });
        let bid = st.active_blocks[0].id.clone();
        st.open_inline_ai(&bid, "改写");
        st.trigger_inline_ai_preview(Some("润色"));

        let old = &st.ai_messages[msg_idx];
        assert!(!old.streaming);
        assert!(old.text.contains("部分输出"));
        assert!(old.text.contains("已被新的 AI 请求中断"));
        assert!(
            st.ai
                .history
                .iter()
                .any(|m| m.role == ChatRole::Assistant && m.content.contains("部分输出"))
        );
        assert!(!st.ai.is_running() || st.ai.active.as_ref().unwrap().seq != 88);
    }

    #[test]
    fn stale_run_events_are_ignored() {
        let mut st = AppState::new_in_memory().unwrap();
        st.send_ai_chat(Some("hi"));
        let last = st.ai_messages.last().unwrap().text.clone();
        st.apply_ai_event(999, runotion_agent::events::run_error("x", "http"));
        assert_eq!(st.ai_messages.last().unwrap().text, last);
    }
}
