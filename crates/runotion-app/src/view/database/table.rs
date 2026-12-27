//! 数据库表格视图（Table View）

use super::{option_color, tag_pill};
use crate::i18n::Locale;
use crate::state::AppState;
use crate::theme::{NotionTheme, radius, ui_ty};
use crate::viewport::LayoutMetrics;
use rune::{Cursor, El, col, el, row, text};
use runotion_core::{ComputedRow, DatabaseQueryResult, DbProperty, Id, PropertyType, PropertyValue};

pub(super) fn render_table_view(
    s: &AppState,
    db_id: &Id,
    qr: &DatabaseQueryResult,
    locale: Locale,
    t: &NotionTheme,
    m: &LayoutMetrics,
    compact: bool,
) -> El {
    let max_cols = if m.is_mobile() {
        3
    } else if compact {
        4
    } else {
        6
    };
    let visible_props: Vec<&DbProperty> = qr.properties.iter().take(max_cols).collect();

    let mut head = row()
        .w_full()
        .h(34.0)
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
        .fill(t.surface_subtle);

    for (c_idx, prop) in visible_props.iter().enumerate() {
        let type_badge = if prop.prop_type != PropertyType::Title {
            let db_ct = db_id.clone();
            let pid_ct = prop.id.clone();
            el().key(format!("db-col-type-{}", prop.id))
                .size(20.0, 20.0)
                .radius(radius::XS)
                .center()
                .hover(t.active)
                .cursor(Cursor::Pointer)
                .help(locale.t("点击切换列属性类型", "Click to cycle property type"))
                .on_press(move |st: &mut AppState| st.cycle_db_property_type(&db_ct, &pid_ct))
                .child(text(prop.prop_type.icon()).font(ui_ty::MICRO).color(t.ink_muted))
        } else {
            el().child(text(prop.prop_type.icon()).font(ui_ty::MICRO).color(t.ink_muted))
        };
        let pid_sort = prop.id.clone();
        // 未显式指定排序列时状态层默认按 Title 列排序，表头需显示同一生效列
        let effective_sort_pid = s.db_sort_prop_id.clone().or_else(|| {
            qr.properties
                .iter()
                .find(|p| p.prop_type == PropertyType::Title)
                .map(|p| p.id.clone())
        });
        let sort_indicator = if effective_sort_pid.as_ref() == Some(&prop.id) {
            match s.db_sort_asc {
                Some(true) => " ↑",
                Some(false) => " ↓",
                None => "",
            }
        } else {
            ""
        };
        let col_label = if sort_indicator.is_empty() {
            prop.name.clone()
        } else {
            format!("{}{sort_indicator}", prop.name)
        };
        let mut cell = row()
            .grow(if c_idx == 0 { 2.0 } else { 1.1 })
            .shrink()
            .min_w(0.0)
            .h_full()
            .px(10.0)
            .gap(5.0)
            .center_y()
            .border_sides(
                [0.0, if c_idx + 1 < visible_props.len() { 1.0 } else { 0.0 }, 0.0, 0.0],
                t.divider,
            )
            .child(type_badge)
            .child(
                el().key(format!("db-col-sort-{}", prop.id))
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .cursor(Cursor::Pointer)
                    .help(locale.t("点击按此列排序", "Click to sort by this column"))
                    .on_press(move |st: &mut AppState| st.toggle_db_sort_by_property(&pid_sort))
                    .child(
                        text(col_label)
                            .font(ui_ty::CAPTION)
                            .color(if sort_indicator.is_empty() {
                                t.ink_secondary
                            } else {
                                t.blue
                            })
                            .truncate(),
                    ),
            );

        if prop.ai_autofill.is_some() {
            let db_ai = db_id.clone();
            let pid_ai = prop.id.clone();
            cell = cell.child(
                el().key(format!("db-ai-col-{}", prop.id))
                    .h(20.0)
                    .px(6.0)
                    .radius(radius::PILL)
                    .center()
                    .fill(t.ai_soft)
                    .hover(t.ai_badge_bg)
                    .cursor(Cursor::Pointer)
                    .help(locale.t("✦ AI 自动填充本列空缺单元格", "✦ AI autofill empty cells in this column"))
                    .on_press(move |st: &mut AppState| {
                        st.trigger_ai_autofill_column(&db_ai, &pid_ai);
                    })
                    .child(text(locale.t("✦ 填充", "✦ Fill")).font(ui_ty::MICRO).color(t.ai_accent)),
            );
        }
        head = head.child(cell);
    }

    let mut table = col()
        .key("db-table-view")
        .w_full()
        .radius(radius::MD)
        .border(1.0, t.border)
        .fill(t.canvas)
        .child(head);

    if qr.rows.is_empty() {
        table = table.child(
            el().w_full().py(24.0).center().child(
                text(locale.t("暂无匹配记录，点击上方「+ 新建」添加条目", "No matching rows. Click + New above to add one."))
                    .font(ui_ty::CAPTION)
                    .color(t.ink_muted),
            ),
        );
    } else {
        let total_rows = qr.rows.len();
        let row_limit = s.db_table_row_limit.max(50);
        let shown_rows = total_rows.min(row_limit);
        for r in qr.rows.iter().take(shown_rows) {
            let mut tr = row()
                .key(format!("db-row-{}", r.page.id))
                .w_full()
                .h(38.0)
                .center_y()
                .border_sides([0.0, 0.0, 1.0, 0.0], t.divider)
                .hover(t.hover);

            for (c_idx, prop) in visible_props.iter().enumerate() {
                let cell = render_table_cell(db_id, r, prop, c_idx == 0, locale, t);
                tr = tr.child(
                    el().grow(if c_idx == 0 { 2.0 } else { 1.1 })
                        .shrink()
                        .min_w(0.0)
                        .h_full()
                        .px(10.0)
                        .center_y()
                        .border_sides(
                            [0.0, if c_idx + 1 < visible_props.len() { 1.0 } else { 0.0 }, 0.0, 0.0],
                            t.divider,
                        )
                        .child(cell),
                );
            }
            table = table.child(tr);
        }
    }

    let db_add = db_id.clone();
    let total_rows = qr.rows.len();
    let shown_rows = total_rows.min(s.db_table_row_limit.max(50));
    let count_lbl = match locale {
        Locale::ZhCn => format!("共 {} 条", total_rows),
        Locale::EnUs => format!("{} rows", total_rows),
    };
    let mut footer = row()
        .key(format!("db-table-footer-{}", db_id))
        .w_full()
        .h(34.0)
        .px(10.0)
        .center_y()
        .child(
            el().grow(1.0)
                .h_full()
                .center_y()
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut AppState| st.create_db_row_in_group(&db_add, None))
                .child(
                    text(locale.t("+ 新建行", "+ New row"))
                        .font(ui_ty::CAPTION)
                        .color(t.ink_muted),
                ),
        );
    if total_rows > shown_rows {
        footer = footer.child(
            el().key(format!("db-show-more-{}", db_id))
                .h(22.0)
                .px(8.0)
                .radius(radius::SM)
                .center()
                .fill(t.surface_subtle)
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| {
                    st.db_table_row_limit = st.db_table_row_limit.saturating_add(100);
                })
                .child(
                    text(match locale {
                        Locale::ZhCn => format!("显示更多（{shown_rows}/{total_rows}）"),
                        Locale::EnUs => format!("Show more ({shown_rows}/{total_rows})"),
                    })
                    .font(ui_ty::MICRO)
                    .color(t.blue),
                ),
        );
    }
    table.child(footer.child(text(count_lbl).font(ui_ty::MICRO).color(t.ink_muted)))
}


fn render_table_cell(
    db_id: &Id,
    r: &ComputedRow,
    prop: &DbProperty,
    is_title: bool,
    locale: Locale,
    t: &NotionTheme,
) -> El {
    let val = r.values.get(&prop.id).unwrap_or(&PropertyValue::Empty);
    let db_c = db_id.clone();
    let rid = r.page.id.clone();
    let pid = prop.id.clone();

    if is_title || prop.prop_type == PropertyType::Title {
        let title = if r.page.title.is_empty() {
            locale.t("无标题", "Untitled")
        } else {
            r.page.title.as_str()
        };
        return row()
            .w_full()
            .h_full()
            .gap(6.0)
            .center_y()
            .cursor(Cursor::Pointer)
            .on_press(move |st: &mut AppState| st.open_row_peek(&db_c, &rid))
            .child(text("📄").font(ui_ty::CAPTION).color(t.ink_muted))
            .child(
                text(title)
                    .font(ui_ty::SIDEBAR_ACTIVE)
                    .color(t.ink)
                    .truncate()
                    .grow(1.0)
                    .shrink(),
            );
    }

    match prop.prop_type {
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
        PropertyType::Status | PropertyType::Select => {
            let txt = val.display_text();
            let color = option_color(prop, &txt);
            el().cursor(Cursor::Pointer)
                .on_press(move |st: &mut AppState| st.cycle_db_cell_option(&db_c, &rid, &pid))
                .child(if txt.is_empty() {
                    text("—").font(ui_ty::MICRO).color(t.ink_placeholder)
                } else {
                    tag_pill(&txt, color, t)
                })
        }
        PropertyType::MultiSelect => {
            let items = match val {
                PropertyValue::MultiSelect { values } => values.as_slice(),
                _ => &[],
            };
            let mut tags = row().gap(4.0).center_y();
            for item in items.iter().take(2) {
                tags = tags.child(tag_pill(item, option_color(prop, item), t));
            }
            if items.is_empty() {
                tags = tags.child(text("—").font(ui_ty::MICRO).color(t.ink_placeholder));
            }
            tags.cursor(Cursor::Pointer)
                .on_press(move |st: &mut AppState| st.open_row_peek(&db_c, &rid))
        }
        _ => {
            let txt = val.display_text();
            let color = if prop.ai_autofill.is_some() && !txt.is_empty() {
                t.ink_secondary
            } else if txt.is_empty() {
                t.ink_placeholder
            } else {
                t.ink
            };
            el().w_full()
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut AppState| st.open_row_peek(&db_c, &rid))
                .child(
                    text(if txt.is_empty() { "—" } else { txt.as_str() })
                        .font(ui_ty::CAPTION)
                        .color(color)
                        .truncate(),
                )
        }
    }
}

// ============================ 2. Board 看板视图 ============================

