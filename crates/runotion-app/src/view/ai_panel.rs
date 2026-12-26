//! Notion AI 三态融合界面：
//! 1. 右下角悬浮闪光按钮 `✦`
//! 2. Floating 气泡窗 ↔ Side Panel 右侧并排面板 ↔ FullHome 全屏 AI 主页（含左侧会话栏）
//! 3. `@` 上下文范围切换 + 可写/只读开关 + 工具轨迹折叠 + Citations 可点击溯源卡片 + 模型设置入口

use crate::i18n::Locale;
use crate::state::{AiPanelMode, AiScope, AppState, NavView};
use crate::theme::{NotionTheme, radius, ui_ty};
use crate::view::icons::{self, ic, sz};
use crate::viewport::LayoutMetrics;
use rune::{Cursor, Drag, El, FileDialogOptions, Phase, ScrollSpec, Tx, col, el, row, text, text_input};
use runotion_agent::ReasoningEffort;

fn effort_label(effort: ReasoningEffort, locale: Locale) -> &'static str {
    match effort {
        ReasoningEffort::Off => locale.t("关闭", "Off"),
        ReasoningEffort::Low => locale.t("低", "Low"),
        ReasoningEffort::Medium => locale.t("中", "Medium"),
        ReasoningEffort::High => locale.t("高", "High"),
    }
}

/// 桌面端右下角 Notion 标志性悬浮闪光 AI 气泡按钮
pub fn floating_ai_fab(s: &AppState, t: &NotionTheme) -> El {
    let active = s.ai_mode != AiPanelMode::Closed;
    el().key("ai-fab")
        .size(46.0, 46.0)
        .radius(radius::PILL)
        .center()
        .fill(if active { t.ai_accent } else { t.surface })
        .border(1.25, t.ai_border)
        .box_shadow(t.ai_glow_shadow())
        .hover(if active { t.ai_accent_hover } else { t.ai_soft })
        .cursor(Cursor::Pointer)
        .help("打开 Runotion AI（浮窗 / 侧栏 / 全屏）")
        .on_press(|st: &mut AppState| {
            st.ai_mode = match st.ai_mode {
                AiPanelMode::Closed => AiPanelMode::Floating,
                AiPanelMode::Floating | AiPanelMode::SidePanel | AiPanelMode::FullHome => {
                    AiPanelMode::Closed
                }
            };
        })
        .child(ic(
            &icons::SPARKLE,
            sz::DESK_FAB,
            if active { t.ai_on_accent } else { t.ai_accent },
        ))
}

/// 统一 AI 对话面板主体（复用于 Floating / SidePanel / FullHome 三态）
pub fn ai_panel_body(s: &AppState, t: &NotionTheme, m: &LayoutMetrics, full_screen: bool) -> El {
    let scope_label = match s.ai_scope {
        AiScope::CurrentPage => {
            let title = s
                .active_page()
                .map(|p| p.title.as_str())
                .filter(|x| !x.is_empty())
                .unwrap_or_else(|| s.locale.t("当前页面", "Current Page"));
            format!("@ {title}")
        }
        AiScope::AllWorkspace => s.locale.t("@ 全库知识", "@ Workspace").to_string(),
    };

    let desktop_full = full_screen && !m.is_mobile();
    let is_embedded_side = !full_screen && !m.is_mobile() && s.ai_mode == AiPanelMode::SidePanel;
    let is_mobile_ai = m.is_mobile();
    let show_threads_sidebar = desktop_full && s.ai_threads_sidebar_open;
    let show_inline_history_drawer = !desktop_full && s.ai_threads_drawer_open;
    let history_active = if desktop_full {
        s.ai_threads_sidebar_open
    } else {
        s.ai_threads_drawer_open
    };
    let current_thread_title = s
        .ai_threads
        .iter()
        .find(|th| th.id == s.ai.thread_id)
        .map(|th| th.title.as_str())
        .filter(|title| !title.trim().is_empty())
        .unwrap_or_else(|| s.locale.t("新的 AI 对话", "New AI chat"));

    let mut header = row()
        .w_full()
        .h(if is_mobile_ai { 50.0 } else { 44.0 })
        .px(if is_embedded_side || is_mobile_ai { 12.0 } else { 14.0 })
        .gap(4.0)
        .center_y();
    if !is_embedded_side && !is_mobile_ai {
        header = header.border_sides([0.0, 0.0, 1.0, 0.0], t.border);
    }

    if is_mobile_ai {
        // Notion iOS 手机端 AI 顶栏：极简 3 件套（左侧「✦ 新的 AI 对话 ∨」切历史，右侧仅 + 新建与 ⚙ 设置）
        header = header
            .child(
                row()
                    .key("ai-threads-toggle")
                    .h(38.0)
                    .px(8.0)
                    .gap(8.0)
                    .center_y()
                    .shrink()
                    .min_w(0.0)
                    .radius(radius::MD)
                    .fill(if history_active {
                        t.ai_soft
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .on_press(|st: &mut AppState| {
                        st.ai_threads_drawer_open = !st.ai_threads_drawer_open;
                    })
                    .child(
                        el().size(28.0, 28.0)
                            .radius(radius::PILL)
                            .fill(t.surface_subtle)
                            .border(1.0, t.border)
                            .center()
                            .child(ic(&icons::SPARKLE, 16.0, t.ai_accent)),
                    )
                    .child(
                        text(current_thread_title)
                            .font(ui_ty::WORKSPACE)
                            .color(t.ink)
                            .truncate()
                            .shrink(),
                    )
                    .child(ic(
                        &icons::CHEVRON_DOWN,
                        sz::MOB_CHEVRON,
                        if history_active { t.ink } else { t.ink_muted },
                    )),
            )
            .child(el().grow(1.0))
            .child(
                el().key("ai-new-thread")
                    .size(38.0, 38.0)
                    .radius(radius::SM)
                    .center()
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .on_press(|st: &mut AppState| st.start_new_ai_thread())
                    .child(ic(&icons::PLUS, sz::MOB_NAV, t.ink_secondary)),
            )
            .child(
                el().key("ai-settings-btn")
                    .size(38.0, 38.0)
                    .radius(radius::SM)
                    .center()
                    .fill(if s.ai_settings_open {
                        t.ai_soft
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .on_press(|st: &mut AppState| st.open_ai_settings())
                    .child(ic(
                        &icons::SETTINGS,
                        sz::MOB_NAV,
                        if s.ai_settings_open {
                            t.ai_accent
                        } else {
                            t.ink_muted
                        },
                    )),
            );
    } else if is_embedded_side {
        // 嵌入式右侧 AI 顶栏（对齐 Notion 1:1：无底线融入画布，左侧「✦ 新的 AI 对话 ∨」即历史切换，右侧极简纯图标）
        header = header
            .child(
                row()
                    .key("ai-threads-toggle")
                    .h(30.0)
                    .px(6.0)
                    .gap(7.0)
                    .center_y()
                    .shrink()
                    .min_w(0.0)
                    .radius(radius::SM)
                    .fill(if history_active {
                        t.ai_soft
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .help(s.locale.t("切换近期 AI 对话", "Switch recent AI chats"))
                    .on_press(|st: &mut AppState| {
                        st.ai_threads_drawer_open = !st.ai_threads_drawer_open;
                    })
                    .child(
                        el().size(24.0, 24.0)
                            .radius(radius::PILL)
                            .fill(t.surface_subtle)
                            .border(1.0, t.border)
                            .center()
                            .child(ic(&icons::SPARKLE, 14.5, t.ai_accent)),
                    )
                    .child(
                        text(current_thread_title)
                            .font(ui_ty::SIDEBAR_ACTIVE)
                            .color(t.ink)
                            .truncate()
                            .shrink(),
                    )
                    .child(ic(
                        &icons::CHEVRON_DOWN,
                        sz::DESK_CHEVRON,
                        if history_active {
                            t.ink
                        } else {
                            t.ink_muted
                        },
                    )),
            )
            .child(el().grow(1.0))
            .child(
                el().key("ai-new-thread")
                    .size(28.0, 28.0)
                    .radius(radius::SM)
                    .center()
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .help(s.locale.t("开启新对话", "New chat"))
                    .on_press(|st: &mut AppState| st.start_new_ai_thread())
                    .child(ic(&icons::PLUS, sz::DESK_ACTION, t.ink_muted)),
            )
            .child(
                el().key("ai-settings-btn")
                    .size(28.0, 28.0)
                    .radius(radius::SM)
                    .center()
                    .fill(if s.ai_settings_open {
                        t.ai_soft
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .help(s.locale.t("AI 模型与代理设置", "AI & Provider Settings"))
                    .on_press(|st: &mut AppState| st.open_ai_settings())
                    .child(ic(
                        &icons::SETTINGS,
                        sz::DESK_ACTION,
                        if s.ai_settings_open {
                            t.ai_accent
                        } else {
                            t.ink_muted
                        },
                    )),
            )
            .child(
                el().key("ai-mode-switch")
                    .size(28.0, 28.0)
                    .radius(radius::SM)
                    .center()
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .help(s.locale.t("切换为浮窗", "Switch to floating window"))
                    .on_press(|st: &mut AppState| st.ai_mode = AiPanelMode::Floating)
                    .child(ic(&icons::FLOAT_WINDOW, sz::DESK_ITEM, t.ink_muted)),
            )
            .child(
                el().key("ai-to-full")
                    .size(28.0, 28.0)
                    .radius(radius::SM)
                    .center()
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .help(s.locale.t("全屏打开 AI 主页", "Open full-screen AI"))
                    .on_press(|st: &mut AppState| {
                        st.ai_mode = AiPanelMode::Closed;
                        st.navigate_to_view(NavView::AiHome);
                    })
                    .child(ic(&icons::MAXIMIZE, sz::DESK_ITEM, t.ink_muted)),
            )
            .child(
                el().key("ai-panel-close")
                    .size(28.0, 28.0)
                    .radius(radius::SM)
                    .center()
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .help(s.locale.t("收起 AI 侧栏", "Close AI sidebar"))
                    .on_press(|st: &mut AppState| st.ai_mode = AiPanelMode::Closed)
                    .child(crate::view::right_sidebar_toggle_icon(t.ink_muted)),
            );
    } else {
        // 移动端全屏 AI 主页，或桌面端全屏且主侧栏与近期对话栏均已关闭时：提供框框展开主侧栏按钮
        if full_screen && (m.is_mobile() || (!s.sidebar_open && !s.ai_threads_sidebar_open)) {
            let is_mob = m.is_mobile();
            header = header.child(
                el().key("ai-open-sb")
                    .size(28.0, 28.0)
                    .radius(radius::SM)
                    .center()
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .help("展开侧栏 (⌘\\)")
                    .on_press(move |st: &mut AppState| {
                        if is_mob {
                            st.mobile_drawer_open = !st.mobile_drawer_open;
                        } else {
                            st.sidebar_open = true;
                        }
                    })
                    .child(crate::view::sidebar_toggle_icon(t.ink_secondary)),
            );
        }

        let history_color = if history_active {
            t.ai_accent
        } else {
            t.ink_secondary
        };

        header = header
            .child(ic(&icons::SPARKLE, sz::DESK_ACTION, t.ai_accent))
            .child(
                text("Runotion AI")
                    .font(ui_ty::WORKSPACE)
                    .color(t.ink)
                    .truncate()
                    .grow(1.0)
                    .shrink(),
            )
            .child(
                el().key("ai-new-thread")
                    .size(28.0, 28.0)
                    .radius(radius::SM)
                    .center()
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .help("开启新对话")
                    .on_press(|st: &mut AppState| st.start_new_ai_thread())
                    .child(ic(&icons::PLUS, sz::DESK_ACTION, t.ink_secondary)),
            )
            // 历史对话时钟图标统一放在右侧：全屏模式下点击直接开/关左侧近期对话栏，非全屏模式开/关下拉列表
            .child(
                row()
                    .key("ai-threads-toggle")
                    .h(28.0)
                    .px(7.0)
                    .gap(4.0)
                    .radius(radius::SM)
                    .center_y()
                    .fill(if history_active {
                        t.ai_soft
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .help(if desktop_full {
                        "打开/收起近期对话侧栏"
                    } else {
                        "查看近期 AI 对话历史"
                    })
                    .on_press(move |st: &mut AppState| {
                        if desktop_full {
                            st.ai_threads_sidebar_open = !st.ai_threads_sidebar_open;
                        } else {
                            st.ai_threads_drawer_open = !st.ai_threads_drawer_open;
                        }
                    })
                    .child(ic(&icons::CLOCK, sz::DESK_ITEM, history_color))
                    .child(if s.ai_threads.is_empty() {
                        el()
                    } else {
                        text(format!("{}", s.ai_threads.len()))
                            .font(ui_ty::MICRO)
                            .color(history_color)
                    }),
            );

        header = header.child(
            el().key("ai-settings-btn")
                .size(28.0, 28.0)
                .radius(radius::SM)
                .center()
                .fill(if s.ai_settings_open {
                    t.ai_soft
                } else {
                    rune::Color::TRANSPARENT
                })
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .help("AI 模型与代理设置")
                .on_press(|st: &mut AppState| st.open_ai_settings())
                .child(ic(
                    &icons::SETTINGS,
                    sz::DESK_ACTION,
                    if s.ai_settings_open {
                        t.ai_accent
                    } else {
                        t.ink_muted
                    },
                )),
        );

        if full_screen {
            let back_label = if s.active_page_id.is_some() {
                s.locale.t("← 返回页面", "← Back to Page")
            } else {
                s.locale.t("← 返回主页", "← Back to Home")
            };
            header = header.child(
                el().key("ai-back-main")
                    .h(28.0)
                    .px(9.0)
                    .radius(radius::SM)
                    .center()
                    .fill(t.surface_subtle)
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .help("退出全屏 AI，返回主工作区")
                    .on_press(|st: &mut AppState| {
                        let target = if st.active_page_id.is_some() {
                            NavView::Page
                        } else {
                            NavView::Home
                        };
                        st.navigate_to_view(target);
                    })
                    .child(text(back_label).font(ui_ty::MICRO).color(t.ink_secondary)),
            );
        }

        if !full_screen && !m.is_mobile() {
            header = header
                .child(
                    el().key("ai-mode-switch")
                        .size(28.0, 28.0)
                        .radius(radius::SM)
                        .center()
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .help(s.locale.t("嵌入右侧边栏", "Dock to right sidebar"))
                        .on_press(|st: &mut AppState| st.ai_mode = AiPanelMode::SidePanel)
                        .child(crate::view::right_sidebar_toggle_icon(t.ink_muted)),
                )
                .child(
                    el().key("ai-to-full")
                        .size(28.0, 28.0)
                        .radius(radius::SM)
                        .center()
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .help("全屏打开 AI 主页")
                        .on_press(|st: &mut AppState| {
                            st.nav_view = NavView::AiHome;
                            st.ai_mode = AiPanelMode::Closed;
                        })
                        .child(ic(&icons::MAXIMIZE, sz::DESK_ITEM, t.ink_muted)),
                )
                .child(
                    el().key("ai-panel-close")
                        .size(28.0, 28.0)
                        .radius(radius::SM)
                        .center()
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.ai_mode = AiPanelMode::Closed)
                        .child(ic(&icons::CLOSE, sz::DESK_ITEM, t.ink_muted)),
                );
        }
    }

    // 消息列表区（严格 w_full + shrink + min_w(0.0) 防止长中文单行撑破 368px 面板）
    let panel_max_w = if desktop_full {
        720.0
    } else {
        s.ai_panel_width.max(368.0)
    };
    let mut feed = col()
        .w_full()
        .shrink()
        .min_w(0.0)
        .max_w(panel_max_w)
        .px(if desktop_full { 24.0 } else { 12.0 })
        .py(if desktop_full { 24.0 } else { 14.0 })
        .gap(14.0);

    if full_screen && s.ai_messages.len() <= 1 {
        feed = feed.child(
            col()
                .w_full()
                .pt(24.0)
                .pb(12.0)
                .gap(8.0)
                .child(
                    text(s.locale.t(
                        "✦ 今天想用 AI 做什么？",
                        "✦ What would you like to do with AI today?",
                    ))
                    .font(ui_ty::AI_HERO)
                    .color(t.ink),
                )
                .child(
                    text(s.locale.t(
                        "你的本地知识库已实时索引，AI 可直接检索、总结并自主编排你的页面。",
                        "Your local knowledge base is indexed in real time. AI can search, summarize, and organize your pages.",
                    ))
                    .font(ui_ty::SIDEBAR_ITEM)
                    .color(t.ink_muted)
                    .wrap(),
                )
                .child(
                    row()
                        .w_full()
                        .pt(8.0)
                        .gap(8.0)
                        .child(quick_prompt_card(
                            "ai-qp-1",
                            s.locale.t("检索全库要点", "Search Workspace Key Points"),
                            "Runotion",
                            t,
                            s.locale,
                        ))
                        .child(quick_prompt_card(
                            "ai-qp-2",
                            s.locale.t("梳理今日待办", "Organize Today's Todos"),
                            "重要",
                            t,
                            s.locale,
                        )),
                ),
        );
    }

    for (idx, msg) in s.ai_messages.iter().enumerate() {
        let is_user = msg.role == "user";
        let mut bubble = col()
            .key(format!("ai-msg-{idx}"))
            .w_full()
            .shrink()
            .min_w(0.0)
            .gap(6.0);

        if !msg.tool_steps.is_empty() {
            let last_step = msg
                .tool_steps
                .last()
                .map(String::as_str)
                .unwrap_or("已执行操作");
            let summary = if msg.streaming {
                format!("正在执行 · {last_step}")
            } else {
                format!("已执行 {} 步操作 · {last_step}", msg.tool_steps.len())
            };
            let arrow = if msg.tools_expanded { "▾" } else { "▸" };
            let mut trace_box = col()
                .key(format!("ai-tools-box-{idx}"))
                .w_full()
                .shrink()
                .min_w(0.0)
                .radius(radius::SM)
                .fill(t.surface_subtle)
                .border(1.0, t.border)
                .child(
                    row()
                        .key(format!("ai-tools-toggle-{idx}"))
                        .w_full()
                        .px(10.0)
                        .py(6.0)
                        .gap(6.0)
                        .center_y()
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(move |st: &mut AppState| st.toggle_ai_message_tools(idx))
                        .child(text(arrow).font(ui_ty::MICRO).color(t.ai_accent))
                        .child(
                            text(summary)
                                .font(ui_ty::MICRO)
                                .color(t.ink_secondary)
                                .truncate()
                                .grow(1.0)
                                .shrink(),
                        ),
                );
            if msg.tools_expanded {
                let mut steps = col()
                    .w_full()
                    .px(10.0)
                    .pt(2.0)
                    .pb(7.0)
                    .gap(3.0)
                    .border_sides([1.0, 0.0, 0.0, 0.0], t.divider);
                for (s_idx, step) in msg.tool_steps.iter().enumerate() {
                    let is_err = step.starts_with('✗');
                    steps = steps.child(
                        text(format!("{}. {step}", s_idx + 1))
                            .font(ui_ty::MICRO)
                            .color(if is_err { t.danger } else { t.ink_muted })
                            .truncate(),
                    );
                }
                trace_box = trace_box.child(steps);
            }
            bubble = bubble.child(trace_box);
        }

        let body_el = if is_user {
            text(msg.text.as_str())
                .font(ui_ty::MD_BODY)
                .color(t.ink)
                .w_full()
                .wrap()
        } else {
            crate::view::markdown::render_markdown(msg.text.as_str(), t)
        };

        bubble = bubble.child(
            col()
                .w_full()
                .shrink()
                .min_w(0.0)
                .px(12.0)
                .py(10.0)
                .radius(radius::MD)
                .fill(if is_user { t.surface_subtle } else { t.ai_soft })
                .child(body_el),
        );

        // Citations 可点击来源芯片
        if !msg.citation_page_ids.is_empty() {
            let mut cite_row = row().w_full().gap(6.0);
            for (c_idx, (pid, title)) in msg.citation_page_ids.iter().enumerate() {
                let target = pid.clone();
                cite_row = cite_row.child(
                    el().key(format!("cite-{idx}-{c_idx}"))
                        .px(8.0)
                        .py(4.0)
                        .radius(radius::PILL)
                        .fill(t.surface)
                        .border(1.0, t.ai_border)
                        .hover(t.ai_soft)
                        .cursor(Cursor::Pointer)
                        .on_press(move |st: &mut AppState| st.select_page(&target))
                        .child(
                            text(format!("[{}] {title}", c_idx + 1))
                                .font(ui_ty::MICRO)
                                .color(t.ai_accent),
                        ),
                );
            }
            bubble = bubble.child(cite_row);
        }

        feed = feed.child(bubble);
    }

    let mut scroll = col()
        .key(if full_screen {
            "ai-home-scroll"
        } else {
            "ai-panel-scroll"
        })
        .w_full()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    if full_screen {
        scroll = scroll.center_y();
    }
    let scroll = scroll.child(feed);

    // 底部输入框 + 附件胶囊 + `@` 上下文范围 + 模型/思考强度入口
    let chat_running = s.ai.is_chat_running();
    let effort_tag = effort_label(s.ai.route.reasoning_effort, s.locale);
    let model_pill_text = if chat_running {
        format!("{} · …", s.ai.route_label)
    } else if desktop_full {
        match s.locale {
            Locale::ZhCn => format!("{} · 思考:{}", s.ai.route_label, effort_tag),
            Locale::EnUs => format!("{} · Reasoning:{}", s.ai.route_label, effort_tag),
        }
    } else {
        s.ai.route_label.clone()
    };

    let mut composer_box = col()
        .w_full()
        .px(10.0)
        .py(10.0)
        .gap(8.0)
        .radius(radius::LG)
        .fill(t.surface)
        .border(1.25, t.ai_border);

    // 已附加文件胶囊条
    if !s.ai_attachments.is_empty() {
        let mut att_row = row().w_full().gap(6.0).center_y();
        for att in &s.ai_attachments {
            let aid = att.id.clone();
            att_row = att_row.child(
                row()
                    .key(format!("ai-att-{}", att.id))
                    .h(24.0)
                    .max_w(180.0)
                    .shrink()
                    .min_w(0.0)
                    .px(8.0)
                    .gap(5.0)
                    .center_y()
                    .radius(radius::SM)
                    .fill(t.surface_subtle)
                    .border(1.0, t.border)
                    .child(ic(&icons::FILE_TEXT, sz::DESK_CHEVRON, t.ink_muted))
                    .child(
                        text(att.name.as_str())
                            .font(ui_ty::MICRO)
                            .color(t.ink)
                            .truncate()
                            .grow(1.0)
                            .shrink(),
                    )
                    .child(
                        el().key(format!("ai-att-rm-{}", att.id))
                            .size(18.0, 18.0)
                            .radius(radius::XS)
                            .center()
                            .hover(t.hover)
                            .cursor(Cursor::Pointer)
                            .on_press(move |st: &mut AppState| st.remove_ai_attachment(&aid))
                            .child(ic(&icons::CLOSE, 13.0, t.ink_muted)),
                    ),
            );
        }
        composer_box = composer_box.child(att_row);
    }

    composer_box = composer_box
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .center_y()
                .child(
                    el().key("ai-scope-toggle")
                        .h(22.0)
                        .max_w(if desktop_full { 220.0 } else { 132.0 })
                        .shrink()
                        .min_w(0.0)
                        .px(8.0)
                        .radius(radius::PILL)
                        .center()
                        .fill(t.ai_soft)
                        .hover(t.ai_badge_bg)
                        .cursor(Cursor::Pointer)
                        .help(s.locale.t(
                            "切换上下文范围（当前页 / 全库知识）",
                            "Switch context scope (Current Page / Workspace)",
                        ))
                        .on_press(|st: &mut AppState| {
                            st.ai_scope = match st.ai_scope {
                                AiScope::CurrentPage => AiScope::AllWorkspace,
                                AiScope::AllWorkspace => AiScope::CurrentPage,
                            };
                        })
                        .child(
                            text(scope_label)
                                .font(ui_ty::MICRO)
                                .color(t.ai_accent)
                                .truncate(),
                        ),
                )
                .child(
                    row()
                        .key("ai-writes-toggle")
                        .h(24.0)
                        .px(8.0)
                        .gap(4.0)
                        .radius(radius::PILL)
                        .center_y()
                        .fill(if s.ai.allow_writes {
                            t.surface_subtle
                        } else {
                            t.danger_soft
                        })
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .help("切换 AI 是否允许直接修改页面")
                        .on_press(|st: &mut AppState| st.toggle_ai_allow_writes())
                        .child(ic(
                            if s.ai.allow_writes {
                                &icons::PEN_LINE
                            } else {
                                &icons::EYE
                            },
                            13.0,
                            if s.ai.allow_writes {
                                t.ink_secondary
                            } else {
                                t.danger
                            },
                        ))
                        .child(
                            text(if s.ai.allow_writes {
                                s.locale.t("可写", "Write")
                            } else {
                                s.locale.t("只读", "Read-only")
                            })
                            .font(ui_ty::MICRO)
                            .color(if s.ai.allow_writes {
                                t.ink_secondary
                            } else {
                                t.danger
                            }),
                        ),
                )
                .child(el().grow(1.0).shrink().min_w(0.0))
                .child(
                    el().key("ai-route-pill")
                        .h(22.0)
                        .max_w(if desktop_full { 210.0 } else { 126.0 })
                        .shrink()
                        .min_w(0.0)
                        .px(6.0)
                        .radius(radius::SM)
                        .center()
                        .fill(if s.ai_model_picker_open {
                            t.ai_soft
                        } else {
                            rune::Color::TRANSPARENT
                        })
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .help(match s.locale {
                            Locale::ZhCn => format!(
                                "选择模型与思考强度（当前：{} · 思考:{}）",
                                s.ai.route_full_label, effort_tag
                            ),
                            Locale::EnUs => format!(
                                "Choose model & reasoning (current: {} · Reasoning:{})",
                                s.ai.route_full_label, effort_tag
                            ),
                        })
                        .on_press(|st: &mut AppState| st.open_ai_model_picker())
                        .child(
                            text(model_pill_text)
                                .font(ui_ty::MICRO)
                                .color(if chat_running || s.ai_model_picker_open {
                                    t.ai_accent
                                } else {
                                    t.ink_muted
                                })
                                .truncate(),
                        ),
                ),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    el().key("ai-attach-file")
                        .size(
                            if is_mobile_ai { 34.0 } else { 28.0 },
                            if is_mobile_ai { 34.0 } else { 28.0 },
                        )
                        .radius(radius::SM)
                        .center()
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .help(s.locale.t(
                            "上传文件作为对话上下文",
                            "Attach a file as chat context",
                        ))
                        .on_press(|st: &mut AppState, tx: &mut Tx| {
                            let title = st
                                .locale
                                .t(
                                    "选择文件附加给 Runotion AI",
                                    "Choose a file to attach to Runotion AI",
                                )
                                .to_string();
                            let opts = FileDialogOptions {
                                title,
                                ..Default::default()
                            };
                            tx.open_file(opts, |st: &mut AppState, res, _| match res {
                                Ok(Some(path)) => st.attach_ai_file_path(&path),
                                Ok(None) => {}
                                Err(e) => {
                                    st.status_toast = Some(match st.locale {
                                        Locale::ZhCn => format!("无法打开文件选择器：{e}"),
                                        Locale::EnUs => format!("Unable to open file picker: {e}"),
                                    });
                                }
                            });
                        })
                        .child(ic(
                            &icons::PLUS,
                            if is_mobile_ai {
                                sz::MOB_ITEM
                            } else {
                                sz::DESK_ACTION
                            },
                            t.ink_secondary,
                        )),
                )
                .child(
                    el().grow(1.0).shrink().min_w(0.0).child(
                        text_input(&s.ai_input, ui_ty::MD_BODY)
                            .key("ai-chat-input")
                            .label(s.locale.t(
                                "向 Runotion AI 提问或下达指令",
                                "Ask Runotion AI anything or give a command",
                            ))
                            .placeholder(
                                s.locale.t(
                                    "问任何问题，或点击左侧 + 上传文件...",
                                    "Ask anything, or click + to attach a file...",
                                ),
                                t.ink_placeholder,
                            )
                            .color(t.ink)
                            .w_full()
                            .min_h(26.0)
                            .py(3.0)
                            .px(2.0)
                            .on_edit(|st: &mut AppState| &mut st.ai_input)
                            .on_submit(|st: &mut AppState, _tx| st.send_ai_chat(None)),
                    ),
                )
                .child(if chat_running {
                    let btn_sz = if is_mobile_ai { 34.0 } else { 30.0 };
                    el().key("ai-stop-btn")
                        .size(btn_sz, btn_sz)
                        .radius(radius::PILL)
                        .center()
                        .fill(t.ai_accent)
                        .hover(t.ai_accent_hover)
                        .cursor(Cursor::Pointer)
                        .help(s.locale.t("停止生成", "Stop generating"))
                        .on_press(|st: &mut AppState| st.stop_ai())
                        .child(ic(&icons::STOP_SQUARE, 13.0, t.ai_on_accent))
                } else {
                    let btn_sz = if is_mobile_ai { 34.0 } else { 30.0 };
                    el().key("ai-send-btn")
                        .size(btn_sz, btn_sz)
                        .radius(radius::PILL)
                        .center()
                        .fill(t.ai_accent)
                        .hover(t.ai_accent_hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.send_ai_chat(None))
                        .child(ic(
                            &icons::ARROW_UP,
                            if is_mobile_ai { 19.0 } else { 17.0 },
                            t.ai_on_accent,
                        ))
                }),
        );

    let composer = col()
        .w_full()
        .shrink()
        .min_w(0.0)
        .max_w(if full_screen {
            720.0
        } else {
            s.ai_panel_width.max(368.0)
        })
        .px(12.0)
        .py(12.0)
        .gap(8.0)
        .child(composer_box);

    let mut chat_col = col()
        .key("ai-chat-col")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .fill(if full_screen || is_embedded_side {
            t.canvas
        } else {
            t.surface
        })
        .child(header);

    if show_inline_history_drawer {
        chat_col = chat_col.child(ai_threads_dropdown(s, t));
    }

    let chat_col = chat_col
        .child(scroll)
        .child(col().w_full().center_y().child(composer));

    if show_threads_sidebar {
        row()
            .w_full()
            .h_full()
            .fill(t.canvas)
            .child(ai_threads_sidebar(s, t))
            .child(crate::view::resize_divider(
                "resize-ai-threads",
                t,
                |st: &mut AppState, d: &mut Drag, _tx| match d.phase {
                    Phase::Down => {
                        d.data = st.ai_threads_width;
                        st.resizing_panel = true;
                    }
                    Phase::Move => {
                        st.ai_threads_width = (d.data + d.dx).clamp(180.0, 340.0);
                    }
                    Phase::Up => {
                        st.resizing_panel = false;
                        st.ai_threads_width = (d.data + d.dx).clamp(180.0, 340.0);
                        st.persist_panel_widths();
                    }
                },
            ))
            .child(chat_col)
    } else {
        chat_col
    }
}

/// 全屏 AI Home 左侧会话栏（桌面端常驻）
fn ai_threads_sidebar(s: &AppState, t: &NotionTheme) -> El {
    let mut list = col()
        .key("ai-threads-list")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .px(6.0)
        .py(6.0)
        .gap(2.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });

    if s.ai_threads.is_empty() {
        list = list.child(
            el().w_full().px(10.0).py(18.0).child(
                text(s.locale.t(
                    "暂无历史对话，发送首条消息后自动保存",
                    "No chat history yet. Chats are saved after your first message.",
                ))
                .font(ui_ty::MICRO)
                    .color(t.ink_muted)
                    .wrap(),
            ),
        );
    } else {
        for th in &s.ai_threads {
            list = list.child(ai_thread_row(s, th, t));
        }
    }

    let mut sb_head = row()
        .w_full()
        .h(44.0)
        .px(10.0)
        .gap(6.0)
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.border);

    if !s.sidebar_open {
        sb_head = sb_head.child(
            el().key("ai-open-sb")
                .size(26.0, 26.0)
                .radius(radius::SM)
                .center()
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .help("展开主侧栏 (⌘\\)")
                .on_press(|st: &mut AppState| {
                    st.sidebar_open = true;
                })
                .child(crate::view::sidebar_toggle_icon(t.ink_secondary)),
        );
    }

    sb_head = sb_head
        .child(
            text(s.locale.t("近期对话", "Recent Chats"))
                .font(ui_ty::SIDEBAR_SECTION)
                .color(t.ink_muted)
                .grow(1.0),
        )
        .child(
            el().key("ai-sb-new")
                .h(24.0)
                .px(8.0)
                .radius(radius::SM)
                .center()
                .fill(t.ai_soft)
                .hover(t.ai_badge_bg)
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| st.start_new_ai_thread())
                .child(
                    text(s.locale.t("+ 新对话", "+ New Chat"))
                        .font(ui_ty::MICRO)
                        .color(t.ai_accent),
                ),
        );

    col()
        .key("ai-threads-sidebar")
        .w(s.ai_threads_width)
        .h_full()
        .fill(t.sidebar)
        .border_sides([0.0, 1.0, 0.0, 0.0], t.border)
        .child(sb_head)
        .child(list)
        .child(
            el().key("ai-sb-model-card")
                .w_full()
                .px(10.0)
                .py(10.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], t.divider)
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .help(match s.locale {
                    Locale::ZhCn => format!(
                        "选择模型与思考强度（当前：{} · 思考:{}）",
                        s.ai.route_full_label,
                        effort_label(s.ai.route.reasoning_effort, s.locale)
                    ),
                    Locale::EnUs => format!(
                        "Choose model & reasoning (current: {} · Reasoning:{})",
                        s.ai.route_full_label,
                        effort_label(s.ai.route.reasoning_effort, s.locale)
                    ),
                })
                .on_press(|st: &mut AppState| st.open_ai_model_picker())
                .child(
                    col()
                        .w_full()
                        .gap(2.0)
                        .child(
                            text(match s.locale {
                                Locale::ZhCn => format!(
                                    "当前模型 · 思考:{}",
                                    effort_label(s.ai.route.reasoning_effort, s.locale)
                                ),
                                Locale::EnUs => format!(
                                    "Current model · Reasoning:{}",
                                    effort_label(s.ai.route.reasoning_effort, s.locale)
                                ),
                            })
                            .font(ui_ty::MICRO)
                            .color(t.ink_muted),
                        )
                        .child(
                            text(s.ai.route_label.as_str())
                                .font(ui_ty::CAPTION)
                                .color(t.ink)
                                .truncate(),
                        ),
                ),
        )
}

/// Floating / SidePanel / 移动端内嵌展开的近期对话面板
fn ai_threads_dropdown(s: &AppState, t: &NotionTheme) -> El {
    let mut rows = col()
        .w_full()
        .max_h(176.0)
        .px(6.0)
        .py(6.0)
        .gap(2.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });

    if s.ai_threads.is_empty() {
        rows = rows.child(
            el().w_full().py(14.0).center().child(
                text(s.locale.t("暂无已保存的历史对话", "No saved chats yet"))
                    .font(ui_ty::MICRO)
                    .color(t.ink_muted),
            ),
        );
    } else {
        for th in &s.ai_threads {
            rows = rows.child(ai_thread_row(s, th, t));
        }
    }

    col()
        .key("ai-threads-dropdown")
        .w_full()
        .fill(t.sidebar)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
        .child(rows)
}

fn ai_thread_row(s: &AppState, th: &runotion_core::AiThread, t: &NotionTheme) -> El {
    let active = s.ai_thread_persisted && s.ai.thread_id == th.id;
    let hovered = s.hovered_ai_thread_id.as_ref() == Some(&th.id);
    let tid_open = th.id.clone();
    let tid_del = th.id.clone();
    let tid_hover = th.id.clone();
    let title = if th.title.is_empty() {
        s.locale.t("未命名对话", "Untitled Chat")
    } else {
        th.title.as_str()
    };

    let mut row_el = row()
        .key(format!("ai-th-{}", th.id))
        .w_full()
        .h(30.0)
        .px(8.0)
        .gap(6.0)
        .center_y()
        .radius(radius::MD)
        .fill(if active {
            t.ai_soft
        } else {
            rune::Color::TRANSPARENT
        })
        .hover(t.hover)
        .cursor(Cursor::Pointer)
        .on_press(move |st: &mut AppState| st.select_ai_thread(&tid_open))
        .on_hover_change(move |st: &mut AppState, entered, _tx| {
            if entered {
                st.hovered_ai_thread_id = Some(tid_hover.clone());
            } else if st.hovered_ai_thread_id.as_ref() == Some(&tid_hover) {
                st.hovered_ai_thread_id = None;
            }
        })
        .child(ic(
            &icons::SPARKLE,
            sz::DESK_SM,
            if active { t.ai_accent } else { t.ink_muted },
        ))
        .child(
            text(title)
                .font(if active {
                    ui_ty::SIDEBAR_ACTIVE
                } else {
                    ui_ty::SIDEBAR_ITEM
                })
                .color(if active { t.ink } else { t.ink_secondary })
                .truncate()
                .grow(1.0)
                .shrink(),
        );

    if hovered {
        row_el = row_el.child(
            el().key(format!("ai-th-del-{}", th.id))
                .size(22.0, 22.0)
                .radius(radius::XS)
                .center()
                .hover(t.danger_soft)
                .help("删除对话")
                .on_press(move |st: &mut AppState| st.delete_ai_thread(&tid_del))
                .child(ic(&icons::CLOSE, sz::DESK_CHEVRON, t.ink_muted)),
        );
    }

    row_el
}

fn quick_prompt_card(
    key: &'static str,
    title: &str,
    query: &'static str,
    t: &NotionTheme,
    locale: Locale,
) -> El {
    let sub = match locale {
        Locale::ZhCn => format!("检索“{query}”并附带来源"),
        Locale::EnUs => format!("Search “{query}” with citations"),
    };
    col()
        .key(key)
        .grow(1.0)
        .shrink()
        .px(12.0)
        .py(12.0)
        .gap(4.0)
        .radius(radius::MD)
        .fill(t.surface)
        .border(1.0, t.border)
        .hover(t.ai_soft)
        .cursor(Cursor::Pointer)
        .on_press(move |st: &mut AppState| st.send_ai_chat(Some(query)))
        .child(text(title).font(ui_ty::SIDEBAR_ACTIVE).color(t.ink))
        .child(text(sub).font(ui_ty::MICRO).color(t.ink_muted))
}
