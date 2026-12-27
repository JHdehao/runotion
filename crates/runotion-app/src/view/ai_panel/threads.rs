//! AI 历史会话侧栏、下拉抽屉与快捷提示卡片子模块

use super::effort_label;
use crate::i18n::Locale;
use crate::state::AppState;
use crate::theme::{NotionTheme, radius, ui_ty};
use crate::view::icons::{self, ic, sz};
use rune::{Cursor, El, ScrollSpec, col, el, row, text};

/// 全屏 AI Home 左侧会话栏（桌面端常驻）
pub(super) fn ai_threads_sidebar(s: &AppState, t: &NotionTheme) -> El {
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
            list = list.child(ai_thread_row(s, th, t, false));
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
pub(super) fn ai_threads_dropdown(s: &AppState, t: &NotionTheme) -> El {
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
            rows = rows.child(ai_thread_row(s, th, t, true));
        }
    }

    col()
        .key("ai-threads-dropdown")
        .w_full()
        .fill(t.sidebar)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
        .child(rows)
}

fn ai_thread_row(
    s: &AppState,
    th: &runotion_core::AiThread,
    t: &NotionTheme,
    inline_actions: bool,
) -> El {
    let active = s.ai_thread_persisted && s.ai.thread_id == th.id;
    // 抽屉/移动端无 hover 事件：强制常显删除按钮，并放大触屏点击行高
    let hovered = inline_actions || s.hovered_ai_thread_id.as_ref() == Some(&th.id);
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
        .h(if inline_actions { 38.0 } else { 30.0 })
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
                .size(if inline_actions { 30.0 } else { 22.0 }, if inline_actions { 30.0 } else { 22.0 })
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

pub(super) fn quick_prompt_card(
    key: &'static str,
    title: &str,
    subtitle: String,
    prompt: &'static str,
    t: &NotionTheme,
) -> El {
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
        .on_press(move |st: &mut AppState| st.send_ai_chat(Some(prompt)))
        .child(text(title).font(ui_ty::SIDEBAR_ACTIVE).color(t.ink))
        .child(text(subtitle).font(ui_ty::MICRO).color(t.ink_muted))
}
