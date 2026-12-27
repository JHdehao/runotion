//! 左侧栏页面目录树（私人空间层级树 + 最近/收藏/自定义板块快捷行）

use crate::state::drag_reorder::{PageDragPayload, PageDropZone};
use crate::state::{AppState, NavView};
use crate::theme::{NotionTheme, radius, ui_ty};
use crate::view::icons::{self, ic, sz};
use rune::{Cursor, El, col, el, row, text};
use runotion_core::{Id, Page};
use std::collections::HashMap;

const MAX_PAGE_TREE_DEPTH: usize = 32;

pub(super) fn render_page_tree(
    s: &AppState,
    children_by_parent: &HashMap<Option<Id>, Vec<&Page>>,
    parent: Option<&Id>,
    depth: usize,
    is_drawer: bool,
    t: &NotionTheme,
    out: &mut Vec<El>,
) {
    if depth >= MAX_PAGE_TREE_DEPTH {
        return;
    }
    let key = parent.cloned();
    let Some(children) = children_by_parent.get(&key) else {
        return;
    };
    for p in children {
        let has_kids = children_by_parent
            .get(&Some(p.id.clone()))
            .is_some_and(|v| !v.is_empty());
        let expanded = s.expanded_pages.contains(&p.id);
        out.push(sidebar_page_row(s, p, depth, has_kids, expanded, is_drawer, t));
        if has_kids && expanded {
            render_page_tree(s, children_by_parent, Some(&p.id), depth + 1, is_drawer, t, out);
        }
    }
}

/// 「最近」/「收藏」快捷入口行（与私人空间行拥有同等权限：悬停显示 `+` 与 `•••` 完整页面操作菜单）
pub(super) fn sidebar_quick_page_row(
    s: &AppState,
    page: &Page,
    key_prefix: &str,
    from_recent: bool,
    is_drawer: bool,
    t: &NotionTheme,
) -> El {
    let row_key = format!("{key_prefix}-{}", page.id);
    let active = s.nav_view == NavView::Page && s.active_page_id.as_ref() == Some(&page.id);
    let menu_open_here = s
        .page_menu
        .as_ref()
        .is_some_and(|m| m.page_id == page.id && m.from_recent == from_recent);
    let show_row_actions =
        is_drawer || menu_open_here || s.hovered_sidebar_row.as_deref() == Some(row_key.as_str());
    let pid_open = page.id.clone();
    let pid_child = page.id.clone();
    let pid_menu = page.id.clone();
    let hover_key = row_key.clone();
    let title_str = if page.title.is_empty() {
        s.locale.t("无标题", "Untitled")
    } else {
        page.title.as_str()
    };

    let mut row_el = row()
        .key(row_key)
        .w_full()
        .h(28.0)
        .pl(8.0)
        .pr(4.0)
        .gap(6.0)
        .center_y()
        .radius(radius::MD)
        .fill(if active {
            t.active
        } else {
            rune::Color::TRANSPARENT
        })
        .hover(t.hover)
        .cursor(Cursor::Pointer)
        .on_press(move |st: &mut AppState| st.open_page_from_sidebar(&pid_open));

    if !is_drawer {
        row_el = row_el.on_hover_change(move |st: &mut AppState, entered, _tx| {
            if entered {
                st.hovered_sidebar_row = Some(hover_key.clone());
            } else if st.hovered_sidebar_row.as_deref() == Some(hover_key.as_str()) {
                st.hovered_sidebar_row = None;
            }
        });
    }

    row_el = row_el
        .child(
            el().w(18.0).center().child(ic(
                icons::page_kind(page.kind),
                sz::DESK_ITEM,
                if active { t.ink } else { t.ink_muted },
            )),
        )
        .child(
            text(title_str)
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

    if show_row_actions {
        row_el = row_el
            .child(
                el().key(format!("{key_prefix}-add-{}", page.id))
                    .size(22.0, 22.0)
                    .radius(radius::XS)
                    .center()
                    .hover(t.active)
                    .help(s.locale.t("添加子页面", "Add Subpage"))
                    .on_press(move |st: &mut AppState| st.create_new_page(Some(pid_child.clone())))
                    .child(ic(&icons::PLUS, sz::DESK_SM, t.ink_muted)),
            )
            .child(
                el().key(format!("{key_prefix}-more-{}", page.id))
                    .size(22.0, 22.0)
                    .radius(radius::XS)
                    .center()
                    .hover(t.active)
                    .help(s.locale.t("页面操作菜单", "Page Actions"))
                    .on_press(move |st: &mut AppState| st.open_page_menu(&pid_menu, from_recent))
                    .child(ic(&icons::MORE_HORIZONTAL, sz::DESK_SM, t.ink_muted)),
            );
    }

    row_el
}

fn sidebar_page_row(
    s: &AppState,
    page: &Page,
    depth: usize,
    has_kids: bool,
    expanded: bool,
    is_drawer: bool,
    t: &NotionTheme,
) -> El {
    let row_key = format!("sb-p-{}", page.id);
    let active = s.nav_view == NavView::Page && s.active_page_id.as_ref() == Some(&page.id);
    let menu_open_here = s
        .page_menu
        .as_ref()
        .is_some_and(|m| m.page_id == page.id && !m.from_recent);
    let show_row_actions =
        is_drawer || menu_open_here || s.hovered_sidebar_row.as_deref() == Some(row_key.as_str());
    let pid_open = page.id.clone();
    let pid_expand = page.id.clone();
    let pid_child = page.id.clone();
    let pid_menu = page.id.clone();
    let pid_drag = page.id.clone();
    let pid_drag_start = page.id.clone();
    let pid_accept = page.id.clone();
    let pid_drop_hover = page.id.clone();
    let pid_drop = page.id.clone();
    let is_dragging_me = s.dragging_page_id.as_ref() == Some(&page.id);
    let drop_zone = s
        .page_drop_target
        .as_ref()
        .filter(|dt| dt.target_page_id == page.id)
        .map(|dt| dt.zone);
    let hover_key = row_key.clone();
    let indent = 8.0 + (depth as f32) * 14.0;
    let page_icon = icons::page_kind(page.kind);
    let title_str = if page.title.is_empty() {
        s.locale.t("无标题", "Untitled")
    } else {
        page.title.as_str()
    };

    let mut row_el = row()
        .key(row_key)
        .w_full()
        .h(30.0)
        .pl(indent)
        .pr(6.0)
        .gap(5.0)
        .center_y()
        .radius(radius::MD)
        .fill(if drop_zone == Some(PageDropZone::Inside) {
            t.ai_soft
        } else if active {
            t.active
        } else {
            rune::Color::TRANSPARENT
        })
        .border(
            if drop_zone == Some(PageDropZone::Inside) {
                1.5
            } else {
                0.0
            },
            t.blue,
        )
        .hover(t.hover)
        .cursor(if is_dragging_me {
            Cursor::Grabbing
        } else {
            Cursor::Pointer
        })
        .drag_payload(PageDragPayload { page_id: pid_drag })
        .drag_preview_label(title_str)
        .on_payload_drag_start(move |st: &mut AppState, _p, _tx| {
            st.begin_page_drag(&pid_drag_start);
        })
        .on_payload_drag_end(|st: &mut AppState, _outcome, _tx| {
            st.end_page_drag();
        })
        .on_press(move |st: &mut AppState| st.open_page_from_sidebar(&pid_open));
    if is_dragging_me {
        row_el = row_el.opacity(0.42);
    }

    if !is_drawer {
        row_el = row_el.on_hover_change(move |st: &mut AppState, entered, _tx| {
            if entered {
                st.hovered_sidebar_row = Some(hover_key.clone());
            } else if st.hovered_sidebar_row.as_deref() == Some(hover_key.as_str()) {
                st.hovered_sidebar_row = None;
            }
        });
    }

    let leading = if has_kids {
        el().key(format!("sb-exp-{}", page.id))
            .size(18.0, 18.0)
            .radius(radius::XS)
            .center()
            .hover(t.active)
            .on_press(move |st: &mut AppState| {
                if st.expanded_pages.contains(&pid_expand) {
                    st.expanded_pages.remove(&pid_expand);
                } else {
                    st.expanded_pages.insert(pid_expand.clone());
                }
            })
            .child(if show_row_actions {
                ic(icons::chevron_toggle(!expanded), sz::DESK_CHEVRON, t.ink_muted)
            } else {
                el()
            })
    } else {
        el().w(18.0)
    };

    row_el = row_el
        .child(leading)
        .child(
            el().w(18.0).center().child(ic(
                page_icon,
                sz::DESK_ITEM,
                if active { t.ink } else { t.ink_muted },
            )),
        )
        .child(
            text(title_str)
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

    if show_row_actions {
        row_el = row_el
            .child(
                el().key(format!("sb-add-{}", page.id))
                    .size(22.0, 22.0)
                    .radius(radius::XS)
                    .center()
                    .hover(t.active)
                    .help(s.locale.t("添加子页面", "Add Subpage"))
                    .on_press(move |st: &mut AppState| st.create_new_page(Some(pid_child.clone())))
                    .child(ic(&icons::PLUS, sz::DESK_SM, t.ink_muted)),
            )
            .child(
                el().key(format!("sb-more-{}", page.id))
                    .size(22.0, 22.0)
                    .radius(radius::XS)
                    .center()
                    .hover(t.active)
                    .help(s.locale.t("页面操作菜单", "Page Actions"))
                    .on_press(move |st: &mut AppState| st.open_page_menu(&pid_menu, false))
                    .child(ic(&icons::MORE_HORIZONTAL, sz::DESK_SM, t.ink_muted)),
            );
    }

    let mut wrap = col()
        .key(format!("sb-wrap-{}", page.id))
        .w_full()
        .accepts_payload(move |_st: &AppState, payload| {
            payload
                .downcast_ref::<PageDragPayload>()
                .is_some_and(|p| p.page_id != pid_accept)
        })
        .on_payload_hover(move |st: &mut AppState, hover, _tx| {
            if hover.left() {
                st.clear_page_drag_hover(&pid_drop_hover);
            } else if let Some(pt) = hover.point() {
                let ratio = if pt.h > 0.0 { pt.y / pt.h } else { 0.5 };
                let zone = if ratio < 0.28 {
                    PageDropZone::Before
                } else if ratio > 0.72 {
                    PageDropZone::After
                } else {
                    PageDropZone::Inside
                };
                st.update_page_drag_hover(&pid_drop_hover, zone);
            }
        })
        .on_payload_drop_as(
            move |st: &mut AppState, payload: &PageDragPayload, pt, _tx| {
                let ratio = if pt.h > 0.0 { pt.y / pt.h } else { 0.5 };
                let zone = if ratio < 0.28 {
                    PageDropZone::Before
                } else if ratio > 0.72 {
                    PageDropZone::After
                } else {
                    PageDropZone::Inside
                };
                let _ = st.reorder_or_nest_page(&payload.page_id, &pid_drop, zone);
            },
        );

    if drop_zone == Some(PageDropZone::Before) {
        wrap = wrap.child(
            el().w_full()
                .pl(indent)
                .pr(6.0)
                .child(el().w_full().h(2.0).radius(1.0).fill(t.blue)),
        );
    }
    wrap = wrap.child(row_el);
    if drop_zone == Some(PageDropZone::After) {
        wrap = wrap.child(
            el().w_full()
                .pl(indent)
                .pr(6.0)
                .child(el().w_full().h(2.0).radius(1.0).fill(t.blue)),
        );
    }
    wrap
}
