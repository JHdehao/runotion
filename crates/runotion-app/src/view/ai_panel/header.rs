use crate::state::{AiPanelMode, AppState, NavView};
use crate::theme::{NotionTheme, radius, ui_ty};
use crate::view::icons::{self, ic, sz};
use crate::viewport::LayoutMetrics;
use rune::{Cursor, El, el, row, text};

/// 构建 AI 面板顶部栏（移动端 / 嵌入式侧栏 / 桌面气泡或全屏共享）。
pub(super) fn build_header(
    s: &AppState,
    t: &NotionTheme,
    m: &LayoutMetrics,
    full_screen: bool,
) -> El {
    let desktop_full = full_screen && !m.is_mobile();
    let is_embedded_side = !full_screen && !m.is_mobile() && s.ai_mode == AiPanelMode::SidePanel;
    let is_mobile_ai = m.is_mobile();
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
                    .help(if is_mob {
                        s.locale.t("打开/收起侧栏", "Open / Close Sidebar")
                    } else if cfg!(target_os = "macos") {
                        s.locale.t("展开侧栏 (⌘\\)", "Open Sidebar (⌘\\)")
                    } else {
                        s.locale.t("展开侧栏 (Ctrl+\\)", "Open Sidebar (Ctrl+\\)")
                    })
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
                        .on_press(|st: &mut AppState| st.ai_mode = AiPanelMode::Closed)
                        .child(ic(&icons::CLOSE, sz::DESK_ITEM, t.ink_muted)),
                );
        }
    }
    header
}
