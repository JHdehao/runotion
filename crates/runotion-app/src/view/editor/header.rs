use crate::state::{AiPanelMode, AppState, NavView};
use crate::theme::{NotionTheme, radius, ui_ty};
use crate::view::icons::{self, ic, sz};
use crate::viewport::LayoutMetrics;
use rune::{Cursor, El, Icon, col, el, row, text};
use runotion_core::{Page, PageKind};

pub(super) fn top_breadcrumb_bar(s: &AppState, page: &Page, t: &NotionTheme, m: &LayoutMetrics) -> El {
    let mut left = row().center_y().gap(6.0).grow(1.0).shrink().min_w(0.0);

    if m.is_mobile() {
        // Notion iOS 详情页顶栏：左上角标准 iOS 返回箭头返回工作区主页，不弹桌面窄抽屉
        left = left
            .child(
                el().key("top-open-sb")
                    .size(38.0, 38.0)
                    .radius(radius::SM)
                    .center()
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .help(s.locale.t("返回主页", "Back to Home"))
                    .on_press(|st: &mut AppState| {
                        st.style_popover_open = false;
                        st.navigate_to_view(NavView::Home);
                    })
                    .child(ic(&icons::CHEVRON_LEFT, 24.0, t.ink)),
            )
            .child(
                text(if page.title.is_empty() {
                    s.locale.t("无标题", "Untitled")
                } else {
                    page.title.as_str()
                })
                .font(ui_ty::SIDEBAR_ACTIVE)
                .color(t.ink)
                .truncate()
                .grow(1.0)
                .shrink(),
            );
    } else {
        if !s.sidebar_open {
            left = left.child(
                el().key("top-open-sb")
                    .size(28.0, 28.0)
                    .radius(radius::SM)
                    .center()
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .help("展开侧栏")
                    .on_press(|st: &mut AppState| {
                        st.sidebar_open = true;
                    })
                    .child(crate::view::sidebar_toggle_icon(t.ink_secondary)),
            );
        }

        // 渲染面包屑链（最多溯源 4 级防溢出）
        let mut chain: Vec<&Page> = vec![page];
        let mut cur_parent = page.parent_id.as_ref();
        let mut guard = 0;
        while let Some(pid) = cur_parent
            && guard < 4
        {
            if let Some(p) = s.pages.iter().find(|x| &x.id == pid) {
                chain.push(p);
                cur_parent = p.parent_id.as_ref();
            } else {
                break;
            }
            guard += 1;
        }
        chain.reverse();

        for (idx, p) in chain.iter().enumerate() {
            if idx > 0 {
                left = left.child(text("/").font(ui_ty::BREADCRUMB).color(t.ink_muted));
            }
            let pid = p.id.clone();
            let label = format!(
                "{}{}",
                p.icon
                    .as_deref()
                    .map(|i| format!("{i} "))
                    .unwrap_or_default(),
                if p.title.is_empty() {
                    s.locale.t("无标题", "Untitled")
                } else {
                    p.title.as_str()
                }
            );
            left = left.child(
                el().key(format!("bc-{}", p.id))
                    .px(6.0)
                    .py(3.0)
                    .radius(radius::SM)
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .on_press(move |st: &mut AppState| st.select_page(&pid))
                    .child(
                        text(label)
                            .font(ui_ty::BREADCRUMB)
                            .color(if idx + 1 == chain.len() {
                                t.ink
                            } else {
                                t.ink_secondary
                            })
                            .truncate(),
                    ),
            );
        }
    }

    let mut right = row().center_y().gap(4.0).shrink();
    if let Some(toast) = &s.status_toast
        && !m.is_mobile()
    {
        right = right.child(
            el().px(8.0)
                .py(3.0)
                .radius(radius::SM)
                .fill(t.surface_subtle)
                .child(
                    text(toast.as_str())
                        .font(ui_ty::MICRO)
                        .color(t.ink_secondary),
                ),
        );
    }

    let top_btn_sz = if m.is_mobile() { 38.0 } else { 30.0 };
    let top_ic_sz = if m.is_mobile() {
        sz::MOB_NAV
    } else {
        sz::DESK_ACTION
    };
    if !m.is_mobile() && page.kind == PageKind::Page {
        right = right.child(
            el().key("top-toc-btn")
                .size(top_btn_sz, top_btn_sz)
                .radius(radius::SM)
                .center()
                .fill(if s.toc_open {
                    t.active
                } else {
                    rune::Color::TRANSPARENT
                })
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .help(s.locale.t("页面目录大纲", "Page Outline (TOC)"))
                .on_press(|st: &mut AppState| {
                    st.toc_open = !st.toc_open;
                    if st.toc_open {
                        st.style_popover_open = false;
                    }
                })
                .child(text("☰").font(ui_ty::BTN).color(t.ink_secondary)),
        );
    }
    right = right.child(
        el().key("top-fav")
            .size(top_btn_sz, top_btn_sz)
            .radius(radius::SM)
            .center()
            .hover(t.hover)
            .cursor(Cursor::Pointer)
            .help("收藏此页")
            .on_press(|st: &mut AppState| st.toggle_favorite_active())
            .child(ic(
                if page.is_favorite {
                    &icons::STAR_FILLED
                } else {
                    &icons::STAR
                },
                top_ic_sz,
                if page.is_favorite {
                    t.star_gold
                } else {
                    t.ink_muted
                },
            )),
    );
    if !m.is_mobile() {
        right = right.child(
            row()
                .key("top-ai-toggle")
                .h(30.0)
                .px(10.0)
                .gap(5.0)
                .radius(radius::SM)
                .center_y()
                .fill(if s.ai_mode == AiPanelMode::SidePanel {
                    t.ai_soft
                } else {
                    rune::Color::TRANSPARENT
                })
                .hover(t.ai_soft)
                .cursor(Cursor::Pointer)
                .help("打开/关闭 Runotion AI 侧栏 (⌘J)")
                .on_press(|st: &mut AppState| {
                    st.ai_mode = if st.ai_mode == AiPanelMode::SidePanel {
                        AiPanelMode::Closed
                    } else {
                        AiPanelMode::SidePanel
                    };
                })
                .child(ic(&icons::SPARKLE, sz::DESK_SM, t.ai_accent))
                .child(text("AI").font(ui_ty::BTN).color(t.ai_accent)),
        );
    }
    right = right.child(
        el().key("top-more")
            .size(top_btn_sz, top_btn_sz)
            .radius(radius::SM)
            .center()
            .fill(if s.style_popover_open {
                t.active
            } else {
                rune::Color::TRANSPARENT
            })
            .hover(t.hover)
            .cursor(Cursor::Pointer)
            .help("页面样式与更多操作")
            .on_press(|st: &mut AppState| st.style_popover_open = !st.style_popover_open)
            .child(ic(&icons::MORE_HORIZONTAL, top_ic_sz, t.ink_secondary)),
    );

    row()
        .w_full()
        .h(if m.is_mobile() { 48.0 } else { 44.0 })
        .px(12.0)
        .center_y()
        .gap(8.0)
        .fill(t.canvas)
        .child(left)
        .child(right)
}

pub(super) fn small_ghost_action(
    key: &'static str,
    glyph: &'static Icon,
    label: &str,
    t: &NotionTheme,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    row()
        .key(key)
        .h(26.0)
        .px(8.0)
        .gap(5.0)
        .radius(radius::SM)
        .center_y()
        .hover(t.hover)
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .child(ic(glyph, sz::DESK_SM, t.ink_muted))
        .child(text(label).font(ui_ty::CAPTION).color(t.ink_muted))
}


pub(super) fn empty_workspace_view(s: &AppState, t: &NotionTheme, m: &LayoutMetrics) -> El {
    let mut root = col().w_full().h_full().fill(t.canvas);
    if m.is_mobile() || !s.sidebar_open {
        let is_mob = m.is_mobile();
        root = root.child(
            row()
                .w_full()
                .h(44.0)
                .px(12.0)
                .center_y()
                .child(
                    el().key("empty-open-sb")
                        .size(28.0, 28.0)
                        .radius(radius::SM)
                        .center()
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .help("展开侧栏 (⌘\\)")
                        .on_press(move |st: &mut AppState| {
                            if is_mob {
                                st.mobile_drawer_open = !st.mobile_drawer_open;
                            } else {
                                st.sidebar_open = true;
                            }
                        })
                        .child(crate::view::sidebar_toggle_icon(t.ink_secondary)),
                ),
        );
    }
    root.child(
        col()
            .w_full()
            .grow(1.0)
            .center()
            .gap(12.0)
            .child(
                text(s.locale.t("暂无打开的页面", "No page open"))
                    .font(ui_ty::WORKSPACE)
                    .color(t.ink_muted),
            )
            .child(
                el().key("empty-new-page")
                    .h(34.0)
                    .px(14.0)
                    .radius(radius::MD)
                    .center()
                    .fill(t.blue)
                    .hover(t.blue_hover)
                    .cursor(Cursor::Pointer)
                    .on_press(|st: &mut AppState| st.create_new_page(None))
                    .child(
                        text(s.locale.t("+ 新建第一篇页面", "+ New Page"))
                            .font(ui_ty::BTN)
                            .color(t.ink_inverse),
                    ),
            ),
    )
}
