//! Runotion 全端 Rune 客户端库（桌面与 iOS / Android 同源）

pub mod ai_bridge;
pub mod i18n;
#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub mod mcp_server;
pub mod state;
pub mod theme;
pub mod view;
pub mod viewport;

use crate::state::AppState;
use rune::AppSpec;

mod bootstrap;
pub use bootstrap::{default_db_path, initial_state_from_env, resolve_standard_data_dir};

pub fn build_app_spec() -> AppSpec<AppState> {
    AppSpec::new(
        "Runotion",
        (1280.0, 860.0),
        initial_state_from_env,
        view::root_view,
    )
}

#[cfg(target_os = "android")]
pub fn start_android() {
    let app = rune::App::new(build_app_spec());
    let handle = app.handle();
    app.init(move || {
        let mut st = initial_state_from_env();
        st.ai.attach_handle(handle.clone());
        st
    })
    .run();
}

#[cfg(target_os = "android")]
rune::android_main!(start_android);

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::ai_bridge::AiRuntime;
    use crate::state::{AiPanelMode, NavView};
    use rune::{Env, Runtime};
    use runotion_agent::{ProviderKind, StreamDelta};
    use runotion_core::Store;

    #[test]
    fn headless_desktop_and_mobile_render_clean() {
        // 1. 桌面默认纸白主题渲染
        let st1 = AppState::new_in_memory();
        let mut rt = Runtime::new(st1, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);
        assert!(rt.find("sidebar-shell").is_some());
        assert!(rt.find("page-title-input").is_some());
        assert!(rt.find("ai-fab").is_some());
        assert!(rt.find("nav-settings").is_some());

        // 2. 打开 Inline AI 紫光 Diff 预览 + 右侧并排 AI 助手
        let mut st2 = AppState::new_in_memory();
        let first_bid = st2.active_blocks[0].id.clone();
        st2.open_inline_ai(&first_bid, "总结当前页");
        st2.trigger_inline_ai_preview(Some("提炼核心要点"));
        st2.ai_mode = AiPanelMode::SidePanel;
        st2.send_ai_chat(Some("Runotion"));
        let mut rt2 = Runtime::new(st2, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt2.frame(0.0);
        assert!(rt2.find("inline-ai-bar").is_some());
        assert!(rt2.find("ai-accept").is_some());
        assert!(rt2.find("ai-side-drawer").is_some());
        assert!(rt2.find("ai-new-thread").is_some());
        assert!(rt2.find("ai-settings-btn").is_some());

        // 3. 移动端 iPhone 视口（390x844 + safe_area）渲染：Notion iOS 原生主页 + 阅读态无双层工具条 + 键盘态自动避让
        let mut st3 = AppState::new_in_memory();
        st3.nav_view = NavView::Home;
        let mut mob = Runtime::new(st3, view::root_view, (390.0, 844.0), Env::new(false, 1.0));
        mob.set_safe_area([59.0, 0.0, 34.0, 0.0]);
        mob.frame(0.0);
        assert!(mob.find("mob-home-header").is_some());
        assert!(mob.find("mob-home-search").is_some());
        assert!(mob.find("mob-sec-private").is_some());
        assert!(mob.find("mobile-tab-bar").is_some());

        // 切入页面详情页：阅读态不显示 mobile-kb-bar（避免双层底栏）
        mob.update(|st, _| st.nav_view = NavView::Page);
        mob.frame(0.0);
        assert!(mob.find("mobile-tab-bar").is_some());
        assert!(mob.find("mobile-kb-bar").is_none());

        // 聚焦正文块进入编辑态：mobile-kb-bar 出现
        mob.update(|st, _| {
            if let Some(bid) = st.active_blocks.first().map(|b| b.id.clone())
                && let Some(e) = st.block_edits.get_mut(&bid)
            {
                e.focused = true;
            }
        });
        mob.frame(0.0);
        assert!(mob.find("mobile-kb-bar").is_some());
    }

    #[test]
    fn ai_threads_persist_switch_and_delete() {
        let mut st = AppState::new_in_memory();
        assert!(st.ai_threads.is_empty());

        // 第 1 段对话落库
        st.send_ai_chat(Some("第一段对话：总结项目架构"));
        let th1 = st.ai.thread_id.clone();
        assert_eq!(st.ai_threads.len(), 1);
        assert!(st.ai_threads[0].title.contains("第一段对话"));

        // 开新对话并发送第 2 段
        st.start_new_ai_thread();
        assert_ne!(st.ai.thread_id, th1);
        st.send_ai_chat(Some("第二段对话：拆解今日待办"));
        let th2 = st.ai.thread_id.clone();
        assert_eq!(st.ai_threads.len(), 2);

        // 切回第 1 段对话，历史消息与模型上下文应完整还原
        st.select_ai_thread(&th1);
        assert_eq!(st.ai.thread_id, th1);
        assert_eq!(st.ai_messages.len(), 2);
        assert_eq!(st.ai_messages[0].text, "第一段对话：总结项目架构");
        assert_eq!(st.ai.history.len(), 2);

        // 全屏 AI Home 渲染应包含会话侧栏与两个线程行
        st.nav_view = NavView::AiHome;
        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);
        assert!(rt.find("ai-threads-sidebar").is_some());
        assert!(rt.find(&format!("ai-th-{th1}")).is_some());
        assert!(rt.find(&format!("ai-th-{th2}")).is_some());

        // 删除活跃线程后自动重置为新会话且数据库仅剩 1 条，并验证 UI 刷新无旧行
        rt.update(|st, _tx| st.delete_ai_thread(&th1));
        assert_eq!(rt.state.ai_threads.len(), 1);
        assert_eq!(rt.state.ai_threads[0].id, th2);
        assert!(!rt.state.ai_thread_persisted);
        rt.frame(0.0);
        assert!(rt.find(&format!("ai-th-{th1}")).is_none());
        assert!(rt.find(&format!("ai-th-{th2}")).is_some());
    }

    #[test]
    fn ai_tool_trace_collapses_and_toggles_in_ui() {
        let mut st = AppState::new_in_memory();
        let pid = st.active_page_id.clone().unwrap();
        let args = serde_json::json!({
            "page_id": pid.as_str(),
            "blocks": [{"kind": "todo", "text": "验证工具折叠轨迹"}]
        })
        .to_string();
        st.ai = AiRuntime::from_scripted_rounds(vec![
            vec![
                StreamDelta::ToolCallStart {
                    index: 0,
                    id: "tc-1".into(),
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
                StreamDelta::Text("已为你追加待办项。".into()),
                StreamDelta::Finish {
                    reason: "stop".into(),
                },
            ],
        ]);
        st.ai_mode = AiPanelMode::SidePanel;
        st.send_ai_chat(Some("帮我加一条待办"));

        let msg_idx = st.ai_messages.len() - 1;
        assert_eq!(st.ai_messages[msg_idx].tool_steps.len(), 1);
        // 执行完成后默认折叠
        assert!(!st.ai_messages[msg_idx].tools_expanded);

        // 切换展开并在无头 UI 树中确认渲染正常
        st.toggle_ai_message_tools(msg_idx);
        assert!(st.ai_messages[msg_idx].tools_expanded);
        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);
        assert!(rt.find(&format!("ai-tools-toggle-{msg_idx}")).is_some());
    }

    #[test]
    fn ai_settings_validates_persists_and_hot_swaps() {
        let mut st = AppState::new_in_memory();
        st.open_ai_settings();
        assert!(st.ai_settings_open);

        // 切到 Anthropic 但未填 API Key：必须被校验拦住且不关闭弹窗
        st.apply_ai_preset("anthropic");
        st.ai_settings.api_key = rune::TextEdit::new("");
        st.save_ai_settings();
        assert!(st.ai_settings_open);
        assert!(st.ai_settings.error_msg.is_some());

        // 填入 Key 并关闭自主写库，保存生效并持久化到 app_prefs
        st.ai_settings.api_key = rune::TextEdit::new("sk-ant-test-key");
        st.ai_settings.allow_writes = false;
        st.save_ai_settings();
        assert!(!st.ai_settings_open);
        assert_eq!(st.ai.route.provider, ProviderKind::Anthropic);
        assert!(!st.ai.allow_writes);
        assert!(
            st.store
                .get_pref(crate::ai_bridge::PREF_AI_ROUTE)
                .unwrap()
                .is_some()
        );
        // 模拟重启后从同一 SQLite 恢复模型配置与写库开关（未设环境变量覆盖时）
        let restored = AiRuntime::from_store_and_env(st.store.as_ref());
        if std::env::var("RUNOTION_LLM_PROVIDER").is_err() {
            assert_eq!(restored.route.provider, ProviderKind::Anthropic);
            assert_eq!(restored.route.api_key.as_deref(), Some("sk-ant-test-key"));
        }
        assert!(!restored.allow_writes);

        // 弹窗渲染验收
        st.open_ai_settings();
        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);
        assert!(rt.find("ai-settings-modal").is_some());
        assert!(rt.find("ai-settings-save").is_some());
    }

    #[test]
    fn database_5_views_peek_and_ai_autofill() {
        let mut st = AppState::new_in_memory();
        st.apply_template("projects_tasks");
        let db_id = st.active_page_id.clone().unwrap();
        assert_eq!(st.db_views.len(), 5);

        // 依次验证 5 种视图渲染无误
        let view_ids: Vec<_> = st.db_views.iter().map(|v| (v.id.clone(), v.view_type)).collect();
        for (vid, vt) in view_ids {
            st.select_db_view(&vid);
            let mut rt = Runtime::new(
                AppState::new_in_memory(),
                view::root_view,
                (1280.0, 860.0),
                Env::new(false, 1.0),
            );
            rt.update(|s, _| {
                s.apply_template("projects_tasks");
                if let Some(target) = s.db_views.iter().find(|v| v.view_type == vt).map(|v| v.id.clone()) {
                    s.select_db_view(&target);
                }
            });
            rt.frame(0.0);
            let expected_key = match vt {
                runotion_core::DbViewType::Table => "db-table-view",
                runotion_core::DbViewType::Board => "db-board-view",
                runotion_core::DbViewType::Calendar => "db-calendar-view",
                runotion_core::DbViewType::List => "db-list-view",
                runotion_core::DbViewType::Gallery => "db-gallery-view",
            };
            assert!(rt.find(expected_key).is_some(), "missing {expected_key}");
        }

        // 触发 AI Autofill 填充空缺的「AI 行动建议」单元格
        let props = st.store.list_db_properties(&db_id).unwrap();
        let ai_prop = props.iter().find(|p| p.ai_autofill.is_some()).unwrap();
        let empty_row = st
            .store
            .list_db_rows(&db_id)
            .unwrap()
            .into_iter()
            .find(|r| {
                r.values
                    .get(&ai_prop.id)
                    .is_none_or(runotion_core::PropertyValue::is_empty)
            })
            .unwrap();
        st.open_row_peek(&db_id, &empty_row.page.id);
        st.trigger_ai_autofill_cell(&db_id, &empty_row.page.id, &ai_prop.id);

        let updated_row = st
            .store
            .list_db_rows(&db_id)
            .unwrap()
            .into_iter()
            .find(|r| r.page.id == empty_row.page.id)
            .unwrap();
        assert!(!updated_row.values.get(&ai_prop.id).unwrap().is_empty());

        // Side Peek 与 Mobile Bottom Sheet 渲染验收
        let mut rt = Runtime::new(st, view::root_view, (390.0, 844.0), Env::new(false, 1.0));
        rt.set_safe_area([59.0, 0.0, 34.0, 0.0]);
        rt.frame(0.0);
        assert!(rt.find("row-peek-panel").is_some());
    }

    #[test]
    fn templates_import_and_sync_ui_e2e() {
        let relay = std::sync::Arc::new(runotion_core::SqliteStore::open_in_memory("relay").unwrap());
        let server = runotion_sync::SyncServer::spawn(
            std::sync::Arc::clone(&relay),
            runotion_sync::SyncServerConfig {
                bind_addr: "127.0.0.1:0".into(),
                token: "tok-123".into(),
                media_dir: None,
            },
        )
        .unwrap();

        let mut st = AppState::new_in_memory();
        // Markdown 导入
        st.import_md_edit = rune::TextEdit::new("# 端到端导入页\n\n- [ ] 检查同步");
        st.run_import_from_markdown();
        assert_eq!(st.active_page().unwrap().title, "端到端导入页");

        // 一键同步至中继服务
        st.open_import_sync();
        st.sync_endpoint_edit = rune::TextEdit::new(server.endpoint());
        st.sync_token_edit = rune::TextEdit::new("tok-123");
        st.run_sync_now();
        assert!(st.sync_status.as_deref().unwrap().contains("同步完成"));
        assert_eq!(st.sync_pending_count, 0);

        // 浮层渲染验收
        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);
        assert!(rt.find("import-sync-modal").is_some());
        rt.update(|s, _| {
            s.import_sync_open = false;
            s.templates_open = true;
        });
        rt.frame(0.0);
        assert!(rt.find("templates-modal").is_some());

        server.shutdown();
    }

    #[test]
    fn ai_input_focus_typing_markdown_and_sidebar_navigation() {
        use rune::{Key, KeyEvent, Mods};

        let type_str = |rt: &mut Runtime<AppState>, text: &str| {
            for ch in text.chars() {
                rt.key(KeyEvent {
                    key: Key::Text(ch.to_string()),
                    mods: Mods::default(),
                });
                rt.frame(1.0 / 60.0);
            }
        };

        // 1. 全屏 AI Home：点击输入框可聚焦输入、不与侧栏抽屉冲突
        let mut st = AppState::new_in_memory();
        st.nav_view = NavView::AiHome;
        st.ai_messages.push(crate::state::AiChatMessage {
            role: "assistant",
            text: "## 建议\n\n1. **在页面里添加\"重要\"标记**——插入 `callout`\n2. **收藏页面**".into(),
            tool_steps: Vec::new(),
            tools_expanded: false,
            citation_page_ids: Vec::new(),
            streaming: false,
        });
        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);

        // 验证 Markdown 渲染后界面不再出现裸 `**`
        let all_texts: Vec<String> = rt
            .elements()
            .into_iter()
            .filter_map(|e| e.text)
            .collect();
        assert!(
            all_texts.iter().any(|s| s.contains("在页面里添加\"重要\"标记")),
            "rendered markdown should contain bold text content"
        );
        assert!(
            all_texts.iter().all(|s| !s.contains("**")),
            "rendered markdown must not leak raw ** markers: {all_texts:?}"
        );

        // 点击 AI 输入框并输入文字
        rt.click("ai-chat-input");
        assert!(rt.state.ai_input.focused, "ai-chat-input must focus on click in AiHome");
        type_str(&mut rt, "测试输入");
        assert_eq!(rt.state.ai_input.text, "测试输入");

        // 2. 在 AI Home 收起主侧边栏后，必须能重新展开侧栏并能退回主界面
        rt.click("sb-collapse");
        assert!(!rt.state.sidebar_open);
        assert!(rt.find("ai-open-sb").is_some(), "ai-open-sb must appear when sidebar closed");
        assert!(rt.find("ai-back-main").is_some(), "ai-back-main must appear in AiHome");
        rt.click("ai-open-sb");
        assert!(rt.state.sidebar_open);
        rt.click("sb-collapse");
        assert!(!rt.state.sidebar_open);
        rt.click("ai-back-main");
        assert_eq!(rt.state.nav_view, NavView::Page);

        // 3. 浮窗模式与右侧并排面板模式：点击 AI 输入框同样可聚焦输入，且 Backspace 不被正文块截胡
        rt.update(|s, _| {
            s.sidebar_open = true;
            s.ai_input = rune::TextEdit::new("");
            s.ai_mode = AiPanelMode::Floating;
        });
        rt.frame(1.0 / 60.0);
        rt.click("ai-chat-input");
        assert!(rt.state.ai_input.focused, "ai-chat-input must focus in Floating mode");
        type_str(&mut rt, "ab");
        rt.key(KeyEvent {
            key: Key::Backspace,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.ai_input.text, "a");

        rt.update(|s, _| {
            s.ai_input = rune::TextEdit::new("");
            s.ai_mode = AiPanelMode::SidePanel;
        });
        rt.frame(1.0 / 60.0);
        rt.click("ai-chat-input");
        assert!(rt.state.ai_input.focused, "ai-chat-input must focus in SidePanel mode");
        type_str(&mut rt, "ok");
        assert_eq!(rt.state.ai_input.text, "ok");

        // 4. 个人主页收起侧边栏后也能重新展开
        rt.update(|s, _| {
            s.nav_view = NavView::Home;
            s.sidebar_open = false;
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.find("home-open-sb").is_some());
        rt.click("home-open-sb");
        assert!(rt.state.sidebar_open);
    }

    #[test]
    fn compact_model_label_ai_threads_toggle_hover_handles_and_recent_sidebar() {
        use crate::ai_bridge::compact_model_name;
        use runotion_agent::ModelRoute;

        // 1. 模型名自动取重点，不溢出
        let r1 = ModelRoute {
            label: "Local LLM".into(),
            model: "qwen3-32b-a3b-ud-q4_k_xl".into(),
            ..Default::default()
        };
        assert_eq!(compact_model_name(&r1), "Qwen3-32B");

        let r2 = ModelRoute {
            label: "Claude".into(),
            model: "claude-sonnet-4-20250514".into(),
            ..Default::default()
        };
        assert_eq!(compact_model_name(&r2), "Claude-Sonnet-4");

        // 2. 侧边栏「最近」快捷入口与无 emoji 检查 + 块手柄默认隐藏悬停才现
        let mut st = AppState::new_in_memory();
        let p0 = st.pages[0].id.clone();
        let p1 = st.pages[1].id.clone();
        st.select_page(&p1);
        assert_eq!(st.recent_page_ids.first(), Some(&p1));
        assert!(st.recent_page_ids.contains(&p0));
        let first_bid = st.active_blocks[0].id.clone();

        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);

        // 最近区条目存在，且侧边栏不出现常见彩色 emoji
        assert!(rt.find(&format!("sb-rec-{p1}")).is_some());
        assert!(rt.find(&format!("sb-rec-{p0}")).is_some());
        let sb_texts: Vec<String> = rt
            .elements()
            .into_iter()
            .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("sb-") || k.starts_with("nav-")))
            .filter_map(|e| e.text)
            .collect();
        for emoji in ["👋", "🎯", "📚", "📄", "🗂", "🗑"] {
            assert!(
                sb_texts.iter().all(|t| !t.contains(emoji)),
                "sidebar menu must not contain emoji {emoji}"
            );
        }

        // 默认不悬停时，侧边栏行 `+` 与私人空间头 `+` 隐藏；悬停后显现
        assert!(rt.find(&format!("sb-add-{p1}")).is_none());
        assert!(rt.find("sb-add-root").is_none());
        let (sx, sy) = rt.find(&format!("sb-p-{p1}")).unwrap();
        rt.pointer_move(sx, sy);
        rt.frame(1.0 / 60.0);
        assert!(rt.find(&format!("sb-add-{p1}")).is_some());
        let (hx, hy) = rt.find("sb-private-head").unwrap();
        rt.pointer_move(hx, hy);
        rt.frame(1.0 / 60.0);
        assert!(rt.find("sb-add-root").is_some());
        assert!(rt.find("sb-add-db").is_some());

        // 默认不悬停时，块 `+` / `⋮⋮` 手柄隐藏；悬停块行后出现
        assert!(rt.find(&format!("blk-plus-{first_bid}")).is_none());
        assert!(rt.find(&format!("blk-grip-{first_bid}")).is_none());
        let (bx, by) = rt.find(&format!("blk-row-{first_bid}")).unwrap();
        rt.pointer_move(bx, by);
        rt.frame(1.0 / 60.0);
        assert!(rt.find(&format!("blk-plus-{first_bid}")).is_some());
        assert!(rt.find(&format!("blk-grip-{first_bid}")).is_some());

        // 3. 全屏 AI 下由右侧时钟按钮统一开关「近期对话」侧栏，且双侧栏全关时仍保留主侧栏展开入口
        rt.update(|s, _| {
            s.nav_view = NavView::AiHome;
            s.sidebar_open = false;
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.find("ai-threads-sidebar").is_some());
        assert!(rt.find("ai-threads-toggle").is_some());
        assert!(rt.find("ai-attach-file").is_some());
        rt.click("ai-threads-toggle");
        assert!(!rt.state.ai_threads_sidebar_open);
        assert!(rt.find("ai-threads-sidebar").is_none());
        assert!(rt.find("ai-open-sb").is_some());
        rt.click("ai-threads-toggle");
        assert!(rt.state.ai_threads_sidebar_open);
        assert!(rt.find("ai-threads-sidebar").is_some());

        // 4. 模型按钮弹出「模型与思考强度」选择器（不弹 API 设置），支持切换模型与调节思考强度
        rt.click("ai-route-pill");
        assert!(rt.state.ai_model_picker_open);
        assert!(!rt.state.ai_settings_open);
        assert!(rt.find("ai-model-picker-modal").is_some());
        rt.click("amp-ef-high");
        assert_eq!(
            rt.state.ai.route.reasoning_effort,
            runotion_agent::ReasoningEffort::High
        );
        rt.click("amp-m-openai-o3-mini");
        assert_eq!(rt.state.ai.route.model, "o3-mini");
        assert!(!rt.state.ai_model_picker_open);

        // 5. 侧边栏「最近」与「私人空间」悬停均有 `+` 与 `•••`，弹出页面完整操作菜单（副本/重命名/移动/离线/侧边预览）+ 自定义侧边栏
        rt.update(|s, _| {
            s.nav_view = NavView::Page;
            s.sidebar_open = true;
        });
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let (rx, ry) = rt.find(&format!("sb-rec-{p1}")).unwrap();
        rt.pointer_move(rx, ry);
        rt.frame(1.0 / 60.0);
        assert!(rt.find(&format!("sb-rec-add-{p1}")).is_some());
        assert!(rt.find(&format!("sb-rec-more-{p1}")).is_some());
        rt.click(&format!("sb-rec-more-{p1}"));
        assert!(rt.find("page-context-menu").is_some());
        assert!(rt.find("pm-fav").is_some());
        assert!(rt.find("pm-remove-recent").is_some());
        assert!(rt.find("pm-offline").is_some());
        assert!(rt.find("pm-duplicate").is_some());
        assert!(rt.find("pm-open-peek").is_some());
        rt.click("pm-offline");
        assert!(rt.state.offline_pinned_pages.contains(&p1));
        rt.click("pm-open-peek");
        assert!(rt.find("page-peek-panel").is_some());
        rt.click("page-peek-close");
        assert!(rt.find("page-peek-panel").is_none());

        // 统一「设置」弹窗中的侧边栏开关 + 添加自定义板块并收录当前页生效
        rt.click("nav-settings");
        assert!(rt.find("settings-hub-modal").is_some());
        rt.click("st-tab-sidebar");
        rt.click("sbc-recent");
        assert!(!rt.state.sidebar_prefs.show_recent);
        assert!(rt.find(&format!("sb-rec-{p1}")).is_none());
        rt.click("sbc-recent");
        assert!(rt.state.sidebar_prefs.show_recent);
        rt.update(|s, _| s.new_section_name = rune::TextEdit::new("常用工具"));
        rt.click("sbc-add-section-btn");
        assert_eq!(rt.state.sidebar_prefs.custom_sections.len(), 1);
        let sec_id = rt.state.sidebar_prefs.custom_sections[0].id.clone();
        rt.click(&format!("sbc-sec-toggle-cur-{sec_id}"));
        assert_eq!(rt.state.sidebar_prefs.custom_sections[0].page_ids.len(), 1);
        rt.click("settings-hub-close");

        // 6. 侧边栏点击另一标题自动新建标签页（不替换当前标签页），再点已打开标题直接切换回原标签页
        let tabs_before = rt.state.tabs.len();
        rt.click(&format!("sb-p-{p0}"));
        assert_eq!(rt.state.tabs.len(), tabs_before + 1);
        assert_eq!(rt.state.active_page_id.as_ref(), Some(&p0));
        // 再点已打开的 p1：不重复开新标签，直接切回 p1 标签
        rt.click(&format!("sb-p-{p1}"));
        assert_eq!(rt.state.tabs.len(), tabs_before + 1);
        assert_eq!(rt.state.active_page_id.as_ref(), Some(&p1));

        // 7. Notion 顶部直角线条多标签页多开、切换、关闭与前进/后退导航
        assert!(rt.find("workspace-tab-bar").is_some());
        let initial_tabs = rt.state.tabs.len();
        rt.click("tab-new-btn");
        assert_eq!(rt.state.tabs.len(), initial_tabs + 1);
        assert_eq!(rt.state.nav_view, NavView::Home);
        rt.click("tab-nav-back");
        assert_eq!(rt.state.active_page_id.as_ref(), Some(&p1));
        rt.click("tab-nav-fwd");
        assert_eq!(rt.state.nav_view, NavView::Home);
        let active_tid = rt.state.active_tab_id.clone().unwrap();
        rt.click(&format!("tab-close-{active_tid}"));
        assert_eq!(rt.state.tabs.len(), initial_tabs);

        // 8. 界面板块推拉调宽分隔条存在且响应拖动
        assert!(rt.find("resize-sidebar").is_some());
        let (rx, ry) = rt.find("resize-sidebar").unwrap();
        let old_w = rt.state.sidebar_width;
        rt.pointer_move(rx, ry);
        rt.pointer_down(rx, ry);
        rt.pointer_move(rx + 40.0, ry);
        rt.pointer_up(rx + 40.0, ry);
        rt.frame(1.0 / 60.0);
        assert!(
            (rt.state.sidebar_width - (old_w + 40.0)).abs() < 2.0,
            "sidebar should resize smoothly on drag: old={old_w}, new={}",
            rt.state.sidebar_width
        );
    }

    #[test]
    fn i18n_toggle_and_release_readiness() {
        use crate::i18n::Locale;
        use crate::state::{PREF_AUTO_SYNC, PREF_LOCALE};

        // 1. 默认语言中文 → 从统一设置切英文并持久化，且不在界面塞多余 toast 标识
        let dir = std::env::temp_dir().join(format!(
            "runotion-i18n-test-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let db = dir.join("runotion.db");
        let _ = std::fs::remove_file(&db);

        let st = AppState::open_file(&db);
        assert_eq!(st.locale, Locale::ZhCn);
        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);
        rt.click("nav-settings");
        assert!(rt.find("st-lang-en").is_some());
        rt.click("st-lang-en");
        assert_eq!(rt.state.locale, Locale::EnUs);
        assert!(rt.state.status_toast.is_none());
        rt.click("settings-hub-close");
        rt.frame(0.0);
        let texts: Vec<String> = rt.elements().into_iter().filter_map(|e| e.text).collect();
        for needle in ["Search", "Home", "Private", "Settings"] {
            assert!(
                texts.iter().any(|t| t.contains(needle)),
                "English UI should contain {needle}"
            );
        }
        assert_eq!(
            rt.state
                .store
                .get_pref(PREF_LOCALE)
                .unwrap()
                .as_deref(),
            Some("en-US")
        );
        rt.update(|s, _| s.toggle_auto_sync());
        assert!(rt.state.auto_sync_enabled);
        assert!(rt.state.status_toast.is_none());
        drop(rt);

        // 模拟重启重建状态：语言与自动同步偏好从 SQLite 恢复
        let reopened = AppState::open_file(&db);
        assert_eq!(reopened.locale, Locale::EnUs);
        assert!(reopened.auto_sync_enabled);
        let mut rt2 = Runtime::new(reopened, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt2.frame(0.0);
        rt2.click("nav-settings");
        rt2.click("st-lang-zh");
        assert_eq!(rt2.state.locale, Locale::ZhCn);
        assert_eq!(
            rt2.state
                .store
                .get_pref(PREF_LOCALE)
                .unwrap()
                .as_deref(),
            Some("zh-CN")
        );
        drop(rt2);

        // 2. 跨平台标准数据目录非空
        let std_dir = resolve_standard_data_dir();
        assert!(!std_dir.as_os_str().is_empty());

        // 3. 自动同步开关持久化 + 本地 JSON 备份导出
        let mut st2 = AppState::new_in_memory();
        assert!(!st2.auto_sync_enabled);
        st2.toggle_auto_sync();
        assert!(st2.auto_sync_enabled);
        assert_eq!(
            st2.store.get_pref(PREF_AUTO_SYNC).unwrap().as_deref(),
            Some("1")
        );
        let backup_path = st2.export_local_backup().unwrap();
        assert!(backup_path.exists());
        let raw = std::fs::read_to_string(&backup_path).unwrap();
        assert!(!raw.is_empty());
        let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert!(
            parsed
                .get("pages")
                .and_then(|p| p.as_array())
                .is_some_and(|arr| !arr.is_empty())
        );
        let _ = std::fs::remove_file(&backup_path);
        if let Some(parent) = backup_path.parent() {
            let _ = std::fs::remove_dir(parent);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sidebar_sections_collapse_and_expand_persist() {
        let mut st = AppState::new_in_memory();
        if st.favorites.is_empty() {
            let pid = st.active_page_id.clone().unwrap();
            st.toggle_favorite_page(&pid);
        }
        assert!(!st.favorites.is_empty());
        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);

        assert!(!rt.state.sidebar_prefs.recent_collapsed);
        assert!(!rt.state.sidebar_prefs.favorites_collapsed);
        assert!(!rt.state.sidebar_prefs.private_collapsed);

        // 桌面端平时隐藏折叠符号，全侧栏不出现实心 ▸/▾
        let texts_idle: Vec<String> = rt.elements().into_iter().filter_map(|e| e.text).collect();
        assert!(!texts_idle.iter().any(|t| t == "▸" || t == "▾" || t == ">" || t == "∨"));
        assert!(rt.find("sb-recent-chev-expanded").is_none());
        assert!(rt.find("sb-recent-chev-collapsed").is_none());

        // 悬停最近标题行后浮现矢量空心 ∨，点击折叠变为 >
        rt.update(|s, _| s.hovered_sidebar_row = Some("sb-recent-head".to_string()));
        rt.frame(0.0);
        assert!(rt.find("sb-recent-chev-expanded").is_some());

        // 点击「最近」「收藏」「私人空间」标题栏折叠
        rt.click("sb-recent-head");
        assert!(rt.state.sidebar_prefs.recent_collapsed);
        assert!(rt.find("sb-recent-chev-collapsed").is_some());
        rt.click("sb-fav-head");
        assert!(rt.state.sidebar_prefs.favorites_collapsed);
        rt.click("sb-private-head");
        assert!(rt.state.sidebar_prefs.private_collapsed);

        // 再次点击展开
        rt.click("sb-recent-head");
        assert!(!rt.state.sidebar_prefs.recent_collapsed);
        rt.click("sb-fav-head");
        assert!(!rt.state.sidebar_prefs.favorites_collapsed);
        rt.click("sb-private-head");
        assert!(!rt.state.sidebar_prefs.private_collapsed);
    }

    #[test]
    fn mobile_more_sheets_open_and_have_visible_rect() {
        let rect_of = |rt: &Runtime<AppState>, key: &str| {
            rt.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key))
                .map(|e| e.rect)
        };

        // 1) 手机首页点击列表行右侧 `•••`
        let mut st = AppState::new_in_memory();
        st.nav_view = NavView::Home;
        let first_pid = st.pages[0].id.clone();
        let mut rt = Runtime::new(st, view::root_view, (390.0, 844.0), Env::new(false, 1.0));
        rt.frame(0.0);

        let more_key = format!("mob-tree-more-{first_pid}");
        eprintln!("mob-tree-more rect: {:?}", rect_of(&rt, &more_key));
        rt.click(&more_key);
        rt.frame(0.0);
        eprintln!(
            "after click mob-tree-more: nav_view={:?} page_menu={} menu_rect={:?} backdrop_rect={:?}",
            rt.state.nav_view,
            rt.state.page_menu.is_some(),
            rect_of(&rt, "page-context-menu"),
            rect_of(&rt, "page-menu-backdrop"),
        );

        // 2) 手机详情页点击右上角 `•••`
        let mut st2 = AppState::new_in_memory();
        st2.nav_view = NavView::Page;
        let mut rt2 = Runtime::new(st2, view::root_view, (390.0, 844.0), Env::new(false, 1.0));
        rt2.frame(0.0);

        eprintln!("top-more rect: {:?}", rect_of(&rt2, "top-more"));
        rt2.click("top-more");
        rt2.frame(0.0);
        eprintln!(
            "after click top-more: style_popover_open={} popover_rect={:?} backdrop_rect={:?}",
            rt2.state.style_popover_open,
            rect_of(&rt2, "style-popover"),
            rect_of(&rt2, "style-sheet-backdrop"),
        );

        assert_eq!(rt.state.nav_view, NavView::Home);
        assert!(rt.state.page_menu.is_some());
        let pm_rect = rect_of(&rt, "page-context-menu").expect("page-context-menu visible");
        assert!(
            pm_rect[1] < 500.0 && pm_rect[3] > 300.0 && pm_rect[2] >= 380.0,
            "pm_rect={pm_rect:?}"
        );
        let pm_scroll = rect_of(&rt, "page-menu-scroll").expect("page-menu-scroll visible");
        assert!(pm_scroll[3] > 280.0, "pm_scroll={pm_scroll:?}");

        assert!(rt2.state.style_popover_open);
        let sp_rect = rect_of(&rt2, "style-popover").expect("style-popover visible");
        assert!(
            sp_rect[1] < 600.0 && sp_rect[3] > 240.0 && sp_rect[2] >= 380.0,
            "sp_rect={sp_rect:?}"
        );
    }

    #[test]
    fn ephemeral_blank_new_page_auto_discarded_when_unedited() {
        let st = AppState::new_in_memory();
        let orig_pages = st.pages.len();
        let orig_tabs = st.tabs.len();
        let orig_tab_id = st.active_tab_id.clone().unwrap();
        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);

        // 1) 点击新建页面但不写任何内容，切回原标签页 → 自动销毁空页与空标签页
        rt.click("sb-new-page");
        let blank_id = rt.state.active_page_id.clone().unwrap();
        assert_eq!(rt.state.ephemeral_blank_page_id.as_ref(), Some(&blank_id));
        assert_eq!(rt.state.tabs.len(), orig_tabs + 1);

        // 连续再点一次新建页面：直接复用当前空白草稿，不叠出第三个标签页
        rt.click("sb-new-page");
        assert_eq!(rt.state.tabs.len(), orig_tabs + 1);
        assert_eq!(rt.state.active_page_id.as_ref(), Some(&blank_id));

        // 什么都不写，切回原标签页 → 空标签页与空页面同时自动销毁，不占任何空间
        rt.click(&format!("tab-item-{orig_tab_id}"));
        assert_eq!(rt.state.tabs.len(), orig_tabs);
        assert_eq!(rt.state.pages.len(), orig_pages);
        assert!(rt.state.ephemeral_blank_page_id.is_none());
        assert!(!rt.state.pages.iter().any(|p| p.id == blank_id));

        // 2) 新建页面后写入内容再切走 → 正式保留为新标签页与正式页面
        rt.click("sb-new-page");
        let real_id = rt.state.active_page_id.clone().unwrap();
        rt.update(|s, _| {
            s.title_edit = rune::TextEdit::new("今天的工作计划");
            s.flush_edits_to_store();
        });
        assert!(rt.state.ephemeral_blank_page_id.is_none());
        rt.click(&format!("tab-item-{orig_tab_id}"));
        assert_eq!(rt.state.tabs.len(), orig_tabs + 1);
        assert_eq!(rt.state.pages.len(), orig_pages + 1);
        assert!(rt.state.pages.iter().any(|p| p.id == real_id));

        // 3) 移动端点击底部「新建」，没写字直接点返回主页 → 自动回收空页面，不留空条目
        let mut st_mob = AppState::new_in_memory();
        st_mob.nav_view = NavView::Home;
        let mob_orig_pages = st_mob.pages.len();
        let mut rt_mob = Runtime::new(st_mob, view::root_view, (390.0, 844.0), Env::new(false, 1.0));
        rt_mob.frame(0.0);
        rt_mob.click("mt-new");
        assert_eq!(rt_mob.state.nav_view, NavView::Page);
        assert!(rt_mob.state.ephemeral_blank_page_id.is_some());
        rt_mob.click("top-open-sb");
        assert_eq!(rt_mob.state.nav_view, NavView::Home);
        assert_eq!(rt_mob.state.pages.len(), mob_orig_pages);
        assert!(rt_mob.state.ephemeral_blank_page_id.is_none());
    }

    #[test]
    fn image_block_insert_decode_resize_caption_and_render() {
        use runotion_core::{BlockKind, Id};
        let mut st = AppState::new_in_memory();
        let first_id = st.active_blocks[0].id.clone();

        // 1) 通过 `/` 斜杠命令插入空图片块并验收占位卡渲染
        st.slash_menu = Some(crate::state::SlashMenuState {
            block_id: first_id.clone(),
            query: "image".into(),
            selected_idx: 0,
        });
        st.execute_slash_command("image");
        assert!(matches!(
            st.active_blocks.iter().find(|b| b.id == first_id).map(|b| &b.kind),
            Some(BlockKind::Image { url: None, .. })
        ));

        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);
        assert!(rt.find(&format!("img-empty-{first_id}")).is_some());
        assert!(rt.find(&format!("img-pick-{first_id}")).is_some());

        // 2) 生成真实 32x16 PNG 文件并绑定到图片块
        let tmp_png = std::env::temp_dir().join(format!("runotion-img-test-{}.png", Id::new()));
        let rgba = vec![80u8; 32 * 16 * 4];
        let png_bytes = rune::encode_png_rgba8(32, 16, &rgba).unwrap();
        std::fs::write(&tmp_png, png_bytes).unwrap();

        rt.update(|s, _| {
            s.set_block_image_from_path(&first_id, &tmp_png);
            s.set_block_image_width(&first_id, 75);
            if let Some(ed) = s.block_edits.get_mut(&first_id) {
                *ed = rune::TextEdit::new("测试图注");
            }
            s.flush_edits_to_store();
        });
        rt.frame(0.0);

        let img_block = rt
            .state
            .active_blocks
            .iter()
            .find(|b| b.id == first_id)
            .unwrap();
        let stored_rel = match &img_block.kind {
            BlockKind::Image {
                url: Some(rel),
                caption,
                width_pct,
                ..
            } => {
                assert_eq!(caption, "测试图注");
                assert_eq!(*width_pct, 75);
                rel.clone()
            }
            _ => String::new(),
        };
        assert!(!stored_rel.is_empty());
        assert!(rt.find(&format!("img-gpu-{first_id}")).is_some());
        assert!(rt.find(&format!("img-cap-{first_id}")).is_some());

        // 清理测试生成的临时 PNG 与复制进 media 的文件
        let _ = std::fs::remove_file(&tmp_png);
        let copied = crate::resolve_standard_data_dir().join(&stored_rel);
        let _ = std::fs::remove_file(copied);
    }

    #[test]
    fn drag_reorder_blocks_with_indicator_and_undo() {
        use runotion_core::{BlockKind, Id};
        let mut st = AppState::new_in_memory();
        st.create_new_page(None);
        let b1 = st.active_blocks[0].id.clone();
        st.insert_block_after(Some(&b1), BlockKind::Paragraph, "第二段");
        let b2 = st.active_blocks[1].id.clone();
        st.insert_block_after(Some(&b2), BlockKind::Paragraph, "第三段");
        let b3 = st.active_blocks[2].id.clone();

        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.update(|s, _| {
            s.begin_block_drag(&b3);
            s.update_block_drag_hover(&b1, runotion_core::editor_ops::DropPlacement::Before);
        });
        rt.frame(0.0);
        assert!(rt.find(&format!("blk-wrap-{b1}")).is_some());
        assert!(rt.find(&format!("blk-grip-{b3}")).is_some());

        // 放下：把 b3 拖到 b1 上方
        rt.update(|s, _| {
            assert!(s.reorder_block_by_drop(
                &b3,
                &b1,
                runotion_core::editor_ops::DropPlacement::Before,
            ));
        });
        let ids: Vec<Id> = rt
            .state
            .visible_flat_blocks()
            .into_iter()
            .map(|i| i.block_id)
            .collect();
        assert_eq!(ids, vec![b3.clone(), b1.clone(), b2.clone()]);

        // ⌘Z 单步原子撤销恢复原顺序
        rt.update(|s, _| {
            s.undo();
        });
        let restored_ids: Vec<Id> = rt
            .state
            .visible_flat_blocks()
            .into_iter()
            .map(|i| i.block_id)
            .collect();
        assert_eq!(restored_ids, vec![b1, b2, b3]);
    }

    #[test]
    fn markdown_workspace_folder_export_and_settings_buttons() {
        use runotion_core::Id;
        let mut st = AppState::new_in_memory();
        let tmp_parent = std::env::temp_dir().join(format!("runotion-md-exp-{}", Id::new()));
        std::fs::create_dir_all(&tmp_parent).unwrap();

        let report = st.export_markdown_folder(Some(&tmp_parent)).unwrap();
        assert!(report.pages_exported >= 1);
        assert!(report.output_dir.join("INDEX.md").is_file());
        let _ = std::fs::remove_dir_all(&tmp_parent);

        // 验证设置中心「同步与备份」与「AI 引擎」面板均渲染新控件
        st.open_settings(crate::state::SettingsTab::Sync);
        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);
        assert!(rt.find("sync-export-markdown").is_some());

        rt.update(|s, _| s.open_settings(crate::state::SettingsTab::Ai));
        rt.frame(0.0);
        assert!(rt.find("ai-keychain-status").is_some());
    }

    #[test]
    fn sidebar_page_drag_wikilinks_backlinks_and_rich_blocks() {
        use crate::state::drag_reorder::PageDropZone;
        use runotion_core::BlockKind;

        let mut st = AppState::new_in_memory();
        // 1) 创建两个新页面，测试侧边栏拖拽嵌套与防环
        st.create_new_page(None);
        let p_alpha = st.active_page_id.clone().unwrap();
        st.title_edit = rune::TextEdit::new("Alpha 规范");
        st.flush_edits_to_store();

        st.create_new_page(None);
        let p_beta = st.active_page_id.clone().unwrap();
        st.title_edit = rune::TextEdit::new("Beta 实现");
        st.flush_edits_to_store();

        // 把 Beta 拖入 Alpha 成为子页面
        assert!(st.reorder_or_nest_page(&p_beta, &p_alpha, PageDropZone::Inside));
        assert_eq!(
            st.pages.iter().find(|p| p.id == p_beta).unwrap().parent_id.as_ref(),
            Some(&p_alpha)
        );
        // 禁止把父页面 Alpha 拖进其子页面 Beta（防循环）
        assert!(!st.reorder_or_nest_page(&p_alpha, &p_beta, PageDropZone::Inside));

        // 2) 在 Beta 中输入 `[[Alpha` 触发双向链接候选，插入 `[[Alpha 规范]]`
        st.select_page(&p_beta);
        let b0 = st.active_blocks[0].id.clone();
        if let Some(ed) = st.block_edits.get_mut(&b0) {
            *ed = rune::TextEdit::new("详见 [[Alpha");
        }
        st.flush_edits_to_store();
        assert!(st.wikilink_menu.is_some());
        assert!(st.filtered_wikilink_candidates().iter().any(|p| p.id == p_alpha));
        st.insert_wikilink_to_page(&p_alpha);
        assert!(st.wikilink_menu.is_none());
        assert!(st.active_blocks[0].content.plain_text().contains("[[Alpha 规范]]"));

        // 切到 Alpha 页：反向链接面板必须自动检出 Beta 实现
        st.select_page(&p_alpha);
        assert!(st.active_backlinks.iter().any(|h| h.source_page_id == p_beta));

        // 3) 插入 SimpleTable / Math / Mermaid 并渲染验收
        let ab0 = st.active_blocks[0].id.clone();
        st.slash_menu = Some(crate::state::SlashMenuState {
            block_id: ab0.clone(),
            query: "table".into(),
            selected_idx: 0,
        });
        st.execute_slash_command("table");
        st.table_add_row(&ab0);
        st.table_add_col(&ab0);
        assert!(matches!(
            st.active_blocks.iter().find(|b| b.id == ab0).map(|b| &b.kind),
            Some(BlockKind::SimpleTable { rows, .. }) if rows.len() == 4 && rows[0].len() == 4
        ));

        st.insert_block_after(
            Some(&ab0),
            BlockKind::Math {
                expression: "E = mc^2".into(),
            },
            "E = mc^2",
        );
        let math_id = st.active_blocks.last().unwrap().id.clone();
        st.insert_block_after(
            Some(&math_id),
            BlockKind::Mermaid {
                source: "flowchart TD\n  A --> B".into(),
            },
            "flowchart TD\n  A --> B",
        );
        let mermaid_id = st.active_blocks.last().unwrap().id.clone();

        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);
        assert!(rt.find("page-backlinks-panel").is_some());
        assert!(rt.find(&format!("tbl-blk-{ab0}")).is_some());
        assert!(rt.find(&format!("math-blk-{math_id}")).is_some());
        assert!(rt.find(&format!("mermaid-blk-{mermaid_id}")).is_some());
    }

    #[test]
    fn database_board_drag_filter_sort_persistence_and_col_type_cycle() {
        use runotion_core::{DbViewType, PropertyType, PropertyValue};

        let mut st = AppState::new_in_memory();
        st.apply_template("projects_tasks");
        let db_id = st.active_page_id.clone().unwrap();

        // 1) 筛选与排序持久化：切换筛选与排序后切走页面再切回，状态自动恢复
        st.cycle_db_filter();
        st.toggle_db_sort();
        let saved_filter = st.db_filter_status.clone();
        let saved_sort = st.db_sort_asc;
        assert!(saved_filter.is_some());
        assert_eq!(saved_sort, Some(true));

        let other_page = st
            .pages
            .iter()
            .find(|p| p.id != db_id)
            .unwrap()
            .id
            .clone();
        st.select_page(&other_page);
        st.select_page(&db_id);
        assert_eq!(st.db_filter_status, saved_filter);
        assert_eq!(st.db_sort_asc, saved_sort);

        // 清除筛选后测试看板卡片跨列拖拽改状态
        st.db_filter_status = None;
        st.persist_active_db_view_config();
        let board_vid = st
            .db_views
            .iter()
            .find(|v| v.view_type == DbViewType::Board)
            .unwrap()
            .id
            .clone();
        st.select_db_view(&board_vid);
        let row_id = st.db_query.as_ref().unwrap().rows[0].page.id.clone();
        assert!(st.move_db_card_to_group(&db_id, &row_id, "已完成"));
        let status_prop_id = st
            .db_query
            .as_ref()
            .unwrap()
            .properties
            .iter()
            .find(|p| matches!(p.prop_type, PropertyType::Status | PropertyType::Select))
            .unwrap()
            .id
            .clone();
        let updated_val = st
            .db_query
            .as_ref()
            .unwrap()
            .rows
            .iter()
            .find(|r| r.page.id == row_id)
            .and_then(|r| r.values.get(&status_prop_id));
        assert!(matches!(
            updated_val,
            Some(PropertyValue::Status { value } | PropertyValue::Select { value }) if value == "已完成"
        ));

        // 2) 表头列类型循环切换持久化
        let table_vid = st
            .db_views
            .iter()
            .find(|v| v.view_type == DbViewType::Table)
            .unwrap()
            .id
            .clone();
        st.select_db_view(&table_vid);
        let non_title_prop = st
            .db_query
            .as_ref()
            .unwrap()
            .properties
            .iter()
            .find(|p| p.prop_type != PropertyType::Title)
            .unwrap()
            .clone();
        st.cycle_db_property_type(&db_id, &non_title_prop.id);
        let after_prop = st
            .db_query
            .as_ref()
            .unwrap()
            .properties
            .iter()
            .find(|p| p.id == non_title_prop.id)
            .unwrap();
        assert_ne!(after_prop.prop_type, non_title_prop.prop_type);

        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);
        assert!(rt.find(&format!("db-col-type-{}", non_title_prop.id)).is_some());
    }

    #[test]
    fn ai_reply_insert_to_page_undo_and_copy_buttons_render() {
        let mut st = AppState::new_in_memory();
        st.create_new_page(None);
        let orig_blocks = st.active_blocks.len();

        let sample_reply = "## 架构建议\n- [ ] 拆分模块\n```rust\nfn hello() {}\n```";
        assert_eq!(
            crate::state::blocks::extract_first_code_block(sample_reply).as_deref(),
            Some("fn hello() {}")
        );

        let inserted = st.insert_markdown_reply_to_active_page(sample_reply);
        assert_eq!(inserted, 3);
        assert_eq!(st.active_blocks.len(), orig_blocks + 3);

        // ⌘Z 单步原子撤销必须完整回退所有刚插入的 AI 块
        st.undo();
        assert_eq!(st.active_blocks.len(), orig_blocks);

        // 验证 AI 面板回复气泡渲染「插入当前页」「复制」「复制代码」操作条
        st.ai_mode = AiPanelMode::SidePanel;
        st.ai_messages.push(crate::state::AiChatMessage {
            role: "assistant",
            text: sample_reply.into(),
            streaming: false,
            tool_steps: Vec::new(),
            tools_expanded: false,
            citation_page_ids: Vec::new(),
        });
        let msg_idx = st.ai_messages.len() - 1;
        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);
        assert!(rt.find(&format!("ai-msg-insert-{msg_idx}")).is_some());
        assert!(rt.find(&format!("ai-msg-copy-{msg_idx}")).is_some());
        assert!(rt.find(&format!("ai-msg-copy-code-{msg_idx}")).is_some());
    }

    #[test]
    fn inline_format_file_attachment_custom_cover_and_columns_e2e() {
        use runotion_core::{BlockKind, Id, PageCover};

        let mut st = AppState::new_in_memory();
        st.create_new_page(None);
        let b0 = st.active_blocks[0].id.clone();

        // 1) 行内富文本格式化与切换剥离
        if let Some(ed) = st.block_edits.get_mut(&b0) {
            *ed = rune::TextEdit::new("核心摘要");
        }
        st.focused_block_id = Some(b0.clone());
        assert!(st.toggle_inline_format("**"));
        assert_eq!(st.active_blocks[0].content.plain_text(), "**核心摘要**");
        assert!(st.toggle_inline_format("**"));
        assert_eq!(st.active_blocks[0].content.plain_text(), "核心摘要");

        // 2) 自定义图片封面（PageCover::File）
        let tmp_cover = std::env::temp_dir().join(format!("runotion-cov-{}.png", Id::new()));
        let png = rune::encode_png_rgba8(16, 16, &vec![120u8; 16 * 16 * 4]).unwrap();
        std::fs::write(&tmp_cover, png).unwrap();
        st.set_active_cover_image(&tmp_cover);
        let cov_fid = match st.active_page().and_then(|p| p.cover.clone()) {
            Some(PageCover::File { file_id, .. }) => Some(file_id),
            _ => None,
        };
        assert!(cov_fid.is_some());

        // 3) 文件附件块（BlockKind::File）
        let tmp_doc = std::env::temp_dir().join(format!("runotion-att-{}.txt", Id::new()));
        std::fs::write(&tmp_doc, b"hello attachment").unwrap();
        st.insert_file_block_from_path(Some(&b0), &tmp_doc);
        let file_blk = st
            .active_blocks
            .iter()
            .find(|b| matches!(b.kind, BlockKind::File { .. }))
            .unwrap()
            .clone();
        let file_rel = file_blk.content.plain_text();
        assert!(file_rel.starts_with("media/"));

        // 4) `/columns` 双栏并排块
        st.insert_block_after(Some(&file_blk.id), BlockKind::Paragraph, "/columns");
        let col_host = st.active_blocks.last().unwrap().id.clone();
        st.slash_menu = Some(crate::state::SlashMenuState {
            block_id: col_host.clone(),
            query: "columns".into(),
            selected_idx: 0,
        });
        st.execute_slash_command("columns");
        assert!(
            st.active_blocks
                .iter()
                .filter(|b| matches!(b.kind, BlockKind::Column { .. }))
                .count()
                == 2
        );

        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);
        assert!(rt.find("page-cover").is_some());
        assert!(rt.find("inline-fmt-toolbar").is_some());
        assert!(rt.find(&format!("file-blk-{}", file_blk.id)).is_some());
        assert!(rt.find(&format!("col-list-{col_host}")).is_some());

        // 清理临时测试文件与 media 副本
        let _ = std::fs::remove_file(&tmp_cover);
        let _ = std::fs::remove_file(&tmp_doc);
        let _ = std::fs::remove_file(crate::resolve_standard_data_dir().join(&file_rel));
        if let Some(fid) = cov_fid
            && let Some(rel) = crate::state::media::find_cover_file_rel(&fid)
        {
            let _ = std::fs::remove_file(crate::resolve_standard_data_dir().join(rel));
        }
    }

    #[test]
    fn database_view_management_and_arbitrary_column_sort_persist() {
        use runotion_core::DbViewType;

        let mut st = AppState::new_in_memory();
        st.apply_template("projects_tasks");
        let orig_views = st.db_views.len();

        // 新增一个视图并校验数量增长
        st.add_db_view(DbViewType::Table);
        assert_eq!(st.db_views.len(), orig_views + 1);

        // 按非 Title 列点击排序并验证持久化
        let prop_id = st
            .db_query
            .as_ref()
            .unwrap()
            .properties
            .get(1)
            .unwrap()
            .id
            .clone();
        st.toggle_db_sort_by_property(&prop_id);
        assert_eq!(st.db_sort_prop_id.as_ref(), Some(&prop_id));
        assert_eq!(st.db_sort_asc, Some(true));

        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);
        assert!(rt.find("db-add-view-btn").is_some());
        assert!(rt.find("db-del-view-btn").is_some());
        assert!(rt.find(&format!("db-col-sort-{prop_id}")).is_some());

        // 删除刚新增的自定义视图
        rt.update(|s, _| s.delete_active_db_view());
        assert_eq!(rt.state.db_views.len(), orig_views);
    }

    #[test]
    fn single_page_markdown_export_and_history_rollback_panel() {
        use runotion_core::{BlockKind, Id};

        let mut st = AppState::new_in_memory();
        st.create_new_page(None);
        st.title_edit = rune::TextEdit::new("第6批单页导出");
        let b0 = st.active_blocks[0].id.clone();
        if let Some(ed) = st.block_edits.get_mut(&b0) {
            *ed = rune::TextEdit::new("初始正文");
        }
        st.flush_edits_to_store();

        // 1) 单页 Markdown 渲染与导出 .md 文件
        let md = st.active_page_markdown().unwrap();
        assert!(md.contains("# 第6批单页导出"));
        assert!(md.contains("初始正文"));

        let tmp_dir = std::env::temp_dir().join(format!("runotion-single-md-{}", Id::new()));
        let exported = st.export_active_page_markdown(Some(&tmp_dir)).unwrap();
        assert!(exported.is_file());
        let saved = std::fs::read_to_string(&exported).unwrap();
        assert!(saved.contains("初始正文"));
        let _ = std::fs::remove_dir_all(&tmp_dir);

        // 2) 产生一条可追溯的事务记录，打开可视化版本历史面板并验证 `•••` 浮层按钮
        let n0 = st.active_blocks.len();
        st.insert_block_after(Some(&b0), BlockKind::Todo { checked: false }, "待回滚项");
        assert_eq!(st.active_blocks.len(), n0 + 1);

        st.style_popover_open = true;
        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);
        assert!(rt.find("opt-copy-page-md").is_some());
        assert!(rt.find("opt-export-page-md").is_some());
        assert!(rt.find("opt-open-history").is_some());

        // 点击打开历史版本回滚面板
        rt.click("opt-open-history");
        rt.frame(0.0);
        assert!(rt.state.history_open);
        assert!(rt.find("history-modal").is_some());
        let latest_tx_id = rt.state.recent_tx_records[0].0.id.clone();
        assert!(rt.find(&format!("hist-restore-{latest_tx_id}")).is_some());

        // 点击一键回滚至此变更前
        rt.click(&format!("hist-restore-{latest_tx_id}"));
        rt.frame(0.0);
        assert_eq!(rt.state.active_blocks.len(), n0);
    }
}
