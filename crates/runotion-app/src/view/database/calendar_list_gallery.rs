//! 数据库日历（Calendar）、列表（List）与画廊（Gallery）视图

use super::{option_color, tag_pill};
use crate::i18n::Locale;
use crate::state::AppState;
use crate::theme::{NotionTheme, radius, ui_ty};
use crate::viewport::LayoutMetrics;
use rune::{Cursor, El, col, el, row, text};
use runotion_core::{
    DatabaseQueryResult, Id, PropertyType, PropertyValue, month_calendar_grid, parse_iso_ymd,
};
use std::collections::HashMap;

pub(super) fn render_calendar_view(
    s: &AppState,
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

    const MONTHS_EN: [&str; 12] = [
        "January", "February", "March", "April", "May", "June", "July", "August",
        "September", "October", "November", "December",
    ];
    let month_title = match s.locale {
        Locale::ZhCn => format!("{year} 年 {month:02} 月"),
        Locale::EnUs => format!(
            "{} {year}",
            MONTHS_EN[(month.clamp(1, 12) - 1) as usize]
        ),
    };
    let nav = row()
        .w_full()
        .pb(8.0)
        .gap(8.0)
        .center_y()
        .child(
            text(month_title)
                .font(ui_ty::WORKSPACE)
                .color(t.ink)
                .grow(1.0),
        )
        .child(
            el().key("cal-today")
                .h(26.0)
                .px(8.0)
                .radius(radius::SM)
                .center()
                .fill(t.surface_subtle)
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| st.jump_db_calendar_today())
                .child(
                    text(s.locale.t("今天", "Today"))
                        .font(ui_ty::MICRO)
                        .color(t.ink),
                ),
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
                .child(
                    text(s.locale.t("‹ 上月", "‹ Prev"))
                        .font(ui_ty::MICRO)
                        .color(t.ink_secondary),
                ),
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
                .child(
                    text(s.locale.t("下月 ›", "Next ›"))
                        .font(ui_ty::MICRO)
                        .color(t.ink_secondary),
                ),
        );

    let mut week_hdr = row().w_full().fill(t.surface_subtle);
    let weekdays: [&str; 7] = match s.locale {
        Locale::ZhCn => ["日", "一", "二", "三", "四", "五", "六"],
        Locale::EnUs => ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"],
    };
    for wd in weekdays {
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

    // 一次性按 (年, 月, 日) 预分桶，避免每个日历格子重复遍历全部行并重复解析日期/分配字符串
    let events_by_day: HashMap<(i32, u32, u32), Vec<usize>> = {
        let mut buckets: HashMap<(i32, u32, u32), Vec<usize>> = HashMap::new();
        if let Some(dp) = date_prop {
            for (idx, item) in qr.rows.iter().enumerate() {
                let date_txt = item
                    .values
                    .get(&dp.id)
                    .map(PropertyValue::display_text)
                    .unwrap_or_default();
                if let Some(ymd) = parse_iso_ymd(&date_txt) {
                    buckets.entry(ymd).or_default().push(idx);
                }
            }
        }
        buckets
    };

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
                let db_add = db_id.clone();
                cell = cell.child(
                    row()
                        .w_full()
                        .center_y()
                        .child(
                            text(format!("{dn}"))
                                .font(ui_ty::MICRO)
                                .color(t.ink_muted)
                                .grow(1.0),
                        )
                        .child(
                            el().key(format!("cal-add-{year:04}-{month:02}-{dn:02}"))
                                .size(18.0, 18.0)
                                .radius(radius::XS)
                                .center()
                                .hover(t.hover)
                                .cursor(Cursor::Pointer)
                                .help(s.locale.t("在此日新建条目", "New item on this date"))
                                .on_press(move |st: &mut AppState| {
                                    st.create_db_row_on_date(&db_add, year, month, dn);
                                })
                                .child(text("+").font(ui_ty::MICRO).color(t.ink_muted)),
                        ),
                );
                if let Some(day_rows) = events_by_day.get(&(year, month, dn)) {
                    for &idx in day_rows {
                        let Some(item) = qr.rows.get(idx) else {
                            continue;
                        };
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
            r_el = r_el.child(cell);
        }
        grid = grid.child(r_el);
    }

    col().w_full().child(nav).child(grid)
}

// ============================ 4. List 列表视图 ============================


pub(super) fn render_list_view(db_id: &Id, qr: &DatabaseQueryResult, t: &NotionTheme) -> El {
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


pub(super) fn render_gallery_view(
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

