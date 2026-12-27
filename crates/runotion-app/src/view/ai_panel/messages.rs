//! AI 消息对话流渲染子模块（含思考轨迹折叠、引用来源芯片、一键插入当前页与复制操作条）

use crate::state::AppState;
use crate::theme::{NotionTheme, radius, ui_ty};
use rune::{Cursor, El, Tx, col, el, row, text};

pub(super) fn append_message_bubbles(
    s: &AppState,
    t: &NotionTheme,
    mut feed: El,
) -> El {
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
            // 来源芯片放入横向滚动条并限制单枚最大宽度，长标题/多来源不再撑破气泡
            let mut cite_row = row().w_full().gap(6.0).scroll_x();
            for (c_idx, (pid, title)) in msg.citation_page_ids.iter().enumerate() {
                let target = pid.clone();
                cite_row = cite_row.child(
                    el().key(format!("cite-{idx}-{c_idx}"))
                        .max_w(220.0)
                        .shrink()
                        .min_w(0.0)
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
                                .color(t.ai_accent)
                                .truncate(),
                        ),
                );
            }
            bubble = bubble.child(cite_row);
        }

        // AI 助手回复底部操作条：一键插入当前页（可 ⌘Z 撤销）、复制回复、复制代码块
        if !is_user && idx > 0 && !msg.text.trim().is_empty() && !s.ai.is_chat_running() {
            let reply_for_insert = msg.text.clone();
            let reply_for_copy = msg.text.clone();
            let code_snippet = crate::state::blocks::extract_first_code_block(&msg.text);
            let mut act_row = row()
                .w_full()
                .pt(2.0)
                .gap(6.0)
                .center_y()
                .child(
                    el().key(format!("ai-msg-insert-{idx}"))
                        .h(22.0)
                        .px(8.0)
                        .radius(radius::SM)
                        .center()
                        .fill(t.surface)
                        .border(1.0, t.border)
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(move |st: &mut AppState| {
                            if st.insert_markdown_reply_to_active_page(&reply_for_insert) == 0 {
                                st.status_toast = Some(
                                    st.locale
                                        .t(
                                            "插入失败：请先打开目标页面并确认回复内容可解析",
                                            "Insert failed: open a target page and check the reply content",
                                        )
                                        .to_string(),
                                );
                            }
                        })
                        .child(
                            text(s.locale.t("↳ 插入当前页", "↳ Insert to Page"))
                                .font(ui_ty::MICRO)
                                .color(t.ink_secondary),
                        ),
                )
                .child(
                    el().key(format!("ai-msg-copy-{idx}"))
                        .h(22.0)
                        .px(8.0)
                        .radius(radius::SM)
                        .center()
                        .fill(t.surface)
                        .border(1.0, t.border)
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(move |st: &mut AppState, tx: &mut Tx| {
                            tx.copy_text_or_html(reply_for_copy.clone(), None);
                            st.status_toast = Some(
                                st.locale
                                    .t("已复制 AI 回复到剪贴板", "Copied AI reply to clipboard")
                                    .to_string(),
                            );
                        })
                        .child(
                            text(s.locale.t("复制", "Copy"))
                                .font(ui_ty::MICRO)
                                .color(t.ink_secondary),
                        ),
                );
            if let Some(code_only) = code_snippet {
                act_row = act_row.child(
                    el().key(format!("ai-msg-copy-code-{idx}"))
                        .h(22.0)
                        .px(8.0)
                        .radius(radius::SM)
                        .center()
                        .fill(t.surface)
                        .border(1.0, t.border)
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(move |st: &mut AppState, tx: &mut Tx| {
                            tx.copy_text_or_html(code_only.clone(), None);
                            st.status_toast = Some(
                                st.locale
                                    .t("已复制代码块到剪贴板", "Copied code block to clipboard")
                                    .to_string(),
                            );
                        })
                        .child(
                            text(s.locale.t("复制代码", "Copy Code"))
                                .font(ui_ty::MICRO)
                                .color(t.blue),
                        ),
                );
            }
            bubble = bubble.child(act_row);
        }

        feed = feed.child(bubble);
    }

    feed
}
