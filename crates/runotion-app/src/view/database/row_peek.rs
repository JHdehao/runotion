//! 数据库行侧边/居中/底部抽屉预览编辑器（Row Peek + AI Autofill）

use crate::i18n::Locale;
use crate::state::{AppState, PeekMode, RowPeekState};
use crate::theme::{NotionTheme, radius, ui_ty};
use crate::viewport::LayoutMetrics;
use rune::{Cursor, El, ScrollSpec, col, el, row, text, text_input};
use runotion_core::{DbProperty, PropertyType, PropertyValue};

pub fn row_peek_overlay(s: &AppState, peek: &RowPeekState, t: &NotionTheme, m: &LayoutMetrics) -> El {
    let props = &peek.properties;
    let row_vals = &peek.row_values;

    let is_center = peek.mode == PeekMode::Center && !m.is_mobile();
    let open_full_id = peek.row_id.clone();

    let mut topbar = row()
        .w_full()
        .h(42.0)
        .px(14.0)
        .gap(6.0)
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
        .child(
            text(if m.is_mobile() {
                s.locale.t("条目详情", "Item Details")
            } else if is_center {
                s.locale.t("居中预览 · Center Peek", "Center Peek")
            } else {
                s.locale.t("侧边预览 · Side Peek", "Side Peek")
            })
            .font(ui_ty::MICRO)
            .color(t.ink_muted)
            .grow(1.0),
        );

    if !m.is_mobile() {
        topbar = topbar.child(
            el().key("peek-mode-toggle")
                .h(24.0)
                .px(8.0)
                .radius(radius::SM)
                .center()
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| {
                    if let Some(p) = &mut st.row_peek {
                        p.mode = match p.mode {
                            PeekMode::Side => PeekMode::Center,
                            PeekMode::Center => PeekMode::Side,
                        };
                    }
                })
                .child(
                    text(if is_center {
                        s.locale.t("靠右预览", "Side Peek")
                    } else {
                        s.locale.t("居中预览", "Center Peek")
                    })
                        .font(ui_ty::MICRO)
                        .color(t.ink_secondary),
                ),
        );
    }

    topbar = topbar
        .child(
            el().key("peek-open-full")
                .h(24.0)
                .px(8.0)
                .radius(radius::SM)
                .center()
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut AppState| {
                    st.close_row_peek();
                    st.select_page(&open_full_id);
                })
                .child(text(s.locale.t("⤢ 全屏", "⤢ Full Page")).font(ui_ty::MICRO).color(t.ink_secondary)),
        )
        .child(
            el().key("peek-delete")
                .h(24.0)
                .px(8.0)
                .radius(radius::SM)
                .center()
                .hover(t.danger_soft)
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| st.delete_peek_row())
                .child(text(s.locale.t("删除", "Delete")).font(ui_ty::MICRO).color(t.danger)),
        )
        .child(
            el().key("peek-close")
                .size(24.0, 24.0)
                .radius(radius::SM)
                .center()
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| st.close_row_peek())
                .child(text("✕").font(ui_ty::CAPTION).color(t.ink_muted)),
        );

    let mut prop_rows = col().w_full().gap(6.0);
    for prop in props.iter().filter(|p| p.prop_type != PropertyType::Title) {
        let val = row_vals.get(&prop.id).unwrap_or(&PropertyValue::Empty);
        prop_rows = prop_rows.child(peek_property_row(peek, prop, val, s.locale, t));
    }

    let mut block_list = col().w_full().gap(6.0);
    for b in &peek.blocks {
        if let Some(edit) = peek.block_edits.get(&b.id) {
            let bid = b.id.clone();
            block_list = block_list.child(
                text_input(edit, ui_ty::SIDEBAR_ITEM)
                    .key(format!("peek-blk-{}", b.id))
                    .label(s.locale.t("条目正文", "Item content"))
                    .placeholder(s.locale.t("记录详细内容、会议记录或执行笔记...", "Add notes, details, or action items..."), t.ink_placeholder)
                    .color(t.ink)
                    .w_full()
                    .py(4.0)
                    .on_edit_opt(move |st: &mut AppState| {
                        st.row_peek
                            .as_mut()
                            .and_then(|p| p.block_edits.get_mut(&bid))
                    }),
            );
        }
    }

    let body = col()
        .key("peek-scroll")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .px(20.0)
        .py(18.0)
        .gap(14.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(
            text_input(&peek.title_edit, ui_ty::AI_HERO)
                .key("peek-title-input")
                .label(s.locale.t("条目标题", "Item title"))
                .placeholder(s.locale.t("无标题条目", "Untitled"), t.ink_placeholder)
                .color(t.ink)
                .w_full()
                .on_edit_opt(|st: &mut AppState| st.row_peek.as_mut().map(|p| &mut p.title_edit))
                .on_submit(|st: &mut AppState, _tx| st.flush_peek_edits()),
        )
        .child(prop_rows)
        .child(el().w_full().h(1.0).fill(t.divider))
        .child(text(s.locale.t("页面正文", "Page Content")).font(ui_ty::MICRO).color(t.ink_muted))
        .child(block_list);

    let panel = col()
        .key("row-peek-panel")
        .fill(t.surface)
        .border(1.0, t.border_strong)
        .box_shadow(t.popover_shadow())
        .child(topbar)
        .child(body);

    if m.is_mobile() {
        // 移动端：圆角底部抽屉 Bottom Sheet，避让软键盘与 Home Indicator，高度不超出剩余可视区
        let avail_h = (m.height - m.safe_top - m.bottom_clearance() - 24.0).max(0.0);
        let sheet_h = (m.height * 0.78).min(avail_h);
        col()
            .key("peek-backdrop")
            .w_full()
            .h_full()
            .pb(m.bottom_clearance())
            .fill(t.backdrop)
            .on_press(|st: &mut AppState| st.close_row_peek())
            .child(el().grow(1.0))
            .child(
                el().w_full()
                    .h(sheet_h)
                    .radius(radius::XL)
                    .on_press(|_: &mut AppState| {})
                    .child(panel.w_full().h_full().radius(radius::XL)),
            )
    } else if is_center {
        // 桌面端 Center Peek（Medium 视口下按可用宽度收敛；短窗口按剩余高度收敛）
        let center_max_h = (m.height - 96.0).max(0.0);
        let center_h = (m.height - 112.0).clamp(0.0, 720.0).min(center_max_h);
        col()
            .key("peek-backdrop")
            .w_full()
            .h_full()
            .pt((m.height - center_h - 40.0).clamp(0.0, 56.0))
            .pb(40.0)
            .px(24.0)
            .center_y()
            .fill(t.backdrop)
            .on_press(|st: &mut AppState| st.close_row_peek())
            .child(
                el().w_full()
                    .max_w(680.0)
                    .h(center_h)
                    .on_press(|_: &mut AppState| {})
                    .child(panel.w_full().h_full().radius(radius::XL)),
            )
    } else {
        // 桌面端 Side Peek（右侧 468px 抽屉）
        row()
            .key("peek-backdrop")
            .w_full()
            .h_full()
            .fill(t.backdrop)
            .on_press(|st: &mut AppState| st.close_row_peek())
            .child(el().grow(1.0))
            .child(
                el().w(468.0)
                    .h_full()
                    .on_press(|_: &mut AppState| {})
                    .child(panel.w_full().h_full()),
            )
    }
}


fn peek_property_row(
    peek: &RowPeekState,
    prop: &DbProperty,
    val: &PropertyValue,
    locale: Locale,
    t: &NotionTheme,
) -> El {
    let db_c = peek.database_id.clone();
    let rid = peek.row_id.clone();
    let pid = prop.id.clone();

    let editor: El = match prop.prop_type {
        PropertyType::Checkbox => {
            let checked = val.as_bool();
            el().size(18.0, 18.0)
                .radius(radius::XS)
                .center()
                .fill(if checked { t.blue } else { rune::Color::TRANSPARENT })
                .border(1.25, if checked { t.blue } else { t.border_strong })
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut AppState| st.toggle_db_cell_checkbox(&db_c, &rid, &pid))
                .child(
                    text(if checked { "✓" } else { "" })
                        .font(ui_ty::MICRO)
                        .color(t.ink_inverse),
                )
        }
        PropertyType::Status | PropertyType::Select | PropertyType::MultiSelect => {
            let cur_txt = val.display_text();
            let mut opts_row = row().gap(5.0).center_y();
            for opt in &prop.config.options {
                let db_o = db_c.clone();
                let rid_o = rid.clone();
                let pid_o = pid.clone();
                let name = opt.name.clone();
                let selected = cur_txt.split(", ").any(|s| s == opt.name);
                opts_row = opts_row.child(
                    el().key(format!("pk-opt-{}-{}", prop.id, opt.name))
                        .px(7.0)
                        .py(3.0)
                        .radius(radius::SM)
                        .fill(if selected {
                            t.tag_bg(&opt.color)
                        } else {
                            t.surface_subtle
                        })
                        .border(
                            1.0,
                            if selected {
                                t.tag_fg(&opt.color)
                            } else {
                                t.border
                            },
                        )
                        .cursor(Cursor::Pointer)
                        .on_press(move |st: &mut AppState| {
                            st.set_db_cell_option(&db_o, &rid_o, &pid_o, &name);
                        })
                        .child(
                            text(opt.name.as_str())
                                .font(ui_ty::MICRO)
                                .color(if selected {
                                    t.tag_fg(&opt.color)
                                } else {
                                    t.ink_muted
                                }),
                        ),
                );
            }
            opts_row
        }
        PropertyType::Formula
        | PropertyType::Rollup
        | PropertyType::CreatedTime
        | PropertyType::LastEditedTime
        | PropertyType::Relation => text(if val.is_empty() {
            "—".to_string()
        } else {
            val.display_text()
        })
        .font(ui_ty::CAPTION)
        .color(t.ink_secondary)
        .truncate(),
        _ => {
            if let Some(edit) = peek.prop_edits.get(&prop.id) {
                let pid_ed = prop.id.clone();
                el().w_full()
                    .px(8.0)
                    .py(5.0)
                    .radius(radius::SM)
                    .fill(t.surface_subtle)
                    .border(1.0, t.border)
                    .child(
                        text_input(edit, ui_ty::CAPTION)
                            .key(format!("pk-ed-{}", prop.id))
                            .label(prop.name.as_str())
                            .placeholder(locale.t("空", "Empty"), t.ink_placeholder)
                            .color(t.ink)
                            .w_full()
                            .on_edit_opt(move |st: &mut AppState| {
                                st.row_peek
                                    .as_mut()
                                    .and_then(|p| p.prop_edits.get_mut(&pid_ed))
                            })
                            .on_submit(|st: &mut AppState, _tx| st.flush_peek_edits()),
                    )
            } else {
                text(val.display_text()).font(ui_ty::CAPTION).color(t.ink)
            }
        }
    };

    let mut r_el = row()
        .w_full()
        .gap(10.0)
        .center_y()
        .child(
            row()
                .w(104.0)
                .gap(5.0)
                .center_y()
                .child(text(prop.prop_type.icon()).font(ui_ty::MICRO).color(t.ink_muted))
                .child(
                    text(prop.name.as_str())
                        .font(ui_ty::CAPTION)
                        .color(t.ink_muted)
                        .truncate(),
                ),
        )
        .child(el().grow(1.0).shrink().min_w(0.0).child(editor));

    if prop.ai_autofill.is_some() {
        let db_ai = peek.database_id.clone();
        let rid_ai = peek.row_id.clone();
        let pid_ai = prop.id.clone();
        r_el = r_el.child(
            el().key(format!("pk-ai-{}", prop.id))
                .h(24.0)
                .px(8.0)
                .radius(radius::PILL)
                .center()
                .fill(t.ai_soft)
                .hover(t.ai_badge_bg)
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut AppState| {
                    st.trigger_ai_autofill_cell(&db_ai, &rid_ai, &pid_ai);
                })
                .child(text(locale.t("✦ 填充", "✦ Fill")).font(ui_ty::MICRO).color(t.ai_accent)),
        );
    }

    r_el
}

