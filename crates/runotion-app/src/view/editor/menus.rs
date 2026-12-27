//! 编辑器内联 AI 命令条、`/` 斜杠菜单、块操作菜单与移动端键盘工具条

use crate::i18n::Locale;
use crate::state::AppState;
use crate::theme::{NotionTheme, radius, ui_ty};
use crate::view::icons::{self, ic, sz};
use crate::view::shortcuts::close_inline_ai_session;
use rune::{Cursor, El, ScrollSpec, col, el, row, text, text_input};
use runotion_core::{BlockKind, Id};

/// 仅在当前没有 Inline 生成任务时触发新请求，避免覆盖正在流式生成的会话
fn trigger_inline_ai_if_idle(st: &mut AppState, preset_instruction: Option<&str>) {
    if st.inline_ai.as_ref().is_some_and(|a| a.generating) {
        return;
    }
    st.trigger_inline_ai_preview(preset_instruction);
}

/// Notion 正文内联 AI 命令条 + 紫光流式 Diff 预览 + 经典决策栏
pub(super) fn inline_ai_bar(ai: &crate::state::InlineAiState, t: &NotionTheme, locale: Locale) -> El {
    let mut panel = col()
        .key("inline-ai-bar")
        .w_full()
        .my(8.0)
        .px(12.0)
        .py(12.0)
        .gap(10.0)
        .radius(radius::LG)
        .fill(t.surface)
        .border(1.25, t.ai_border)
        .box_shadow(t.ai_glow_shadow());

    // 若已生成草稿，呈现 Notion 标志性紫光 Diff 预览区
    if let Some(draft) = &ai.draft_preview {
        panel = panel.child(
            col()
                .w_full()
                .px(12.0)
                .py(12.0)
                .gap(6.0)
                .radius(radius::MD)
                .fill(t.ai_diff_bg)
                .border_sides([0.0, 0.0, 0.0, 3.0], t.ai_accent)
                .child(
                    row()
                        .gap(6.0)
                        .center_y()
                        .child(ic(&icons::SPARKLE, sz::DESK_SM, t.ai_accent))
                        .child(
                            text(locale.t("AI 建议预览", "AI Suggestion Preview"))
                                .font(ui_ty::MICRO)
                                .color(t.ai_accent),
                        ),
                )
                .child(if draft.is_empty() && ai.generating {
                    text(locale.t("正在生成…", "Generating…"))
                        .font(ui_ty::MD_BODY)
                        .color(t.ink_muted)
                        .w_full()
                        .wrap()
                } else {
                    crate::view::markdown::render_markdown(draft.as_str(), t)
                }),
        );
    }

    // 输入行
    panel = panel.child(
        row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(ic(&icons::SPARKLE, sz::DESK_ACTION, t.ai_accent))
            .child(
                el().grow(1.0).shrink().min_w(0.0).child(
                    text_input(&ai.prompt, ui_ty::MD_BODY)
                        .key("inline-ai-input")
                        .label(locale.t("告诉 AI 你想写什么", "Tell AI what to write"))
                        .placeholder(
                            locale.t(
                                "告诉 Runotion AI 写什么、改什么或总结什么...",
                                "Tell Runotion AI what to write, edit, or summarize...",
                            ),
                            t.ink_placeholder,
                        )
                        .color(t.ink)
                        .w_full()
                        .min_h(24.0)
                        .py(2.0)
                        .on_edit_opt(|st: &mut AppState| st.inline_ai.as_mut().map(|a| &mut a.prompt))
                        .on_submit(|st: &mut AppState, _tx| trigger_inline_ai_if_idle(st, None)),
                ),
            )
            .child(
                el().key(if ai.generating {
                    "inline-ai-stop"
                } else {
                    "inline-ai-go"
                })
                .h(26.0)
                .px(10.0)
                .radius(radius::SM)
                .center()
                .fill(t.ai_accent)
                .hover(t.ai_accent_hover)
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| {
                    if st.inline_ai.as_ref().is_some_and(|a| a.generating) {
                        st.stop_ai();
                    } else {
                        trigger_inline_ai_if_idle(st, None);
                    }
                })
                .child(
                    text(if ai.generating {
                        locale.t("停止", "Stop")
                    } else {
                        locale.t("生成", "Generate")
                    })
                        .font(ui_ty::CAPTION)
                        .color(t.ai_on_accent),
                ),
            ),
    );

    // 决策栏或快捷预设芯片
    if ai.draft_preview.is_some() && !ai.generating {
        panel = panel.child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(ai_action_pill(
                    "ai-accept",
                    locale.t("✓ 采纳替换", "✓ Replace"),
                    true,
                    t,
                    |st| st.accept_inline_ai(false),
                ))
                .child(ai_action_pill(
                    "ai-insert",
                    locale.t("↓ 插入下方", "↓ Insert Below"),
                    false,
                    t,
                    |st| st.accept_inline_ai(true),
                ))
                .child(ai_action_pill(
                    "ai-retry",
                    locale.t("↻ 重试", "↻ Retry"),
                    false,
                    t,
                    |st| trigger_inline_ai_if_idle(st, Some("换一种更精炼的表达")),
                ))
                .child(el().grow(1.0))
                .child(ai_action_pill(
                    "ai-discard",
                    locale.t("放弃", "Discard"),
                    false,
                    t,
                    close_inline_ai_session,
                )),
        );
    } else {
        panel = panel.child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(ai_action_pill(
                    "ai-q-sum",
                    locale.t("总结当前页", "Summarize Page"),
                    false,
                    t,
                    |st| trigger_inline_ai_if_idle(st, Some("总结当前页核心要点")),
                ))
                .child(ai_action_pill(
                    "ai-q-todo",
                    locale.t("提取行动项", "Extract Action Items"),
                    false,
                    t,
                    |st| trigger_inline_ai_if_idle(st, Some("提取可执行待办")),
                ))
                .child(ai_action_pill(
                    "ai-q-polish",
                    locale.t("润色改写", "Polish & Rewrite"),
                    false,
                    t,
                    |st| trigger_inline_ai_if_idle(st, Some("专业清晰润色")),
                ))
                .child(el().grow(1.0))
                .child(ai_action_pill("ai-close", "Esc", false, t, close_inline_ai_session)),
        );
    }

    panel
}


fn ai_action_pill(
    key: &'static str,
    label: &str,
    primary: bool,
    t: &NotionTheme,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    el().key(key)
        .h(26.0)
        .px(10.0)
        .radius(radius::SM)
        .center()
        .fill(if primary {
            t.ai_accent
        } else {
            t.surface_subtle
        })
        .hover(if primary { t.ai_accent_hover } else { t.hover })
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .child(
            text(label)
                .font(ui_ty::CAPTION)
                .color(if primary { t.ai_on_accent } else { t.ink }),
        )
}


/// Notion `/` 斜杠命令面板
pub(super) fn slash_menu_popover(s: &AppState, t: &NotionTheme) -> El {
    let cmds = s.filtered_slash_commands();
    let selected = s.slash_menu.as_ref().map(|m| m.selected_idx).unwrap_or(0);

    let mut list = col()
        .key("slash-menu")
        .w(290.0)
        .max_h(300.0)
        .my(4.0)
        .px(6.0)
        .py(6.0)
        .gap(2.0)
        .radius(radius::LG)
        .fill(t.surface)
        .border(1.0, t.border_strong)
        .box_shadow(t.popover_shadow())
        .scroll(ScrollSpec {
            stick_bottom: false,
        });

    let mut last_cat = "";
    for (idx, cmd) in cmds.iter().enumerate() {
        if cmd.category != last_cat {
            last_cat = cmd.category;
            list = list.child(
                el().px(8.0)
                    .pt(6.0)
                    .pb(2.0)
                    .child(text(cmd.category).font(ui_ty::MICRO).color(t.ink_muted)),
            );
        }
        let cid = cmd.id;
        let is_ai = cid == "ask_ai";
        list = list.child(
            row()
                .key(format!("slash-{cid}"))
                .w_full()
                .px(8.0)
                .py(6.0)
                .gap(10.0)
                .center_y()
                .radius(radius::MD)
                .fill(if idx == selected {
                    t.active
                } else {
                    rune::Color::TRANSPARENT
                })
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut AppState| st.execute_slash_command(cid))
                .child(
                    el().size(30.0, 30.0)
                        .radius(radius::SM)
                        .fill(if is_ai { t.ai_soft } else { t.surface_subtle })
                        .border(1.0, if is_ai { t.ai_border } else { t.border })
                        .center()
                        .child(text(cmd.icon).font(ui_ty::BTN).color(if is_ai {
                            t.ai_accent
                        } else {
                            t.ink
                        })),
                )
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .child(text(cmd.title).font(ui_ty::BTN).color(if is_ai {
                            t.ai_accent
                        } else {
                            t.ink
                        }))
                        .child(
                            text(cmd.desc)
                                .font(ui_ty::MICRO)
                                .color(t.ink_muted)
                                .truncate(),
                        ),
                ),
        );
    }

    list
}

/// `[[` 双向链接页面候选浮层
pub(super) fn wikilink_menu_popover(s: &AppState, t: &NotionTheme) -> El {
    let candidates = s.filtered_wikilink_candidates();
    let selected = s.wikilink_menu.as_ref().map(|m| m.selected_idx).unwrap_or(0);

    let mut list = col()
        .key("wikilink-menu")
        .w(280.0)
        .max_h(240.0)
        .my(4.0)
        .px(6.0)
        .py(6.0)
        .gap(2.0)
        .radius(radius::LG)
        .fill(t.surface)
        .border(1.0, t.border_strong)
        .box_shadow(t.popover_shadow())
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(
            el().px(8.0)
                .pt(2.0)
                .pb(4.0)
                .child(
                    text(s.locale.t("链接到页面（双向链接）", "LINK TO PAGE (WIKILINK)"))
                        .font(ui_ty::MICRO)
                        .color(t.ink_muted),
                ),
        );

    if candidates.is_empty() {
        list = list.child(
            el().px(8.0).py(8.0).child(
                text(s.locale.t("无匹配页面", "No matching pages"))
                    .font(ui_ty::CAPTION)
                    .color(t.ink_muted),
            ),
        );
    } else {
        for (idx, p) in candidates.iter().enumerate() {
            let pid = p.id.clone();
            let title = if p.title.trim().is_empty() {
                s.locale.t("无标题", "Untitled")
            } else {
                p.title.as_str()
            };
            list = list.child(
                row()
                    .key(format!("wlink-cand-{}", p.id))
                    .w_full()
                    .h(28.0)
                    .px(8.0)
                    .gap(8.0)
                    .center_y()
                    .radius(radius::SM)
                    .fill(if idx == selected {
                        t.active
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .on_press(move |st: &mut AppState| st.insert_wikilink_to_page(&pid))
                    .child(ic(icons::page_kind(p.kind), sz::DESK_ITEM, t.ink_muted))
                    .child(text(title).font(ui_ty::CAPTION).color(t.ink).truncate()),
            );
        }
    }
    list
}

/// 点击块左侧 `⋮⋮` 弹出的 Notion 块操作菜单
pub(super) fn block_action_menu(
    block_id: &Id,
    current_kind: &BlockKind,
    t: &NotionTheme,
    locale: Locale,
) -> El {
    // 同类型转换直接跳过，避免把已有变体字段（待办勾选态 / 提示框图标色 / 图片引用）重置为空
    let is_todo = matches!(current_kind, BlockKind::Todo { .. });
    let is_callout = matches!(current_kind, BlockKind::Callout { .. });
    let is_image = matches!(current_kind, BlockKind::Image { .. });
    let b_ai = block_id.clone();
    let b_h1 = block_id.clone();
    let b_todo = block_id.clone();
    let b_call = block_id.clone();
    let b_up = block_id.clone();
    let b_dn = block_id.clone();
    let b_dup = block_id.clone();
    let b_del = block_id.clone();
    let ai_mode = locale.t("改写当前块", "Rewrite this block");

    col()
        .key("block-action-menu")
        .w(210.0)
        .my(4.0)
        .px(6.0)
        .py(6.0)
        .gap(2.0)
        .radius(radius::LG)
        .fill(t.surface)
        .border(1.0, t.border_strong)
        .box_shadow(t.popover_shadow())
        .child(menu_row(
            "bm-ai",
            "✦",
            locale.t("Ask AI 改写此块", "Ask AI to Rewrite"),
            true,
            false,
            t,
            move |st| st.open_inline_ai(&b_ai, ai_mode),
        ))
        .child(el().w_full().h(1.0).my(3.0).fill(t.divider))
        .child(menu_row(
            "bm-h1",
            "H1",
            locale.t("转为一级标题", "Turn into Heading 1"),
            false,
            false,
            t,
            move |st| st.turn_block_into(&b_h1, BlockKind::Heading { level: 1 }, false),
        ))
        .child(menu_row(
            "bm-todo",
            "☑",
            locale.t("转为待办", "Turn into To-do"),
            false,
            false,
            t,
            move |st| {
                if !is_todo {
                    st.turn_block_into(&b_todo, BlockKind::Todo { checked: false }, false);
                }
            },
        ))
        .child(menu_row(
            "bm-callout",
            "💡",
            locale.t("转为提示框", "Turn into Callout"),
            false,
            false,
            t,
            move |st| {
                if !is_callout {
                    st.turn_block_into(
                        &b_call,
                        BlockKind::Callout {
                            icon: "💡".to_string(),
                            color: "blue".to_string(),
                        },
                        false,
                    );
                }
            },
        ))
        .child({
            let b_img = block_id.clone();
            menu_row(
                "bm-image",
                "🖼",
                locale.t("转为图片块", "Turn into Image"),
                false,
                false,
                t,
                move |st| {
                    if is_image {
                        return;
                    }
                    st.turn_block_into(
                        &b_img,
                        BlockKind::Image {
                            file_id: None,
                            url: None,
                            caption: String::new(),
                            width_pct: 100,
                        },
                        false,
                    );
                    st.image_path_edits
                        .insert(b_img.clone(), rune::TextEdit::new(""));
                },
            )
        })
        .child(el().w_full().h(1.0).my(3.0).fill(t.divider))
        .child(menu_row(
            "bm-up",
            "↑",
            locale.t("上移一层", "Move Up One Level"),
            false,
            false,
            t,
            move |st| st.move_block_vertical(&b_up, true),
        ))
        .child(menu_row(
            "bm-dn",
            "↓",
            locale.t("下移一层", "Move Down One Level"),
            false,
            false,
            t,
            move |st| st.move_block_vertical(&b_dn, false),
        ))
        .child(menu_row(
            "bm-dup",
            "❐",
            locale.t("复制块", "Duplicate Block"),
            false,
            false,
            t,
            move |st| st.duplicate_block(&b_dup),
        ))
        .child(menu_row(
            "bm-del",
            "🗑",
            locale.t("删除", "Delete"),
            false,
            true,
            t,
            move |st| st.delete_block(&b_del),
        ))
}


fn menu_row(
    key: &'static str,
    icon: &str,
    label: &str,
    ai: bool,
    danger: bool,
    t: &NotionTheme,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    let fg = if danger {
        t.danger
    } else if ai {
        t.ai_accent
    } else {
        t.ink
    };
    row()
        .key(key)
        .w_full()
        .h(28.0)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(radius::SM)
        .hover(if danger { t.danger_soft } else { t.hover })
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .child(
            el().w(18.0)
                .center()
                .child(text(icon).font(ui_ty::CAPTION).color(fg)),
        )
        .child(text(label).font(ui_ty::BTN).color(fg))
}


/// Notion 移动端（iOS / Android）软键盘上方标志性横向工具条
pub(super) fn mobile_editor_accessory_bar(s: &AppState, t: &NotionTheme, _system_dark: bool) -> El {
    let focused = s.focused_block_id.clone();
    let f1 = focused.clone();
    let f2 = focused.clone();
    let f3 = focused.clone();
    let f4 = focused.clone();
    let f5 = focused.clone();

    row()
        .key("mobile-kb-bar")
        .w_full()
        .h(42.0)
        .px(10.0)
        .gap(6.0)
        .center_y()
        .fill(t.sidebar)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.border)
        .clip_soft(0.0)
        .child(mob_tool_btn("mob-plus", "+", false, t, move |st| {
            st.insert_block_after(f1.as_ref(), BlockKind::Paragraph, "");
        }))
        .child(mob_tool_btn("mob-ai", "✦ AI", true, t, move |st| {
            if let Some(id) = f2
                .clone()
                .or_else(|| st.active_blocks.first().map(|b| b.id.clone()))
            {
                st.open_inline_ai(&id, "移动端 AI 写作");
            }
        }))
        .child(mob_tool_btn("mob-h2", "H2", false, t, move |st| {
            if let Some(id) = &f3 {
                st.turn_block_into(id, BlockKind::Heading { level: 2 }, false);
            }
        }))
        .child(mob_tool_btn("mob-todo", "☑", false, t, move |st| {
            if let Some(id) = &f4 {
                st.turn_block_into(id, BlockKind::Todo { checked: false }, false);
            }
        }))
        .child(mob_tool_btn("mob-indent", "⇥", false, t, move |st| {
            if let Some(id) = &f5 {
                st.indent_block(id, false);
            }
        }))
        .child(mob_tool_btn("mob-undo", "↺", false, t, |st| st.undo()))
}


fn mob_tool_btn(
    key: &'static str,
    label: &str,
    ai: bool,
    t: &NotionTheme,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    el().key(key)
        .h(30.0)
        .px(11.0)
        .radius(radius::MD)
        .center()
        .fill(if ai { t.ai_soft } else { t.surface })
        .border(1.0, if ai { t.ai_border } else { t.border })
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .child(
            text(label)
                .font(ui_ty::BTN)
                .color(if ai { t.ai_accent } else { t.ink }),
        )
}

