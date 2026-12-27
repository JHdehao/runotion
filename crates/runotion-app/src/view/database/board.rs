//! 数据库看板视图（Board View，支持卡片跨列拖拽切换状态）

use super::{option_color, tag_pill};
use crate::state::AppState;
use crate::state::database::DbCardDragPayload;
use crate::theme::{NotionTheme, radius, ui_ty};
use crate::viewport::LayoutMetrics;
use rune::{Cursor, El, col, el, row, text};
use runotion_core::{DatabaseQueryResult, Id, PropertyType, PropertyValue};

pub(super) fn render_board_view(
    s: &AppState,
    db_id: &Id,
    qr: &DatabaseQueryResult,
    t: &NotionTheme,
    m: &LayoutMetrics,
) -> El {
    let group_prop = s.active_board_group_property();
    // 仅 Status / Select 选项型属性支持快捷循环推进；分组列被改写为其它类型时不得写入不匹配值
    let status_prop = group_prop
        .as_ref()
        .filter(|p| matches!(p.prop_type, PropertyType::Status | PropertyType::Select))
        .or_else(|| {
            qr.properties
                .iter()
                .find(|p| matches!(p.prop_type, PropertyType::Status | PropertyType::Select))
        });

    // 手机端泳道纵向堆叠（避免多列 min_w(220) 横向溢出无滚动）；桌面端保持横向分栏
    let mut lanes = if m.is_mobile() {
        col().key("db-board-view").w_full().gap(12.0)
    } else {
        row().key("db-board-view").w_full().gap(12.0)
    };
    for (g_idx, grp) in qr.groups.iter().enumerate() {
        let mut cards = col().w_full().gap(8.0);
        for r in &grp.rows {
            let db_open = db_id.clone();
            let rid_open = r.page.id.clone();
            let db_drag = db_id.clone();
            let rid_drag = r.page.id.clone();
            let rid_start = r.page.id.clone();
            let is_dragging_card = s.dragging_db_card_id.as_ref() == Some(&r.page.id);
            let card_title = if r.page.title.is_empty() {
                s.locale.t("无标题", "Untitled")
            } else {
                r.page.title.as_str()
            };

            let mut meta = row().w_full().gap(6.0).center_y();
            for p in qr
                .properties
                .iter()
                .filter(|p| !matches!(p.prop_type, PropertyType::Title | PropertyType::Status))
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
                        .help(s.locale.t("切换下一状态", "Cycle status"))
                        .on_press(move |st: &mut AppState| {
                            st.cycle_db_cell_option(&db_adv, &rid_adv, &sp_id);
                        })
                        .child(text("→").font(ui_ty::MICRO).color(t.ink_muted)),
                );
            }

            let mut card = col()
                .key(format!("bd-card-{}", r.page.id))
                .w_full()
                .px(12.0)
                .py(10.0)
                .gap(8.0)
                .radius(radius::MD)
                .fill(t.surface)
                .border(1.0, t.border)
                .hover(t.hover)
                .cursor(if is_dragging_card {
                    Cursor::Grabbing
                } else {
                    Cursor::Grab
                })
                .drag_payload(DbCardDragPayload {
                    database_id: db_drag,
                    row_id: rid_drag,
                })
                .drag_preview_label(card_title)
                .on_payload_drag_start(move |st: &mut AppState, _p, _tx| {
                    st.begin_db_card_drag(&rid_start);
                })
                .on_payload_drag_end(|st: &mut AppState, _o, _tx| {
                    st.end_db_card_drag();
                })
                .on_press(move |st: &mut AppState| st.open_row_peek(&db_open, &rid_open))
                .child(
                    text(card_title)
                        .font(ui_ty::SIDEBAR_ACTIVE)
                        .color(t.ink)
                        .wrap(),
                )
                .child(meta);
            if is_dragging_card {
                card = card.opacity(0.42);
            }
            cards = cards.child(card);
        }

        let db_add = db_id.clone();
        let db_accept = db_id.clone();
        let grp_key = grp.key.clone();
        let grp_hover = grp.key.clone();
        let grp_drop = grp.key.clone();
        let is_hover_lane = s.db_board_hover_lane.as_deref() == Some(grp.key.as_str());
        let lane_label = if grp.key == "未分类" {
            s.locale.t("未分类", "Uncategorized")
        } else {
            grp.key.as_str()
        };

        let mut lane = col()
            .key(format!("bd-lane-{g_idx}"))
            .shrink()
            .min_w(0.0);
        lane = if m.is_mobile() {
            lane.w_full()
        } else {
            lane.grow(1.0)
        };
        let lane = lane
            .px(10.0)
            .py(10.0)
            .gap(10.0)
            .radius(radius::LG)
            .fill(if is_hover_lane {
                t.ai_soft
            } else {
                t.surface_subtle
            })
            .border(
                if is_hover_lane { 1.5 } else { 1.0 },
                if is_hover_lane { t.blue } else { t.border },
            )
            .accepts_payload(move |_st: &AppState, payload| {
                payload
                    .downcast_ref::<DbCardDragPayload>()
                    .is_some_and(|p| p.database_id == db_accept)
            })
            .on_payload_hover(move |st: &mut AppState, hover, _tx| {
                if hover.left() {
                    st.clear_db_board_hover_lane(&grp_hover);
                } else {
                    st.set_db_board_hover_lane(&grp_hover);
                }
            })
            .on_payload_drop_as(
                move |st: &mut AppState, payload: &DbCardDragPayload, _pt, _tx| {
                    let _ = st.move_db_card_to_group(
                        &payload.database_id,
                        &payload.row_id,
                        &grp_drop,
                    );
                },
            )
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(tag_pill(lane_label, &grp.color, t))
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
                    .child(
                        text(s.locale.t("+ 新建", "+ New"))
                            .font(ui_ty::CAPTION)
                            .color(t.ink_muted),
                    ),
            );
        lanes = lanes.child(lane);
    }
    lanes
}
