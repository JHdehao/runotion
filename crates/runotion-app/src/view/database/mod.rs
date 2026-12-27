//! Phase 3：Notion 1:1 数据库视图引擎子模块（Table / Board / Calendar / List / Gallery + Row Peek）

mod board;
mod calendar_list_gallery;
mod row_peek;
mod table;

pub use row_peek::row_peek_overlay;

use crate::i18n::Locale;
use crate::state::AppState;
use crate::state::database::property_type_label;
use crate::theme::{NotionTheme, PageTypography, radius, ui_ty};
use crate::viewport::LayoutMetrics;
use board::render_board_view;
use calendar_list_gallery::{render_calendar_view, render_gallery_view, render_list_view};
use rune::{Cursor, El, ScrollSpec, col, el, row, text, text_input};
use runotion_core::{DbProperty, DbViewType, Id, Page, PropertyType, Store};
use table::render_table_view;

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
            DbViewType::Table => render_table_view(s, &page.id, qr, s.locale, t, m, false),
            DbViewType::Board => render_board_view(s, &page.id, qr, t, m),
            DbViewType::Calendar => {
                render_calendar_view(s, &page.id, qr, s.db_cal_year, s.db_cal_month, t, m)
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
            text(s.locale.t(
                "（关联的数据库已移入回收站或不存在）",
                "(Linked database was moved to trash or no longer exists)",
            ))
            .font(ui_ty::CAPTION)
            .color(t.ink_muted),
        );
    };
    // 命中 AppState 内嵌数据库查询缓存；仅缓存缺失时按保存视图配置回退查询一次
    let cached_qr = s.inline_db_queries.get(database_id).cloned().or_else(|| {
        let cfg = s.database_view_config(database_id);
        s.store.query_database(database_id, &cfg, None).ok()
    });
    let Some(qr) = cached_qr else {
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
                        .child(
                            text(s.locale.t("+ 新建", "+ New"))
                                .font(ui_ty::MICRO)
                                .color(t.ink_inverse),
                        ),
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
                        .child(
                            text(s.locale.t("↗ 全屏", "↗ Open"))
                                .font(ui_ty::MICRO)
                                .color(t.ink_secondary),
                        ),
                ),
        )
        .child(
            el().w_full()
                .px(8.0)
                .py(6.0)
                .child(render_table_view(s, database_id, &qr, s.locale, t, m, true)),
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
    let mut seen_types = std::collections::HashSet::new();
    for v in &s.db_views {
        let active = s.active_db_view_id.as_ref() == Some(&v.id);
        let vid = v.id.clone();
        let vt_lbl = view_type_label(v.view_type, s.locale);
        let first_of_type = seen_types.insert(v.view_type.as_str());
        let tab_key = if first_of_type {
            format!("db-tab-{}", v.view_type.as_str())
        } else {
            format!("db-tab-{}", v.id)
        };
        let display_label = if first_of_type {
            if m.is_mobile() {
                vt_lbl.to_string()
            } else {
                format!("{} {}", v.view_type.icon(), vt_lbl)
            }
        } else {
            format!("{} {}", v.view_type.icon(), v.name)
        };
        tabs = tabs.child(
            el().key(tab_key)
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
                    text(display_label)
                        .font(if active {
                            ui_ty::SIDEBAR_ACTIVE
                        } else {
                            ui_ty::CAPTION
                        })
                        .color(if active { t.ink } else { t.ink_secondary }),
                ),
        );
    }
    tabs = tabs.child(
        el().key("db-add-view-btn")
            .h(26.0)
            .px(7.0)
            .radius(radius::SM)
            .center()
            .hover(t.hover)
            .cursor(Cursor::Pointer)
            .help(s.locale.t("新增表格视图", "Add new view"))
            .on_press(|st: &mut AppState| st.add_db_view(DbViewType::Table))
            .child(text("+").font(ui_ty::CAPTION).color(t.ink_muted)),
    );
    if s.db_views.len() > 1 {
        tabs = tabs.child(
            el().key("db-del-view-btn")
                .h(26.0)
                .px(6.0)
                .radius(radius::SM)
                .center()
                .hover(t.danger_soft)
                .cursor(Cursor::Pointer)
                .help(s.locale.t("删除当前视图", "Delete active view"))
                .on_press(|st: &mut AppState| st.delete_active_db_view())
                .child(text("×").font(ui_ty::CAPTION).color(t.ink_muted)),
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
        actions = actions.child(db_search_box(s, t, false));
    }

    let active_vt = s
        .active_db_view()
        .map(|v| v.view_type)
        .unwrap_or(DbViewType::Table);
    if active_vt == DbViewType::Board
        && let Some(gp) = s.active_board_group_property()
    {
        let grp_label = match s.locale {
            Locale::ZhCn => format!("分组: {}", gp.name),
            Locale::EnUs => format!("Group: {}", gp.name),
        };
        actions = actions.child(
            el().key("db-group-by-btn")
                .h(26.0)
                .px(8.0)
                .radius(radius::SM)
                .center()
                .fill(t.surface_subtle)
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .help(s.locale.t("切换看板分组属性列", "Switch board group property"))
                .on_press(|st: &mut AppState| st.cycle_db_board_group_property())
                .child(text(grp_label).font(ui_ty::MICRO).color(t.ink_secondary)),
        );
    }
    if !m.is_mobile() {
        actions = actions.child(
            el().key("db-export-csv-btn")
                .h(26.0)
                .px(8.0)
                .radius(radius::SM)
                .center()
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .help(s.locale.t("导出当前数据库为 CSV", "Export database to CSV"))
                .on_press(|st: &mut AppState| {
                    if let Err(e) = st.export_active_database_csv(None) {
                        st.status_toast = Some(e);
                    }
                })
                .child(text(s.locale.t("导出 CSV", "CSV")).font(ui_ty::MICRO).color(t.ink_secondary)),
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
            .child(db_search_box(s, t, true))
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


/// 数据库搜索框：桌面端收窄嵌入工具行，移动端占满整行避免被隐藏
fn db_search_box(s: &AppState, t: &NotionTheme, full_width: bool) -> El {
    let mut box_el = el();
    box_el = if full_width {
        box_el.w_full().h(30.0)
    } else {
        box_el.w(148.0).h(26.0)
    };
    box_el
        .px(8.0)
        .radius(radius::SM)
        .fill(t.surface_subtle)
        .border(1.0, t.border)
        .center_y()
        .child(
            text_input(&s.db_search, ui_ty::MICRO)
                .key("db-search-input")
                .label(s.locale.t("搜索记录", "Search records"))
                .placeholder(
                    s.locale.t("搜索记录...", "Search records..."),
                    t.ink_placeholder,
                )
                .color(t.ink)
                .w_full()
                .on_edit(|st: &mut AppState| &mut st.db_search)
                .on_submit(|st: &mut AppState, _tx| st.reload_active_database()),
        )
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
                    text(format!(
                        "{} {}",
                        pt.icon(),
                        property_type_label(pt, s.locale)
                    ))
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
                        .label(s.locale.t("属性名", "Property Name"))
                        .placeholder(
                            s.locale.t("属性名称（如 AI 摘要）", "Property name (e.g. AI Summary)"),
                            t.ink_placeholder,
                        )
                        .color(t.ink)
                        .w_full()
                        .on_edit(|st: &mut AppState| &mut st.db_new_prop_name)
                        .on_submit(|st: &mut AppState, _tx| {
                            st.add_db_property(PropertyType::Text)
                        }),
                ),
        )
        .child(chips)
}

// ============================ 1. Table 视图 ============================


pub(super) fn option_color<'a>(prop: &'a DbProperty, name: &str) -> &'a str {
    prop.config
        .options
        .iter()
        .find(|o| o.name == name)
        .map(|o| o.color.as_str())
        .unwrap_or("gray")
}


pub(super) fn tag_pill(label: &str, color: &str, t: &NotionTheme) -> El {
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
