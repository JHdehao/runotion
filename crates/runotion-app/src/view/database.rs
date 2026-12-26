//! Phase 3：Notion 1:1 数据库视图引擎（Full-page & Inline Database + 5 视图 + Side/Center Peek / Mobile Bottom Sheet + AI Autofill）

use crate::i18n::Locale;
use crate::state::{AppState, PeekMode, RowPeekState};
use crate::theme::{NotionTheme, PageTypography, radius, ui_ty};
use crate::viewport::LayoutMetrics;
use rune::{Cursor, El, ScrollSpec, col, el, row, text, text_input};
use runotion_core::{
    ComputedRow, DatabaseQueryResult, DbProperty, DbViewConfig, DbViewType, Id, Page, PropertyType,
    PropertyValue, Store, month_calendar_grid, parse_iso_ymd,
};

/// 全页数据库主视图（当 `active_page.kind == PageKind::Database` 时由 `editor.rs` 委派渲染）
pub fn full_page_database_view(
    s: &AppState,
    page: &Page,
    topbar: El,
    t: &NotionTheme,
    m: &LayoutMetrics,
) -> El {
    let typo = PageTypography::from_style(&page.style);
    let h_pad = if m.is_mobile() { 14.0 } else { 36.0 };

    let header = col()
        .w_full()
        .pt(if m.is_mobile() { 14.0 } else { 26.0 })
        .pb(10.0)
        .gap(6.0)
        .child(
            row()
                .w_full()
                .gap(10.0)
                .center_y()
                .child(
                    text(page.icon.as_deref().unwrap_or("🗂️"))
                        .font(typo.h1)
                        .color(t.ink),
                )
                .child(
                    text_input(&s.title_edit, typo.h1)
                        .key("page-title-input")
                        .label(s.locale.t("数据库标题", "Database Title"))
                        .placeholder(s.locale.t("无标题数据库", "Untitled Database"), t.ink_placeholder)
                        .color(t.ink)
                        .grow(1.0)
                        .shrink()
                        .on_edit(|st: &mut AppState| &mut st.title_edit)
                        .on_submit(|st: &mut AppState, _tx| st.flush_edits_to_store()),
                ),
        );

    let active_vt = s
        .active_db_view()
        .map(|v| v.view_type)
        .unwrap_or(DbViewType::Table);

    // 视图切换 Tab + 筛选 / 排序 / 搜索 / 新增属性 / 新建行工具条
    let toolbar = db_view_toolbar(s, &page.id, t, m);

    let mut content_col = col()
        .w_full()
        .px(h_pad)
        .pb(if m.is_mobile() { 24.0 } else { 64.0 })
        .gap(10.0)
        .child(header)
        .child(toolbar);

    if s.db_add_prop_open {
        content_col = content_col.child(add_property_bar(s, t));
    }

    if let Some(qr) = &s.db_query {
        let body = match active_vt {
            DbViewType::Table => render_table_view(&page.id, qr, s.locale, t, m, false),
            DbViewType::Board => render_board_view(&page.id, qr, t, m),
            DbViewType::Calendar => {
                render_calendar_view(&page.id, qr, s.db_cal_year, s.db_cal_month, t, m)
            }
            DbViewType::List => render_list_view(&page.id, qr, t),
            DbViewType::Gallery => render_gallery_view(&page.id, qr, t, m),
        };
        content_col = content_col.child(body);
    }

    let scroll = col()
        .key("db-main-scroll")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(content_col);

    col()
        .w_full()
        .h_full()
        .fill(t.canvas)
        .child(topbar)
        .child(scroll)
}

/// 内嵌数据库块（嵌入在普通页面正文流中，支持直接切换勾选/状态、新建行与一键全屏打开）
pub fn inline_database_block_view(
    s: &AppState,
    database_id: &Id,
    t: &NotionTheme,
    m: &LayoutMetrics,
) -> El {
    let Ok(db_page) = s.store.get_page(database_id) else {
        return el().w_full().py(8.0).child(
            text("（关联的数据库已移入回收站或不存在）")
                .font(ui_ty::CAPTION)
                .color(t.ink_muted),
        );
    };
    let Ok(qr) = s
        .store
        .query_database(database_id, &DbViewConfig::default(), None)
    else {
        return el();
    };
    let db_open = database_id.clone();
    let db_new = database_id.clone();

    col()
        .key(format!("inline-db-{}", database_id))
        .w_full()
        .my(10.0)
        .radius(radius::LG)
        .fill(t.surface)
        .border(1.0, t.border)
        .child(
            row()
                .w_full()
                .h(38.0)
                .px(12.0)
                .gap(8.0)
                .center_y()
                .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
                .child(
                    text(db_page.icon.as_deref().unwrap_or("⊞"))
                        .font(ui_ty::SIDEBAR_ITEM)
                        .color(t.ink_secondary),
                )
                .child(
                    text(db_page.title.as_str())
                        .font(ui_ty::WORKSPACE)
                        .color(t.ink)
                        .truncate()
                        .grow(1.0)
                        .shrink(),
                )
                .child(
                    el().key(format!("inline-db-new-{}", database_id))
                        .h(24.0)
                        .px(8.0)
                        .radius(radius::SM)
                        .center()
                        .fill(t.blue)
                        .hover(t.blue_hover)
                        .cursor(Cursor::Pointer)
                        .on_press(move |st: &mut AppState| {
                            st.create_db_row_in_group(&db_new, None);
                        })
                        .child(text("+ 新建").font(ui_ty::MICRO).color(t.ink_inverse)),
                )
                .child(
                    el().key(format!("inline-db-open-{}", database_id))
                        .h(24.0)
                        .px(8.0)
                        .radius(radius::SM)
                        .center()
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(move |st: &mut AppState| st.select_page(&db_open))
                        .child(text("↗ 全屏").font(ui_ty::MICRO).color(t.ink_secondary)),
                ),
        )
        .child(
            el().w_full()
                .px(8.0)
                .py(6.0)
                .child(render_table_view(database_id, &qr, s.locale, t, m, true)),
        )
}

fn view_type_label(vt: DbViewType, locale: Locale) -> &'static str {
    match vt {
        DbViewType::Table => locale.t("表格", "Table"),
        DbViewType::Board => locale.t("看板", "Board"),
        DbViewType::Calendar => locale.t("日历", "Calendar"),
        DbViewType::List => locale.t("列表", "List"),
        DbViewType::Gallery => locale.t("画廊", "Gallery"),
    }
}

fn db_view_toolbar(s: &AppState, db_id: &Id, t: &NotionTheme, m: &LayoutMetrics) -> El {
    let mut tabs = row().gap(4.0).center_y();
    for v in &s.db_views {
        let active = s.active_db_view_id.as_ref() == Some(&v.id);
        let vid = v.id.clone();
        let vt_lbl = view_type_label(v.view_type, s.locale);
        tabs = tabs.child(
            el().key(format!("db-tab-{}", v.view_type.as_str()))
                .h(30.0)
                .px(9.0)
                .radius(radius::SM)
                .center()
                .fill(if active {
                    t.active
                } else {
                    rune::Color::TRANSPARENT
                })
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut AppState| st.select_db_view(&vid))
                .child(
                    text(if m.is_mobile() {
                        vt_lbl.to_string()
                    } else {
                        format!("{} {}", v.view_type.icon(), vt_lbl)
                    })
                    .font(if active {
                        ui_ty::SIDEBAR_ACTIVE
                    } else {
                        ui_ty::CAPTION
                    })
                    .color(if active { t.ink } else { t.ink_secondary }),
                ),
        );
    }

    let filter_label = match &s.db_filter_status {
        Some(v) => format!("{}: {v}", s.locale.t("筛选", "Filter")),
        None => s.locale.t("筛选", "Filter").to_string(),
    };
    let sort_label = match s.db_sort_asc {
        Some(true) => s.locale.t("排序 ↑", "Sort ↑"),
        Some(false) => s.locale.t("排序 ↓", "Sort ↓"),
        None => s.locale.t("排序", "Sort"),
    };
    let db_new = db_id.clone();

    let mut actions = row().gap(6.0).center_y();
    if !m.is_mobile() {
        actions = actions.child(
            el().w(148.0)
                .h(26.0)
                .px(8.0)
                .radius(radius::SM)
                .fill(t.surface_subtle)
                .border(1.0, t.border)
                .center_y()
                .child(
                    text_input(&s.db_search, ui_ty::MICRO)
                        .key("db-search-input")
                        .label(s.locale.t("搜索记录", "Search records"))
                        .placeholder(s.locale.t("搜索记录...", "Search records..."), t.ink_placeholder)
                        .color(t.ink)
                        .w_full()
                        .on_edit(|st: &mut AppState| &mut st.db_search)
                        .on_submit(|st: &mut AppState, _tx| st.reload_active_database()),
                ),
        );
    }

    actions = actions
        .child(
            el().key("db-filter-btn")
                .h(26.0)
                .px(8.0)
                .radius(radius::SM)
                .center()
                .fill(if s.db_filter_status.is_some() {
                    t.blue_soft
                } else {
                    rune::Color::TRANSPARENT
                })
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| st.cycle_db_filter())
                .child(
                    text(filter_label)
                        .font(ui_ty::MICRO)
                        .color(if s.db_filter_status.is_some() {
                            t.blue
                        } else {
                            t.ink_secondary
                        }),
                ),
        )
        .child(
            el().key("db-sort-btn")
                .h(26.0)
                .px(8.0)
                .radius(radius::SM)
                .center()
                .fill(if s.db_sort_asc.is_some() {
                    t.blue_soft
                } else {
                    rune::Color::TRANSPARENT
                })
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| st.toggle_db_sort())
                .child(
                    text(sort_label)
                        .font(ui_ty::MICRO)
                        .color(if s.db_sort_asc.is_some() {
                            t.blue
                        } else {
                            t.ink_secondary
                        }),
                ),
        )
        .child(
            el().key("db-add-prop-btn")
                .h(26.0)
                .px(8.0)
                .radius(radius::SM)
                .center()
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| st.db_add_prop_open = !st.db_add_prop_open)
                .child(text(s.locale.t("+ 属性", "+ Property")).font(ui_ty::MICRO).color(t.ink_secondary)),
        )
        .child(
            el().key("db-new-row-btn")
                .h(26.0)
                .px(10.0)
                .radius(radius::SM)
                .center()
                .fill(t.blue)
                .hover(t.blue_hover)
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut AppState| st.create_db_row_in_group(&db_new, None))
                .child(text(s.locale.t("+ 新建", "+ New")).font(ui_ty::MICRO).color(t.ink_inverse)),
        );

    if m.is_mobile() {
        col()
            .w_full()
            .gap(6.0)
            .pb(6.0)
            .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
            .child(tabs)
            .child(actions)
    } else {
        row()
            .w_full()
            .pb(6.0)
            .center_y()
            .gap(8.0)
            .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
            .child(tabs)
            .child(el().grow(1.0))
            .child(actions)
    }
}

fn add_property_bar(s: &AppState, t: &NotionTheme) -> El {
    let quick_types = [
        PropertyType::Text,
        PropertyType::Number,
        PropertyType::Select,
        PropertyType::Status,
        PropertyType::Date,
        PropertyType::Checkbox,
        PropertyType::Url,
        PropertyType::Formula,
    ];
    let mut chips = row().gap(6.0).center_y();
    for pt in quick_types {
        chips = chips.child(
            el().key(format!("add-prop-{}", pt.as_str()))
                .h(24.0)
                .px(8.0)
                .radius(radius::SM)
                .center()
                .fill(t.surface)
                .border(1.0, t.border)
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut AppState| st.add_db_property(pt))
                .child(
                    text(format!("{} {}", pt.icon(), pt.display_label()))
                        .font(ui_ty::MICRO)
                        .color(t.ink),
                ),
        );
    }

    row()
        .key("db-add-prop-bar")
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(8.0)
        .center_y()
        .radius(radius::MD)
        .fill(t.surface_subtle)
        .border(1.0, t.border)
        .child(
            el().w(140.0)
                .px(8.0)
                .py(4.0)
                .radius(radius::SM)
                .fill(t.surface)
                .border(1.0, t.border)
                .child(
                    text_input(&s.db_new_prop_name, ui_ty::MICRO)
                        .key("db-new-prop-name")
                        .label("属性名")
                        .placeholder("属性名称（如 AI 摘要）", t.ink_placeholder)
                        .color(t.ink)
                        .w_full()
                        .on_edit(|st: &mut AppState| &mut st.db_new_prop_name),
                ),
        )
        .child(chips)
}

// ============================ 1. Table 视图 ============================

fn render_table_view(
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
            .child(text(prop.prop_type.icon()).font(ui_ty::MICRO).color(t.ink_muted))
            .child(
                text(prop.name.as_str())
                    .font(ui_ty::CAPTION)
                    .color(t.ink_secondary)
                    .truncate()
                    .grow(1.0)
                    .shrink(),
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
        for r in &qr.rows {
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
    let count_lbl = match locale {
        Locale::ZhCn => format!("共 {} 条", qr.rows.len()),
        Locale::EnUs => format!("{} rows", qr.rows.len()),
    };
    table.child(
        row()
            .key(format!("db-table-footer-{}", db_id))
            .w_full()
            .h(34.0)
            .px(10.0)
            .center_y()
            .hover(t.hover)
            .cursor(Cursor::Pointer)
            .on_press(move |st: &mut AppState| st.create_db_row_in_group(&db_add, None))
            .child(
                text(locale.t("+ 新建行", "+ New row"))
                    .font(ui_ty::CAPTION)
                    .color(t.ink_muted)
                    .grow(1.0),
            )
            .child(
                text(count_lbl)
                    .font(ui_ty::MICRO)
                    .color(t.ink_muted),
            ),
    )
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

fn render_board_view(
    db_id: &Id,
    qr: &DatabaseQueryResult,
    t: &NotionTheme,
    m: &LayoutMetrics,
) -> El {
    let status_prop = qr
        .properties
        .iter()
        .find(|p| matches!(p.prop_type, PropertyType::Status | PropertyType::Select));

    let mut lanes = row().key("db-board-view").w_full().gap(12.0);
    for (g_idx, grp) in qr.groups.iter().enumerate() {
        let mut cards = col().w_full().gap(8.0);
        for r in &grp.rows {
            let db_open = db_id.clone();
            let rid_open = r.page.id.clone();
            let mut meta = row().w_full().gap(6.0).center_y();
            for p in qr
                .properties
                .iter()
                .filter(|p| {
                    !matches!(p.prop_type, PropertyType::Title | PropertyType::Status)
                })
                .take(2)
            {
                let v = r.values.get(&p.id).unwrap_or(&PropertyValue::Empty);
                let txt = v.display_text();
                if txt.is_empty() {
                    continue;
                }
                if matches!(p.prop_type, PropertyType::Select | PropertyType::MultiSelect) {
                    meta = meta.child(tag_pill(&txt, option_color(p, &txt), t));
                } else {
                    meta = meta.child(
                        text(txt)
                            .font(ui_ty::MICRO)
                            .color(t.ink_muted)
                            .truncate(),
                    );
                }
            }

            // 快捷推进到下一状态列
            if let Some(sp) = status_prop {
                let db_adv = db_id.clone();
                let rid_adv = r.page.id.clone();
                let sp_id = sp.id.clone();
                meta = meta.child(el().grow(1.0)).child(
                    el().key(format!("bd-adv-{}", r.page.id))
                        .size(20.0, 20.0)
                        .radius(radius::XS)
                        .center()
                        .hover(t.active)
                        .cursor(Cursor::Pointer)
                        .help("切换下一状态")
                        .on_press(move |st: &mut AppState| {
                            st.cycle_db_cell_option(&db_adv, &rid_adv, &sp_id);
                        })
                        .child(text("→").font(ui_ty::MICRO).color(t.ink_muted)),
                );
            }

            cards = cards.child(
                col()
                    .key(format!("bd-card-{}", r.page.id))
                    .w_full()
                    .px(12.0)
                    .py(10.0)
                    .gap(8.0)
                    .radius(radius::MD)
                    .fill(t.surface)
                    .border(1.0, t.border)
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .on_press(move |st: &mut AppState| st.open_row_peek(&db_open, &rid_open))
                    .child(
                        text(if r.page.title.is_empty() {
                            "无标题"
                        } else {
                            r.page.title.as_str()
                        })
                        .font(ui_ty::SIDEBAR_ACTIVE)
                        .color(t.ink)
                        .wrap(),
                    )
                    .child(meta),
            );
        }

        let db_add = db_id.clone();
        let grp_key = grp.key.clone();
        let lane = col()
            .key(format!("bd-lane-{g_idx}"))
            .grow(1.0)
            .shrink()
            .min_w(if m.is_mobile() { 220.0 } else { 0.0 })
            .px(10.0)
            .py(10.0)
            .gap(10.0)
            .radius(radius::LG)
            .fill(t.surface_subtle)
            .border(1.0, t.border)
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(tag_pill(&grp.key, &grp.color, t))
                    .child(
                        text(format!("{}", grp.rows.len()))
                            .font(ui_ty::MICRO)
                            .color(t.ink_muted),
                    ),
            )
            .child(cards)
            .child(
                el().key(format!("bd-new-{g_idx}"))
                    .w_full()
                    .h(28.0)
                    .px(8.0)
                    .radius(radius::SM)
                    .center_y()
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .on_press(move |st: &mut AppState| {
                        st.create_db_row_in_group(&db_add, Some(&grp_key));
                    })
                    .child(text("+ 新建").font(ui_ty::CAPTION).color(t.ink_muted)),
            );
        lanes = lanes.child(lane);
    }
    lanes
}

// ============================ 3. Calendar 日历视图 ============================

fn render_calendar_view(
    db_id: &Id,
    qr: &DatabaseQueryResult,
    year: i32,
    month: u32,
    t: &NotionTheme,
    m: &LayoutMetrics,
) -> El {
    let date_prop = qr
        .properties
        .iter()
        .find(|p| p.prop_type == PropertyType::Date);
    let (first_wd, days_in_month) = month_calendar_grid(year, month);

    let nav = row()
        .w_full()
        .pb(8.0)
        .gap(8.0)
        .center_y()
        .child(
            text(format!("{year} 年 {month:02} 月"))
                .font(ui_ty::WORKSPACE)
                .color(t.ink)
                .grow(1.0),
        )
        .child(
            el().key("cal-prev")
                .h(26.0)
                .px(8.0)
                .radius(radius::SM)
                .center()
                .fill(t.surface_subtle)
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| st.step_db_calendar_month(-1))
                .child(text("‹ 上月").font(ui_ty::MICRO).color(t.ink_secondary)),
        )
        .child(
            el().key("cal-next")
                .h(26.0)
                .px(8.0)
                .radius(radius::SM)
                .center()
                .fill(t.surface_subtle)
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| st.step_db_calendar_month(1))
                .child(text("下月 ›").font(ui_ty::MICRO).color(t.ink_secondary)),
        );

    let mut week_hdr = row().w_full().fill(t.surface_subtle);
    for wd in ["日", "一", "二", "三", "四", "五", "六"] {
        week_hdr = week_hdr.child(
            el().grow(1.0)
                .h(26.0)
                .center()
                .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
                .child(text(wd).font(ui_ty::MICRO).color(t.ink_muted)),
        );
    }

    let total_cells = first_wd + days_in_month;
    let weeks = total_cells.div_ceil(7);
    let cell_h = if m.is_mobile() { 68.0 } else { 96.0 };

    let mut grid = col()
        .key("db-calendar-view")
        .w_full()
        .radius(radius::MD)
        .border(1.0, t.border)
        .fill(t.canvas)
        .child(week_hdr);

    for w in 0..weeks {
        let mut r_el = row().w_full();
        for d in 0..7 {
            let slot = w * 7 + d;
            let day_num = if slot >= first_wd && slot < first_wd + days_in_month {
                Some(slot - first_wd + 1)
            } else {
                None
            };
            let mut cell = col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .h(cell_h)
                .px(6.0)
                .py(5.0)
                .gap(4.0)
                .border_sides(
                    [0.0, if d < 6 { 1.0 } else { 0.0 }, if w + 1 < weeks { 1.0 } else { 0.0 }, 0.0],
                    t.divider,
                );
            if let Some(dn) = day_num {
                cell = cell.child(text(format!("{dn}")).font(ui_ty::MICRO).color(t.ink_muted));
                if let Some(dp) = date_prop {
                    for item in &qr.rows {
                        let date_txt = item
                            .values
                            .get(&dp.id)
                            .map(PropertyValue::display_text)
                            .unwrap_or_default();
                        if parse_iso_ymd(&date_txt) == Some((year, month, dn)) {
                            let db_c = db_id.clone();
                            let rid = item.page.id.clone();
                            cell = cell.child(
                                el().key(format!("cal-ev-{}", item.page.id))
                                    .w_full()
                                    .px(5.0)
                                    .py(3.0)
                                    .radius(radius::XS)
                                    .fill(t.blue_soft)
                                    .hover(t.active)
                                    .cursor(Cursor::Pointer)
                                    .on_press(move |st: &mut AppState| {
                                        st.open_row_peek(&db_c, &rid);
                                    })
                                    .child(
                                        text(item.page.title.as_str())
                                            .font(ui_ty::MICRO)
                                            .color(t.ink)
                                            .truncate(),
                                    ),
                            );
                        }
                    }
                }
            }
            r_el = r_el.child(cell);
        }
        grid = grid.child(r_el);
    }

    col().w_full().child(nav).child(grid)
}

// ============================ 4. List 列表视图 ============================

fn render_list_view(db_id: &Id, qr: &DatabaseQueryResult, t: &NotionTheme) -> El {
    let mut list = col().key("db-list-view").w_full().gap(2.0);
    for r in &qr.rows {
        let db_c = db_id.clone();
        let rid = r.page.id.clone();
        let mut right = row().gap(8.0).center_y();
        for p in qr
            .properties
            .iter()
            .filter(|p| p.prop_type != PropertyType::Title)
            .take(3)
        {
            let v = r.values.get(&p.id).unwrap_or(&PropertyValue::Empty);
            let txt = v.display_text();
            if txt.is_empty() {
                continue;
            }
            if matches!(
                p.prop_type,
                PropertyType::Status | PropertyType::Select | PropertyType::MultiSelect
            ) {
                right = right.child(tag_pill(&txt, option_color(p, &txt), t));
            } else {
                right = right.child(
                    text(txt)
                        .font(ui_ty::MICRO)
                        .color(t.ink_muted)
                        .truncate(),
                );
            }
        }
        list = list.child(
            row()
                .key(format!("list-row-{}", r.page.id))
                .w_full()
                .h(38.0)
                .px(10.0)
                .gap(8.0)
                .center_y()
                .radius(radius::MD)
                .border_sides([0.0, 0.0, 1.0, 0.0], t.divider)
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut AppState| st.open_row_peek(&db_c, &rid))
                .child(text("📄").font(ui_ty::CAPTION).color(t.ink_muted))
                .child(
                    text(r.page.title.as_str())
                        .font(ui_ty::SIDEBAR_ACTIVE)
                        .color(t.ink)
                        .truncate()
                        .grow(1.0)
                        .shrink(),
                )
                .child(right),
        );
    }
    list
}

// ============================ 5. Gallery 画廊视图 ============================

fn render_gallery_view(
    db_id: &Id,
    qr: &DatabaseQueryResult,
    t: &NotionTheme,
    m: &LayoutMetrics,
) -> El {
    let cols = if m.is_mobile() { 1 } else { 3 };
    let mut grid = col().key("db-gallery-view").w_full().gap(12.0);

    for chunk in qr.rows.chunks(cols) {
        let mut r_el = row().w_full().gap(12.0);
        for (idx, r) in chunk.iter().enumerate() {
            let db_c = db_id.clone();
            let rid = r.page.id.clone();
            let summary = qr
                .properties
                .iter()
                .find(|p| p.prop_type == PropertyType::Text)
                .and_then(|p| r.values.get(&p.id))
                .map(PropertyValue::display_text)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "点击打开详情与块正文…".to_string());

            let mut pills = row().gap(6.0).center_y();
            for p in qr
                .properties
                .iter()
                .filter(|p| {
                    matches!(
                        p.prop_type,
                        PropertyType::Status | PropertyType::Select | PropertyType::Number
                    )
                })
                .take(2)
            {
                let txt = r
                    .values
                    .get(&p.id)
                    .map(PropertyValue::display_text)
                    .unwrap_or_default();
                if !txt.is_empty() {
                    pills = pills.child(tag_pill(&txt, option_color(p, &txt), t));
                }
            }

            let cover_bg = match idx % 3 {
                0 => t.cover_warm_a,
                1 => t.cover_warm_b,
                _ => t.ai_soft,
            };

            r_el = r_el.child(
                col()
                    .key(format!("gal-card-{}", r.page.id))
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .radius(radius::LG)
                    .fill(t.surface)
                    .border(1.0, t.border)
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .on_press(move |st: &mut AppState| st.open_row_peek(&db_c, &rid))
                    .child(
                        el().w_full()
                            .h(88.0)
                            .px(14.0)
                            .py(12.0)
                            .fill(cover_bg)
                            .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
                            .child(
                                text(summary)
                                    .font(ui_ty::CAPTION)
                                    .color(t.ink_secondary)
                                    .wrap(),
                            ),
                    )
                    .child(
                        col()
                            .w_full()
                            .px(14.0)
                            .py(12.0)
                            .gap(8.0)
                            .child(
                                text(r.page.title.as_str())
                                    .font(ui_ty::WORKSPACE)
                                    .color(t.ink)
                                    .truncate(),
                            )
                            .child(pills),
                    ),
            );
        }
        for _ in chunk.len()..cols {
            r_el = r_el.child(el().grow(1.0).shrink().min_w(0.0));
        }
        grid = grid.child(r_el);
    }
    grid
}

// ============================ Row Peek 抽屉（Side / Center / Mobile Sheet） ============================

pub fn row_peek_overlay(s: &AppState, peek: &RowPeekState, t: &NotionTheme, m: &LayoutMetrics) -> El {
    let props = s
        .store
        .list_db_properties(&peek.database_id)
        .unwrap_or_default();
    let row_vals = s
        .store
        .query_database(&peek.database_id, &DbViewConfig::default(), None)
        .ok()
        .and_then(|qr| qr.rows.into_iter().find(|r| r.page.id == peek.row_id))
        .map(|r| r.values)
        .unwrap_or_default();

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
        // 移动端：圆角底部抽屉 Bottom Sheet
        col()
            .key("peek-backdrop")
            .w_full()
            .h_full()
            .fill(t.backdrop)
            .on_press(|st: &mut AppState| st.close_row_peek())
            .child(el().grow(1.0))
            .child(
                el().w_full()
                    .h((m.height * 0.78).max(360.0))
                    .radius(radius::XL)
                    .on_press(|_: &mut AppState| {})
                    .child(panel.w_full().h_full().radius(radius::XL)),
            )
    } else if is_center {
        // 桌面端 Center Peek
        col()
            .key("peek-backdrop")
            .w_full()
            .h_full()
            .pt(56.0)
            .pb(40.0)
            .px(24.0)
            .center_y()
            .fill(t.backdrop)
            .on_press(|st: &mut AppState| st.close_row_peek())
            .child(
                el().w(680.0)
                    .max_w(680.0)
                    .h((m.height - 112.0).clamp(420.0, 720.0))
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

fn option_color<'a>(prop: &'a DbProperty, name: &str) -> &'a str {
    prop.config
        .options
        .iter()
        .find(|o| o.name == name)
        .map(|o| o.color.as_str())
        .unwrap_or("gray")
}

fn tag_pill(label: &str, color: &str, t: &NotionTheme) -> El {
    el().px(7.0)
        .py(2.0)
        .radius(radius::SM)
        .fill(t.tag_bg(color))
        .child(
            text(label)
                .font(ui_ty::MICRO)
                .color(t.tag_fg(color))
                .truncate(),
        )
}
