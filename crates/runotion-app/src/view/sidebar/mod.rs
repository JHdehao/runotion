//! Notion 1:1 左侧栏（桌面可折常驻 / 移动端滑出抽屉）

mod footer;
mod tree;

use crate::state::{AppState, NavView, SettingsTab};
use crate::theme::{NotionTheme, radius, ui_ty};
use crate::view::icons::{self, ic, sz};
use rune::{Cursor, El, Icon, ScrollSpec, col, el, row, text};
use runotion_core::{Id, Page};
use std::collections::HashMap;

pub fn sidebar_view(s: &AppState, t: &NotionTheme, system_dark: bool, is_drawer: bool) -> El {
    // 每帧只构建一次 parent -> children / id -> page 索引，避免目录树与自定义板块反复 O(n²) 扫描
    let page_by_id: HashMap<&Id, &Page> = s.pages.iter().map(|p| (&p.id, p)).collect();
    let page_by_str: HashMap<&str, &Page> =
        s.pages.iter().map(|p| (p.id.as_str(), p)).collect();
    let mut children_by_parent: HashMap<Option<Id>, Vec<&Page>> = HashMap::new();
    for p in &s.pages {
        let key = match &p.parent_id {
            Some(pid) if page_by_id.contains_key(pid) => Some(pid.clone()),
            _ => None,
        };
        children_by_parent.entry(key).or_default().push(p);
    }
    let mut tree_items: Vec<El> = Vec::new();
    tree::render_page_tree(
        s,
        &children_by_parent,
        None,
        0,
        is_drawer,
        t,
        &mut tree_items,
    );
    let mut tree_col = col().w_full().gap(1.0);
    for item in tree_items {
        tree_col = tree_col.child(item);
    }

    let mut recent_section = col().w_full().gap(1.0);
    if s.sidebar_prefs.show_recent {
        let recent_pages = s.recent_pages();
        if !recent_pages.is_empty() {
            let collapsed = s.sidebar_prefs.recent_collapsed;
            let show_chev =
                is_drawer || s.hovered_sidebar_row.as_deref() == Some("sb-recent-head");
            let mut recent_head = row()
                .key("sb-recent-head")
                .w_full()
                .px(6.0)
                .pt(12.0)
                .pb(4.0)
                .gap(5.0)
                .center_y()
                .radius(radius::SM)
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| {
                    st.update_sidebar_prefs(|p| p.recent_collapsed = !p.recent_collapsed);
                })
                .child(
                    text(s.locale.t("最近", "Recent"))
                        .font(ui_ty::SIDEBAR_SECTION)
                        .color(t.ink_muted),
                );
            if show_chev {
                recent_head = recent_head.child(
                    ic(
                        icons::chevron_toggle(collapsed),
                        sz::DESK_CHEVRON,
                        t.ink_muted,
                    )
                    .key(if collapsed {
                        "sb-recent-chev-collapsed"
                    } else {
                        "sb-recent-chev-expanded"
                    }),
                );
            }
            recent_head = recent_head.child(el().grow(1.0));
            if !is_drawer {
                recent_head = recent_head.on_hover_change(|st: &mut AppState, entered, _tx| {
                    if entered {
                        st.hovered_sidebar_row = Some("sb-recent-head".to_string());
                    } else if st.hovered_sidebar_row.as_deref() == Some("sb-recent-head") {
                        st.hovered_sidebar_row = None;
                    }
                });
            }
            recent_section = recent_section.child(recent_head);
            if !collapsed {
                for p in recent_pages {
                    recent_section = recent_section.child(tree::sidebar_quick_page_row(
                        s, p, "sb-rec", true, is_drawer, t,
                    ));
                }
            }
        }
    }

    let mut fav_section = col().w_full().gap(1.0);
    if s.sidebar_prefs.show_favorites && !s.favorites.is_empty() {
        let collapsed = s.sidebar_prefs.favorites_collapsed;
        let show_chev = is_drawer || s.hovered_sidebar_row.as_deref() == Some("sb-fav-head");
        let mut fav_head = row()
            .key("sb-fav-head")
            .w_full()
            .px(6.0)
            .pt(12.0)
            .pb(4.0)
            .gap(5.0)
            .center_y()
            .radius(radius::SM)
            .hover(t.hover)
            .cursor(Cursor::Pointer)
            .on_press(|st: &mut AppState| {
                st.update_sidebar_prefs(|p| p.favorites_collapsed = !p.favorites_collapsed);
            })
            .child(
                text(s.locale.t("收藏", "Favorites"))
                    .font(ui_ty::SIDEBAR_SECTION)
                    .color(t.ink_muted),
            );
        if show_chev {
            fav_head = fav_head.child(ic(
                icons::chevron_toggle(collapsed),
                sz::DESK_CHEVRON,
                t.ink_muted,
            ));
        }
        fav_head = fav_head.child(el().grow(1.0));
        if !is_drawer {
            fav_head = fav_head.on_hover_change(|st: &mut AppState, entered, _tx| {
                if entered {
                    st.hovered_sidebar_row = Some("sb-fav-head".to_string());
                } else if st.hovered_sidebar_row.as_deref() == Some("sb-fav-head") {
                    st.hovered_sidebar_row = None;
                }
            });
        }
        fav_section = fav_section.child(fav_head);
        if !collapsed {
            for p in &s.favorites {
                fav_section = fav_section.child(tree::sidebar_quick_page_row(
                    s, p, "sb-fav", false, is_drawer, t,
                ));
            }
        }
    }

    let workspace_head = row()
        .w_full()
        .h(44.0)
        .px(12.0)
        .center_y()
        .gap(8.0)
        .child(
            el().size(22.0, 22.0)
                .radius(radius::SM)
                .fill(t.ink)
                .center()
                .child(text("R").font(ui_ty::CAPTION).color(t.ai_on_accent)),
        )
        .child(
            text("Runotion")
                .font(ui_ty::WORKSPACE)
                .color(t.ink)
                .truncate()
                .grow(1.0),
        )
        .child(
            el().key("sb-collapse")
                .size(28.0, 28.0)
                .radius(radius::SM)
                .center()
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .help(s.locale.t("收起侧栏 (⌘\\)", "Collapse Sidebar (⌘\\)"))
                .on_press(move |st: &mut AppState| {
                    if is_drawer {
                        st.mobile_drawer_open = false;
                    } else {
                        st.sidebar_open = false;
                    }
                })
                .child(crate::view::sidebar_toggle_icon(t.ink_muted)),
        )
        .child(
            el().key("sb-new-page")
                .size(28.0, 28.0)
                .radius(radius::SM)
                .center()
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .help(s.locale.t("新建页面", "New Page"))
                .on_press(|st: &mut AppState| st.create_new_page(None))
                .child(ic(&icons::SQUARE_PEN, sz::DESK_ACTION, t.ink_secondary)),
        );

    let quick_nav = col()
        .w_full()
        .px(6.0)
        .gap(1.0)
        .child(nav_item(
            "nav-search",
            &icons::SEARCH,
            s.locale.t("搜索", "Search"),
            Some("⌘K"),
            s.palette_open,
            false,
            t,
            |st| st.open_palette(),
        ))
        .child(nav_item(
            "nav-ai",
            &icons::SPARKLE,
            "Runotion AI",
            None,
            s.nav_view == NavView::AiHome,
            true,
            t,
            |st| {
                st.open_view_from_sidebar(NavView::AiHome);
            },
        ))
        .child(nav_item(
            "nav-home",
            &icons::HOME,
            s.locale.t("主页", "Home"),
            None,
            s.nav_view == NavView::Home,
            false,
            t,
            |st| {
                st.open_view_from_sidebar(NavView::Home);
            },
        ))
        .child(nav_item(
            "nav-templates",
            &icons::LAYOUT_GRID,
            s.locale.t("模板库", "Templates"),
            Some("5"),
            s.templates_open,
            false,
            t,
            |st| {
                st.mobile_drawer_open = false;
                st.templates_open = !st.templates_open;
            },
        ));

    let show_private_actions = is_drawer || s.hovered_private_header;
    let priv_collapsed = s.sidebar_prefs.private_collapsed;
    let mut private_header = row()
        .key("sb-private-head")
        .w_full()
        .px(12.0)
        .pt(14.0)
        .pb(4.0)
        .gap(5.0)
        .center_y()
        .hover(t.hover)
        .cursor(Cursor::Pointer)
        .on_press(|st: &mut AppState| {
            st.update_sidebar_prefs(|p| p.private_collapsed = !p.private_collapsed);
        })
        .child(
            text(s.locale.t("私人空间", "Private"))
                .font(ui_ty::SIDEBAR_SECTION)
                .color(t.ink_muted),
        );
    if show_private_actions {
        private_header = private_header.child(ic(
            icons::chevron_toggle(priv_collapsed),
            sz::DESK_CHEVRON,
            t.ink_muted,
        ));
    }
    private_header = private_header.child(el().grow(1.0));
    if !is_drawer {
        private_header = private_header.on_hover_change(|st: &mut AppState, entered, _tx| {
            st.hovered_private_header = entered;
        });
    }
    if show_private_actions {
        private_header = private_header
            .child(
                el().key("sb-add-db")
                    .size(22.0, 22.0)
                    .radius(radius::XS)
                    .center()
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .help(s.locale.t("新建多视图数据库", "New Database"))
                    .on_press(|st: &mut AppState| st.create_new_database(None))
                    .child(ic(&icons::TABLE, sz::DESK_SM, t.ink_muted)),
            )
            .child(
                el().key("sb-add-root")
                    .size(22.0, 22.0)
                    .radius(radius::XS)
                    .center()
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .help(s.locale.t("在私人空间新建页面", "New Page in Private"))
                    .on_press(|st: &mut AppState| st.create_new_page(None))
                    .child(ic(&icons::PLUS, sz::DESK_SM, t.ink_muted)),
            );
    }

    let mut scroll_body = col()
        .key("sb-scroll")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    if s.sidebar_prefs.show_recent {
        scroll_body = scroll_body.child(el().w_full().px(6.0).child(recent_section));
    }
    if s.sidebar_prefs.show_favorites {
        scroll_body = scroll_body.child(el().w_full().px(6.0).child(fav_section));
    }
    if s.sidebar_prefs.show_private {
        scroll_body = scroll_body.child(private_header);
        if !s.sidebar_prefs.private_collapsed {
            scroll_body = scroll_body.child(el().w_full().px(6.0).pb(8.0).child(tree_col));
        }
    }

    // 用户自定义侧边栏板块列表
    for sec in &s.sidebar_prefs.custom_sections {
        let sid_toggle = sec.id.clone();
        let sid_add = sec.id.clone();
        let head_key = format!("sb-sec-head-{}", sec.id);
        let hover_key = head_key.clone();
        let show_sec_actions =
            is_drawer || s.hovered_sidebar_row.as_deref() == Some(head_key.as_str());
        let mut sec_col = col().key(format!("sb-sec-{}", sec.id)).w_full().gap(1.0);
        let mut sec_header = row()
            .key(head_key)
            .w_full()
            .px(12.0)
            .pt(12.0)
            .pb(4.0)
            .gap(5.0)
            .center_y()
            .hover(t.hover)
            .cursor(Cursor::Pointer)
            .on_press(move |st: &mut AppState| st.toggle_sidebar_section_collapse(&sid_toggle))
            .child(
                text(sec.title.as_str())
                    .font(ui_ty::SIDEBAR_SECTION)
                    .color(t.ink_muted)
                    .truncate(),
            );
        if show_sec_actions {
            sec_header = sec_header.child(ic(
                icons::chevron_toggle(sec.collapsed),
                sz::DESK_CHEVRON,
                t.ink_muted,
            ));
        }
        sec_header = sec_header.child(el().grow(1.0));
        if show_sec_actions {
            sec_header = sec_header.child(
                el().key(format!("sb-sec-pin-{}", sec.id))
                    .size(22.0, 22.0)
                    .radius(radius::XS)
                    .center()
                    .hover(t.hover)
                    .help(s.locale.t("将当前页面加入此板块", "Add Current Page to Section"))
                    .on_press(move |st: &mut AppState| {
                        if let Some(pid) = st.active_page_id.clone() {
                            st.toggle_page_in_section(&sid_add, &pid);
                        }
                    })
                    .child(ic(&icons::PLUS, sz::DESK_SM, t.ink_muted)),
            );
        }
        if !is_drawer {
            sec_header = sec_header.on_hover_change(move |st: &mut AppState, entered, _tx| {
                if entered {
                    st.hovered_sidebar_row = Some(hover_key.clone());
                } else if st.hovered_sidebar_row.as_deref() == Some(hover_key.as_str()) {
                    st.hovered_sidebar_row = None;
                }
            });
        }
        sec_col = sec_col.child(sec_header);
        if !sec.collapsed {
            let mut items = col().w_full().px(6.0).gap(1.0);
            let mut any = false;
            for raw_pid in &sec.page_ids {
                if let Some(page) = page_by_str.get(raw_pid.as_str()).copied() {
                    any = true;
                    items = items.child(tree::sidebar_quick_page_row(
                        s,
                        page,
                        &format!("sb-sec-{}", sec.id),
                        false,
                        is_drawer,
                        t,
                    ));
                }
            }
            if !any {
                items = items.child(
                    el().px(10.0)
                        .py(4.0)
                        .child(
                        text(s.locale.t("暂无页面，点 + 加入当前页", "No pages yet — tap + to add current page"))
                            .font(ui_ty::MICRO)
                            .color(t.ink_placeholder),
                    ),
                );
            }
            sec_col = sec_col.child(items);
        }
        scroll_body = scroll_body.child(sec_col);
    }

    // 底部轻入口：`+ 添加板块`（对齐 Notion 左侧栏自定义添加板块）
    scroll_body = scroll_body.child(
        el().w_full().px(6.0).pt(8.0).pb(14.0).child(
            row()
                .key("sb-add-section-shortcut")
                .w_full()
                .h(28.0)
                .px(8.0)
                .gap(6.0)
                .center_y()
                .radius(radius::MD)
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| {
                    st.open_settings(SettingsTab::Sidebar);
                    st.new_section_name.focused = true;
                })
                .child(ic(&icons::PLUS, sz::DESK_SM, t.ink_muted))
                .child(
                    text(s.locale.t("添加板块", "Add Section"))
                        .font(ui_ty::CAPTION)
                        .color(t.ink_muted),
                ),
        ),
    );

    let footer = footer::sidebar_footer(s, t, system_dark);

    let mut root = col()
        .w_full()
        .h_full()
        .fill(t.sidebar)
        .border_sides([0.0, 1.0, 0.0, 0.0], t.border)
        .child(workspace_head);
    if s.sidebar_prefs.show_quick_nav {
        root = root.child(quick_nav);
    }
    root.child(scroll_body).child(footer)
}

#[allow(clippy::too_many_arguments)]
fn nav_item(
    key: &'static str,
    glyph: &'static Icon,
    label: &str,
    hint: Option<&str>,
    active: bool,
    ai_accent: bool,
    t: &NotionTheme,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    let icon_color = if ai_accent {
        t.ai_accent
    } else if active {
        t.ink
    } else {
        t.ink_muted
    };
    let text_color = if active { t.ink } else { t.ink_secondary };

    let mut r = row()
        .key(key)
        .w_full()
        .h(32.0)
        .px(8.0)
        .gap(9.0)
        .center_y()
        .radius(radius::MD)
        .fill(if active {
            t.active
        } else {
            rune::Color::TRANSPARENT
        })
        .hover(t.hover)
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .child(
            el().w(20.0)
                .center()
                .child(ic(glyph, sz::DESK_NAV, icon_color)),
        )
        .child(
            text(label)
                .font(if active {
                    ui_ty::SIDEBAR_ACTIVE
                } else {
                    ui_ty::SIDEBAR_ITEM
                })
                .color(text_color)
                .truncate()
                .grow(1.0),
        );

    if let Some(h) = hint {
        r = r.child(text(h).font(ui_ty::MICRO).color(t.ink_muted));
    }
    r
}

