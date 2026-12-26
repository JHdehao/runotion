//! Notion 1:1 左侧栏（桌面可折常驻 / 移动端滑出抽屉）

use crate::state::drag_reorder::{PageDragPayload, PageDropZone};
use crate::state::{AppState, NavView, SettingsTab};
use crate::theme::{NotionTheme, radius, ui_ty};
use crate::view::icons::{self, ic, sz};
use rune::{Cursor, El, Icon, ScrollSpec, col, el, row, text};
use runotion_core::{Id, Page};

pub fn sidebar_view(s: &AppState, t: &NotionTheme, system_dark: bool, is_drawer: bool) -> El {
    let mut tree_items: Vec<El> = Vec::new();
    render_page_tree(s, None, 0, is_drawer, t, &mut tree_items);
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
                    recent_section = recent_section.child(sidebar_quick_page_row(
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
                fav_section = fav_section.child(sidebar_quick_page_row(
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
                .help("收起侧栏 (⌘\\)")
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
                .help("新建页面")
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
                    .help("新建多视图数据库")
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
                    .help("在私人空间新建页面")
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
                    .help("将当前页面加入此板块")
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
                if let Some(page) = s.pages.iter().find(|p| p.id.as_str() == raw_pid) {
                    any = true;
                    items = items.child(sidebar_quick_page_row(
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
                        .child(text("暂无页面，点 + 加入当前页").font(ui_ty::MICRO).color(t.ink_placeholder)),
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

    let trash_badge = if s.trash.is_empty() {
        None
    } else {
        Some(format!("{}", s.trash.len()))
    };

    // 左下角收敛为单行极简工具栏：左侧统一「⚙ 设置」入口 + 右侧轻量「回收站」「主题」图标钮
    let footer = row()
        .key("sb-footer")
        .w_full()
        .h(44.0)
        .px(8.0)
        .gap(4.0)
        .center_y()
        .border_sides([1.0, 0.0, 0.0, 0.0], t.divider)
        .child(
            row()
                .key("nav-settings")
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .h(30.0)
                .px(8.0)
                .gap(8.0)
                .center_y()
                .radius(radius::MD)
                .fill(if s.settings_open {
                    t.active
                } else {
                    rune::Color::TRANSPARENT
                })
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .help(s.locale.t("常规、侧边栏、AI 与同步设置", "Settings"))
                .on_press(|st: &mut AppState| st.open_settings(SettingsTab::General))
                .child(ic(&icons::SETTINGS, sz::DESK_ACTION, t.ink_muted))
                .child(
                    text(s.locale.t("设置", "Settings"))
                        .font(ui_ty::SIDEBAR_ITEM)
                        .color(if s.settings_open {
                            t.ink
                        } else {
                            t.ink_secondary
                        })
                        .truncate(),
                ),
        )
        .child(
            row()
                .key("nav-trash")
                .h(28.0)
                .px(6.0)
                .gap(4.0)
                .center_y()
                .radius(radius::SM)
                .fill(if s.trash_open {
                    t.active
                } else {
                    rune::Color::TRANSPARENT
                })
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .help(s.locale.t("回收站", "Trash"))
                .on_press(|st: &mut AppState| st.trash_open = !st.trash_open)
                .child(ic(&icons::TRASH, sz::DESK_ACTION, t.ink_muted))
                .child(if let Some(badge) = trash_badge {
                    text(badge).font(ui_ty::MICRO).color(t.ink_muted)
                } else {
                    el()
                }),
        )
        .child(
            el().key("nav-theme")
                .size(28.0, 28.0)
                .radius(radius::SM)
                .center()
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .help(if t.dark {
                    s.locale.t("切换浅色纸白", "Light Mode")
                } else {
                    s.locale.t("切换深炭暗色", "Dark Mode")
                })
                .on_press(move |st: &mut AppState| st.theme_mode = st.theme_mode.toggle(system_dark))
                .child(ic(
                    icons::theme_icon(s.theme_mode.resolve_dark(system_dark)),
                    sz::DESK_ACTION,
                    t.ink_muted,
                )),
        );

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

fn render_page_tree(
    s: &AppState,
    parent: Option<&Id>,
    depth: usize,
    is_drawer: bool,
    t: &NotionTheme,
    out: &mut Vec<El>,
) {
    let children: Vec<&Page> = s
        .pages
        .iter()
        .filter(|p| p.parent_id.as_ref() == parent)
        .collect();
    for p in children {
        let has_kids = s.pages.iter().any(|c| c.parent_id.as_ref() == Some(&p.id));
        let expanded = s.expanded_pages.contains(&p.id);
        out.push(sidebar_page_row(s, p, depth, has_kids, expanded, is_drawer, t));
        if has_kids && expanded {
            render_page_tree(s, Some(&p.id), depth + 1, is_drawer, t, out);
        }
    }
}

/// 「最近」/「收藏」快捷入口行（与私人空间行拥有同等权限：悬停显示 `+` 与 `•••` 完整页面操作菜单）
fn sidebar_quick_page_row(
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
                    .help("添加子页面")
                    .on_press(move |st: &mut AppState| st.create_new_page(Some(pid_child.clone())))
                    .child(ic(&icons::PLUS, sz::DESK_SM, t.ink_muted)),
            )
            .child(
                el().key(format!("{key_prefix}-more-{}", page.id))
                    .size(22.0, 22.0)
                    .radius(radius::XS)
                    .center()
                    .hover(t.active)
                    .help("页面操作菜单")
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
        el().w(14.0)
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
                    .help("添加子页面")
                    .on_press(move |st: &mut AppState| st.create_new_page(Some(pid_child.clone())))
                    .child(ic(&icons::PLUS, sz::DESK_SM, t.ink_muted)),
            )
            .child(
                el().key(format!("sb-more-{}", page.id))
                    .size(22.0, 22.0)
                    .radius(radius::XS)
                    .center()
                    .hover(t.active)
                    .help("页面操作菜单")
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
