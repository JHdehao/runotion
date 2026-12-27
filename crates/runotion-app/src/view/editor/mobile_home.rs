//! 桌面「主页」仪表盘与移动端（iOS / Android）原生工作区目录首页

use crate::state::{AppState, NavView};
use crate::theme::{NotionTheme, radius, ui_ty};
use crate::view::icons::{self, ic, sz};
use crate::viewport::LayoutMetrics;
use rune::{Cursor, El, ScrollSpec, col, el, row, text};
use runotion_core::{Id, Page};
use std::collections::{HashMap, HashSet};

/// Notion 个人主页（桌面：简洁欢迎总览；移动端：Notion iOS 1:1 全屏工作区主屏，含最近卡片、收藏与完整页面树）
pub fn home_view(s: &AppState, t: &NotionTheme, m: &LayoutMetrics, system_dark: bool) -> El {
    if m.is_mobile() {
        return mobile_workspace_home_view(s, t, system_dark);
    }

    let mut recent = row().w_full().gap(12.0);
    for p in s.recent_pages().into_iter().take(4) {
        let pid = p.id.clone();
        recent = recent.child(
            col()
                .key(format!("home-card-{}", p.id))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .h(108.0)
                .px(14.0)
                .py(14.0)
                .gap(8.0)
                .radius(radius::LG)
                .fill(t.surface)
                .border(1.0, t.border)
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut AppState| st.select_page(&pid))
                .child(ic(icons::page_kind(p.kind), 24.0, t.ink_muted))
                .child(
                    text(if p.title.is_empty() {
                        s.locale.t("无标题", "Untitled")
                    } else {
                        p.title.as_str()
                    })
                    .font(ui_ty::SIDEBAR_ACTIVE)
                    .color(t.ink)
                    .truncate(),
                ),
        );
    }

    let mut page_root = col().w_full().h_full().fill(t.canvas);
    if !s.sidebar_open {
        let mut bar = row()
            .w_full()
            .h(44.0)
            .px(12.0)
            .gap(8.0)
            .center_y()
            .child(
                el().key("home-open-sb")
                    .size(28.0, 28.0)
                    .radius(radius::SM)
                    .center()
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .help("展开侧栏 (⌘\\)")
                    .on_press(|st: &mut AppState| {
                        st.sidebar_open = true;
                    })
                    .child(crate::view::sidebar_toggle_icon(t.ink_secondary)),
            )
            .child(
                text(s.locale.t("个人主页", "Home"))
                    .font(ui_ty::BREADCRUMB)
                    .color(t.ink_secondary)
                    .grow(1.0),
            );
        if s.active_page_id.is_some() {
            bar = bar.child(
                el().key("home-back-page")
                    .h(26.0)
                    .px(9.0)
                    .radius(radius::SM)
                    .center()
                    .fill(t.surface_subtle)
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .on_press(|st: &mut AppState| st.navigate_to_view(NavView::Page))
                    .child(
                        text(s.locale.t("← 返回页面", "← Back to Page"))
                            .font(ui_ty::MICRO)
                            .color(t.ink_secondary),
                    ),
            );
        }
        page_root = page_root.child(bar);
    }

    page_root.child(
        col()
            .w_full()
            .grow(1.0)
            .shrink()
            .min_h(0.0)
            .center_y()
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(
                col()
                    .w_full()
                    .max_w(780.0)
                    .px(48.0)
                    .py(52.0)
                    .gap(24.0)
                    .child(
                        col()
                            .gap(6.0)
                            .child(
                                text(s.locale.t("个人主页", "Home"))
                                    .font(ui_ty::AI_HERO)
                                    .color(t.ink),
                            )
                            .child(
                                text(s.locale.t(
                                    "你的离线优先 AI 个人知识工作台",
                                    "Your offline-first AI knowledge workspace",
                                ))
                                .font(ui_ty::SIDEBAR_ITEM)
                                .color(t.ink_muted),
                            ),
                    )
                    // AI 主角快速入口卡片
                    .child(
                        row()
                            .key("home-ai-banner")
                            .w_full()
                            .px(16.0)
                            .py(16.0)
                            .gap(12.0)
                            .center_y()
                            .radius(radius::LG)
                            .fill(t.ai_soft)
                            .border(1.0, t.ai_border)
                            .cursor(Cursor::Pointer)
                            .on_press(|st: &mut AppState| st.navigate_to_view(NavView::AiHome))
                            .child(ic(&icons::SPARKLE, 26.0, t.ai_accent))
                            .child(
                                col()
                                    .grow(1.0)
                                    .gap(2.0)
                                    .child(
                                        text(s.locale.t("问问 Runotion AI", "Ask Runotion AI"))
                                            .font(ui_ty::WORKSPACE)
                                            .color(t.ai_accent),
                                    )
                                    .child(
                                        text(s.locale.t(
                                            "检索全库、整理今日待办、或一句话帮你搭建页面结构",
                                            "Search your workspace, organize today's todos, or build pages with one sentence",
                                        ))
                                            .font(ui_ty::CAPTION)
                                            .color(t.ink_secondary)
                                            .wrap(),
                                    ),
                            ),
                    )
                    .child(
                        col()
                            .w_full()
                            .gap(10.0)
                            .child(
                                text(s.locale.t("最近访问", "Recently Visited"))
                                    .font(ui_ty::SIDEBAR_SECTION)
                                    .color(t.ink_muted),
                            )
                            .child(recent),
                    ),
            ),
    )
}


/// Notion iOS 原生一级工作区首页（全屏目录流：顶栏工作区 + 最近双列卡片 + 收藏 + 可展开私人空间树 + 自定义板块）
fn mobile_workspace_home_view(s: &AppState, t: &NotionTheme, system_dark: bool) -> El {
    let header = row()
        .key("mob-home-header")
        .w_full()
        .h(52.0)
        .px(16.0)
        .gap(10.0)
        .center_y()
        .child(
            el().size(28.0, 28.0)
                .radius(radius::SM)
                .fill(t.ink)
                .center()
                .child(text("R").font(ui_ty::WORKSPACE).color(t.ai_on_accent)),
        )
        .child(
            text("Runotion")
                .font(ui_ty::WORKSPACE)
                .color(t.ink)
                .truncate()
                .grow(1.0),
        )
        .child(
            el().key("mob-home-theme")
                .size(38.0, 38.0)
                .radius(radius::SM)
                .center()
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut AppState| st.theme_mode = st.theme_mode.toggle(system_dark))
                .child(ic(
                    icons::theme_icon(s.theme_mode.resolve_dark(system_dark)),
                    sz::MOB_NAV,
                    t.ink_muted,
                )),
        )
        .child(
            el().key("mob-home-trash")
                .size(38.0, 38.0)
                .radius(radius::SM)
                .center()
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| {
                    st.trash_open = !st.trash_open;
                    st.trash_confirm_id = None;
                })
                .child(ic(&icons::TRASH, sz::MOB_NAV, t.ink_muted)),
        )
        .child(
            el().key("mob-home-settings")
                .size(38.0, 38.0)
                .radius(radius::SM)
                .center()
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| st.open_settings(crate::state::SettingsTab::General))
                .child(ic(&icons::SETTINGS, sz::MOB_NAV, t.ink_muted)),
        );

    let mut body = col()
        .key("mob-home-body")
        .w_full()
        .px(16.0)
        .pt(6.0)
        .pb(96.0)
        .gap(18.0);

    // 顶部轻搜索入口（点按直入全屏搜索）
    body = body.child(
        row()
            .key("mob-home-search")
            .w_full()
            .h(42.0)
            .px(14.0)
            .gap(10.0)
            .center_y()
            .radius(radius::LG)
            .fill(t.surface_subtle)
            .hover(t.hover)
            .cursor(Cursor::Pointer)
            .on_press(|st: &mut AppState| st.open_palette())
            .child(ic(&icons::SEARCH, sz::MOB_ITEM, t.ink_muted))
            .child(
                text(s.locale.t("搜索页面或内容...", "Search pages or content..."))
                    .font(ui_ty::SIDEBAR_ITEM)
                    .color(t.ink_muted),
            ),
    );

    // 1. 「最近」双列卡片（Notion iOS Jump back in）
    let recent_pages = s.recent_pages();
    if s.sidebar_prefs.show_recent && !recent_pages.is_empty() {
        let collapsed = s.sidebar_prefs.recent_collapsed;
        let mut sec = col().w_full().gap(10.0).child(
            row()
                .key("mob-sec-recent")
                .w_full()
                .h(30.0)
                .center_y()
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| {
                    st.update_sidebar_prefs(|p| p.recent_collapsed = !p.recent_collapsed);
                })
                .child(
                    text(s.locale.t("最近", "Jump back in"))
                        .font(ui_ty::SIDEBAR_SECTION)
                        .color(t.ink_muted)
                        .grow(1.0),
                )
                .child(ic(
                    icons::chevron_toggle(collapsed),
                    sz::MOB_CHEVRON,
                    t.ink_muted,
                )),
        );
        if !collapsed {
            let cards_pages: Vec<&Page> = recent_pages.into_iter().take(4).collect();
            let mut grid = col().w_full().gap(10.0);
            for chunk in cards_pages.chunks(2) {
                let mut pair = row().w_full().gap(10.0);
                for p in chunk {
                    let pid = p.id.clone();
                    let title = if p.title.is_empty() {
                        s.locale.t("无标题", "Untitled")
                    } else {
                        p.title.as_str()
                    };
                    pair = pair.child(
                        col()
                            .key(format!("mob-rec-card-{}", p.id))
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .h(90.0)
                            .px(14.0)
                            .py(14.0)
                            .gap(10.0)
                            .radius(radius::LG)
                            .fill(t.surface)
                            .border(1.0, t.border)
                            .hover(t.hover)
                            .cursor(Cursor::Pointer)
                            .on_press(move |st: &mut AppState| st.select_page(&pid))
                            .child(ic(icons::page_kind(p.kind), sz::MOB_CARD, t.ink_muted))
                            .child(
                                text(title)
                                    .font(ui_ty::SIDEBAR_ACTIVE)
                                    .color(t.ink)
                                    .truncate(),
                            ),
                    );
                }
                if chunk.len() == 1 {
                    pair = pair.child(el().grow(1.0).shrink().min_w(0.0));
                }
                grid = grid.child(pair);
            }
            sec = sec.child(grid);
        }
        body = body.child(sec);
    }

    // 2. 「收藏」大触控列表（Apple HIG 48pt 行高）
    if s.sidebar_prefs.show_favorites && !s.favorites.is_empty() {
        let collapsed = s.sidebar_prefs.favorites_collapsed;
        let mut sec = col().w_full().gap(6.0).child(
            row()
                .key("mob-sec-fav")
                .w_full()
                .h(30.0)
                .center_y()
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| {
                    st.update_sidebar_prefs(|p| p.favorites_collapsed = !p.favorites_collapsed);
                })
                .child(
                    text(s.locale.t("收藏", "Favorites"))
                        .font(ui_ty::SIDEBAR_SECTION)
                        .color(t.ink_muted)
                        .grow(1.0),
                )
                .child(ic(
                    icons::chevron_toggle(collapsed),
                    sz::MOB_CHEVRON,
                    t.ink_muted,
                )),
        );
        if !collapsed {
            let mut card = col()
                .w_full()
                .radius(radius::LG)
                .fill(t.surface)
                .border(1.0, t.border);
            for (idx, p) in s.favorites.iter().enumerate() {
                card = card.child(mobile_page_list_row(
                    s,
                    p,
                    0,
                    false,
                    false,
                    idx > 0,
                    "mob-fav",
                    t,
                ));
            }
            sec = sec.child(card);
        }
        body = body.child(sec);
    }

    // 3. 「私人空间」完整可展开页面树（Notion iOS 核心目录）
    if s.sidebar_prefs.show_private {
        let collapsed = s.sidebar_prefs.private_collapsed;
        let mut sec = col().w_full().gap(6.0).child(
            row()
                .key("mob-sec-private")
                .w_full()
                .h(34.0)
                .gap(6.0)
                .center_y()
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| {
                    st.update_sidebar_prefs(|p| p.private_collapsed = !p.private_collapsed);
                })
                .child(
                    text(s.locale.t("私人空间", "Private"))
                        .font(ui_ty::SIDEBAR_SECTION)
                        .color(t.ink_muted),
                )
                .child(ic(
                    icons::chevron_toggle(collapsed),
                    sz::MOB_CHEVRON,
                    t.ink_muted,
                ))
                .child(el().grow(1.0))
                .child(
                    el().key("mob-add-db")
                        .size(34.0, 34.0)
                        .radius(radius::SM)
                        .center()
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.create_new_database(None))
                        .child(ic(&icons::TABLE, sz::MOB_ACTION, t.ink_muted)),
                )
                .child(
                    el().key("mob-add-root")
                        .size(34.0, 34.0)
                        .radius(radius::SM)
                        .center()
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.create_new_page(None))
                        .child(ic(&icons::PLUS, sz::MOB_ITEM, t.ink_muted)),
                ),
        );
        if !collapsed {
            let page_ids: HashSet<&str> = s.pages.iter().map(|p| p.id.as_str()).collect();
            let mut children_by_parent: HashMap<Option<Id>, Vec<&Page>> = HashMap::new();
            for p in &s.pages {
                // 父页面不存在（悬空引用）的页面提升为根节点，避免从移动端目录消失
                let key = p
                    .parent_id
                    .as_ref()
                    .filter(|pid| page_ids.contains(pid.as_str()))
                    .cloned();
                children_by_parent.entry(key).or_default().push(p);
            }
            let mut tree_rows: Vec<El> = Vec::new();
            let mut visited: HashSet<Id> = HashSet::new();
            let roots = children_by_parent.get(&None).cloned().unwrap_or_default();
            collect_mobile_page_tree(
                s,
                &children_by_parent,
                &roots,
                t,
                &mut tree_rows,
                &mut visited,
            );
            // 父链成环的页面从根不可达，按现有顺序补作根节点兜底渲染，避免静默消失
            for p in &s.pages {
                if visited.contains(&p.id) {
                    continue;
                }
                collect_mobile_page_tree(
                    s,
                    &children_by_parent,
                    &[p],
                    t,
                    &mut tree_rows,
                    &mut visited,
                );
            }
            let mut card = col()
                .w_full()
                .radius(radius::LG)
                .fill(t.surface)
                .border(1.0, t.border);
            for row_el in tree_rows {
                card = card.child(row_el);
            }
            sec = sec.child(card);
        }
        body = body.child(sec);
    }

    // 4. 用户自定义板块
    let page_by_id: HashMap<&str, &Page> =
        s.pages.iter().map(|p| (p.id.as_str(), p)).collect();
    for custom in &s.sidebar_prefs.custom_sections {
        let sid_toggle = custom.id.clone();
        let mut sec = col().w_full().gap(6.0).child(
            row()
                .key(format!("mob-csec-{}", custom.id))
                .w_full()
                .h(30.0)
                .center_y()
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut AppState| st.toggle_sidebar_section_collapse(&sid_toggle))
                .child(
                    text(custom.title.as_str())
                        .font(ui_ty::SIDEBAR_SECTION)
                        .color(t.ink_muted)
                        .grow(1.0),
                )
                .child(ic(
                    icons::chevron_toggle(custom.collapsed),
                    sz::MOB_CHEVRON,
                    t.ink_muted,
                )),
        );
        if !custom.collapsed {
            let mut card = col()
                .w_full()
                .radius(radius::LG)
                .fill(t.surface)
                .border(1.0, t.border);
            let mut idx = 0usize;
            for raw_pid in &custom.page_ids {
                if let Some(p) = page_by_id.get(raw_pid.as_str()).copied() {
                    card = card.child(mobile_page_list_row(
                        s,
                        p,
                        0,
                        false,
                        false,
                        idx > 0,
                        &format!("mob-c-{}", custom.id),
                        t,
                    ));
                    idx += 1;
                }
            }
            if idx > 0 {
                sec = sec.child(card);
            }
        }
        body = body.child(sec);
    }

    col()
        .w_full()
        .h_full()
        .fill(t.canvas)
        .child(header)
        .child(
            col()
                .w_full()
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(body),
        )
}


/// 迭代式展开移动端页面树：显式栈避免深链递归爆栈，visited 拦截环形父子引用防无限展开
fn collect_mobile_page_tree<'a>(
    s: &AppState,
    children_by_parent: &HashMap<Option<Id>, Vec<&'a Page>>,
    roots: &[&'a Page],
    t: &NotionTheme,
    out: &mut Vec<El>,
    visited: &mut HashSet<Id>,
) {
    let mut stack: Vec<(&'a Page, usize)> = roots.iter().rev().map(|p| (*p, 0)).collect();
    while let Some((p, depth)) = stack.pop() {
        if !visited.insert(p.id.clone()) {
            continue;
        }
        let has_kids = children_by_parent
            .get(&Some(p.id.clone()))
            .is_some_and(|v| v.iter().any(|c| !visited.contains(&c.id)));
        let expanded = s.expanded_pages.contains(&p.id);
        let top_div = !out.is_empty();
        out.push(mobile_page_list_row(
            s, p, depth, has_kids, expanded, top_div, "mob-tree", t,
        ));
        if has_kids
            && expanded
            && let Some(kids) = children_by_parent.get(&Some(p.id.clone()))
        {
            for kid in kids.iter().rev() {
                if !visited.contains(&kid.id) {
                    stack.push((*kid, depth + 1));
                }
            }
        }
    }
}


#[allow(clippy::too_many_arguments)]
fn mobile_page_list_row(
    s: &AppState,
    page: &Page,
    depth: usize,
    has_kids: bool,
    expanded: bool,
    top_divider: bool,
    key_prefix: &str,
    t: &NotionTheme,
) -> El {
    let pid_open = page.id.clone();
    let pid_exp = page.id.clone();
    let pid_add = page.id.clone();
    let pid_menu = page.id.clone();
    let title = if page.title.is_empty() {
        s.locale.t("无标题", "Untitled")
    } else {
        page.title.as_str()
    };
    // 深层树缩进上限，避免行内容被推出卡片宽度
    const MAX_INDENT_DEPTH: usize = 6;
    let indent = 14.0 + (depth.min(MAX_INDENT_DEPTH) as f32) * 18.0;

    let mut r = row()
        .key(format!("{key_prefix}-{}", page.id))
        .w_full()
        .h(48.0)
        .pl(indent)
        .pr(8.0)
        .gap(10.0)
        .center_y()
        .hover(t.hover)
        .cursor(Cursor::Pointer)
        .on_press(move |st: &mut AppState| st.select_page(&pid_open));

    if top_divider {
        r = r.border_sides([1.0, 0.0, 0.0, 0.0], t.divider);
    }

    if has_kids {
        r = r.child(
            el().key(format!("{key_prefix}-exp-{}", page.id))
                .size(28.0, 28.0)
                .radius(radius::XS)
                .center()
                .on_press(move |st: &mut AppState| {
                    if st.expanded_pages.contains(&pid_exp) {
                        st.expanded_pages.remove(&pid_exp);
                    } else {
                        st.expanded_pages.insert(pid_exp.clone());
                    }
                })
                .child(ic(
                    icons::chevron_toggle(!expanded),
                    sz::MOB_CHEVRON,
                    t.ink_muted,
                )),
        );
    }

    r.child(ic(icons::page_kind(page.kind), sz::MOB_ITEM, t.ink_muted))
        .child(
            text(title)
                .font(ui_ty::SIDEBAR_ITEM)
                .color(t.ink)
                .truncate()
                .grow(1.0)
                .shrink(),
        )
        .child(
            el().key(format!("{key_prefix}-add-{}", page.id))
                .size(34.0, 34.0)
                .radius(radius::SM)
                .center()
                .hover(t.active)
                .on_press(move |st: &mut AppState| st.create_new_page(Some(pid_add.clone())))
                .child(ic(&icons::PLUS, sz::MOB_ACTION, t.ink_muted)),
        )
        .child(
            el().key(format!("{key_prefix}-more-{}", page.id))
                .size(34.0, 34.0)
                .radius(radius::SM)
                .center()
                .hover(t.active)
                .on_press(move |st: &mut AppState| st.open_page_menu(&pid_menu, false))
                .child(ic(&icons::MORE_HORIZONTAL, sz::MOB_ACTION, t.ink_muted)),
        )
}
