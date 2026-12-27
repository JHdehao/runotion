//! Notion AI 三态融合界面：
//! 1. 右下角悬浮闪光按钮 `✦`
//! 2. Floating 气泡窗 ↔ Side Panel 右侧并排面板 ↔ FullHome 全屏 AI 主页（含左侧会话栏）
//! 3. `@` 上下文范围切换 + 可写/只读开关 + 工具轨迹折叠 + Citations 可点击溯源卡片 + 模型设置入口

mod header;
mod messages;
mod threads;


use crate::i18n::Locale;
use crate::state::{AiPanelMode, AiScope, AppState};
use crate::theme::{NotionTheme, radius, ui_ty};
use crate::view::icons::{self, ic, sz};
use threads::{ai_threads_dropdown, ai_threads_sidebar, quick_prompt_card};
use crate::viewport::LayoutMetrics;
use rune::{Cursor, Drag, El, FileDialogOptions, Phase, ScrollSpec, Tx, col, el, row, text, text_input};
use runotion_agent::ReasoningEffort;

pub(super) fn effort_label(effort: ReasoningEffort, locale: Locale) -> &'static str {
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
    let header = header::build_header(s, t, m, full_screen);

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
                            match s.locale {
                                Locale::ZhCn => "检索“Runotion”并附带来源".to_string(),
                                Locale::EnUs => "Search “Runotion” with citations".to_string(),
                            },
                            "Runotion",
                            t,
                        ))
                        .child(quick_prompt_card(
                            "ai-qp-2",
                            s.locale.t("梳理今日待办", "Organize Today's Todos"),
                            s.locale
                                .t(
                                    "整理今日待办并生成行动清单",
                                    "Organize today's todos into an action checklist",
                                )
                                .to_string(),
                            s.locale.t(
                                "帮我梳理今日待办，并按优先级整理成行动清单",
                                "Help me organize today's todos into a prioritized action checklist",
                            ),
                            t,
                        )),
                ),
        );
    }

    feed = messages::append_message_bubbles(s, t, feed);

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
            stick_bottom: true,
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

    // 移动端软键盘收起时，避让底部悬浮胶囊导航岛（精确高出 safe_bottom 的部分 + 12px 呼吸间距）
    let composer_pb = if is_mobile_ai && m.keyboard_inset <= 0.0 {
        crate::view::mobile_dock_clearance_above_safe(m.safe_bottom) + 12.0
    } else {
        12.0
    };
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
        .pt(12.0)
        .pb(composer_pb)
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

