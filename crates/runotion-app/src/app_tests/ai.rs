//! AI 面板、模型设置、工具轨迹与回复操作测试（从 `app_tests.rs` 拆出）

use crate::*;
use crate::ai_bridge::AiRuntime;
use crate::state::{AiPanelMode, NavView};
use rune::{Env, Runtime};
use runotion_agent::{ProviderKind, StreamDelta};
use runotion_core::Store;

#[test]
fn ai_threads_persist_switch_and_delete() {
    let mut st = AppState::new_in_memory().unwrap();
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
    let mut st = AppState::new_in_memory().unwrap();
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
    let mut st = AppState::new_in_memory().unwrap();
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
    let mut st = AppState::new_in_memory().unwrap();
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
    let mut st = AppState::new_in_memory().unwrap();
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
fn ai_reply_insert_to_page_undo_and_copy_buttons_render() {
    let mut st = AppState::new_in_memory().unwrap();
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
