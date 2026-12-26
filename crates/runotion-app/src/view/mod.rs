//! Runotion 顶层响应式视图壳：统一驱动桌面宽屏三栏与移动端（iOS/Android）原生底栏抽屉

pub mod ai_panel;
pub mod database;
pub mod editor;
pub mod editor_image;
pub mod icons;
pub mod markdown;
pub mod overlays;
pub mod sidebar;

use crate::state::{AiPanelMode, AppState, NavView, TabTarget, WorkspaceTab};
use crate::theme::{NotionTheme, radius, ui_ty};
use icons::{ic, sz};
use crate::viewport::LayoutMetrics;
use rune::tok::motion;
use rune::{Color, Cursor, Cx, Drag, El, Icon, Key, KeyEvent, Phase, Tx, col, el, row, text};

/// 通用极简「侧栏方框」收起/展开图标（矢量 17px，复刻 Notion / macOS `[|  ]`）
pub fn sidebar_toggle_icon(color: Color) -> El {
    ic(&icons::SIDEBAR_LEFT, sz::DESK_ACTION, color)
}

/// 右侧嵌入式面板「方框」收起图标（矢量 17px，`[  |]` 与左侧栏对称）
pub fn right_sidebar_toggle_icon(color: Color) -> El {
    ic(&icons::SIDEBAR_RIGHT, sz::DESK_ACTION, color)
}

/// 极细克制的板块拖拽分隔线（5px 隐形抓取热区，悬停仅微幅点亮居中 1.5px 细线）
pub fn resize_divider(
    key: &'static str,
    t: &NotionTheme,
    on_drag: impl Fn(&mut AppState, &mut Drag, &mut Tx) + 'static,
) -> El {
    el().key(key)
        .w(5.0)
        .h_full()
        .center()
        .hover_group()
        .cursor(Cursor::ResizeColumn)
        .on_drag(on_drag)
        .child(
            el().w(1.5)
                .h_full()
                .fill(Color::TRANSPARENT)
                .group_fill(t.border_strong),
        )
}

pub fn root_view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let system_dark = cx.system_dark();
    let dark = s.theme_mode.resolve_dark(system_dark);
    let t = NotionTheme::resolve(dark);
    let m = LayoutMetrics::from_cx(cx);

    // 主工作区内容（页面 / 主页 / 全屏 AI Home）
    let main_content = match s.nav_view {
        NavView::Page => editor::page_workspace_view(s, &t, &m, system_dark),
        NavView::Home => editor::home_view(s, &t, &m, system_dark),
        NavView::AiHome => ai_panel::ai_panel_body(s, &t, &m, true),
    };

    let mut base = if m.is_mobile() {
        mobile_shell(s, main_content, &t, &m, system_dark)
    } else {
        desktop_shell(s, main_content, &t, &m, system_dark)
    };

    // 桌面端：右下角悬浮 `✦` AI 气泡 + 浮窗 AI 面板
    if !m.is_mobile() && s.nav_view != NavView::AiHome {
        if s.ai_mode == AiPanelMode::Floating {
            base = base.child(
                el().key("ai-floating-win")
                    .w(388.0)
                    .h(520.0)
                    .radius(radius::XL)
                    .border(1.0, t.ai_border)
                    .box_shadow(t.popover_shadow())
                    .clip_soft(0.0)
                    .absolute((m.width - 408.0).max(16.0), (m.height - 592.0).max(52.0))
                    .child(ai_panel::ai_panel_body(s, &t, &m, false)),
            );
        }
        if s.ai_mode != AiPanelMode::SidePanel {
            base = base.child(
                el().absolute((m.width - 64.0).max(16.0), (m.height - 64.0).max(52.0))
                    .child(ai_panel::floating_ai_fab(s, &t)),
            );
        }
    }

    // 右上角 `•••` 页面样式浮层（桌面：右上悬浮卡；手机：iOS 底部滑出 Bottom Sheet，含换图标/换封面/Ask AI）
    if s.style_popover_open && s.nav_view == NavView::Page {
        if m.is_mobile() {
            base = base.child(
                el().w_full()
                    .h_full()
                    .absolute(0.0, 0.0)
                    .child(overlays::page_style_mobile_sheet(s, &t, &m)),
            );
        } else {
            base = base.child(
                el().absolute((m.width - 258.0).max(12.0), m.safe_top + 46.0)
                    .child(overlays::page_style_popover(s, &t)),
            );
        }
    }

    // `⌘K` 全局搜索浮层（桌面：居中指令面板；手机：原生全屏搜索页）
    if s.palette_open {
        base = base.child(
            el().w_full()
                .h_full()
                .absolute(0.0, 0.0)
                .child(overlays::search_palette_overlay(s, &t, &m)),
        );
    }

    // 回收站浮层
    if s.trash_open {
        base = base.child(
            el().w_full()
                .h_full()
                .absolute(0.0, 0.0)
                .child(overlays::trash_overlay(s, &t)),
        );
    }

    // AI 模型与代理设置浮层
    if s.ai_settings_open {
        base = base.child(
            el().w_full()
                .h_full()
                .absolute(0.0, 0.0)
                .child(overlays::ai_settings_overlay(s, &t)),
        );
    }

    // 模板中心浮层
    if s.templates_open {
        base = base.child(
            el().w_full()
                .h_full()
                .absolute(0.0, 0.0)
                .child(overlays::templates_overlay(s, &t)),
        );
    }

    // 多端同步与数据导入浮层
    if s.import_sync_open {
        base = base.child(
            el().w_full()
                .h_full()
                .absolute(0.0, 0.0)
                .child(overlays::import_sync_overlay(s, &t)),
        );
    }

    // 侧边栏页面 `•••` 操作菜单浮层
    if let Some(menu) = &s.page_menu {
        base = base.child(
            el().w_full()
                .h_full()
                .absolute(0.0, 0.0)
                .child(overlays::page_context_menu_overlay(s, menu, &t, &m)),
        );
    }

    // 统一收敛「设置」弹窗（常规 / 侧边栏 / AI 引擎 / 同步与备份）
    if s.settings_open {
        base = base.child(
            el().w_full()
                .h_full()
                .absolute(0.0, 0.0)
                .child(overlays::settings_hub_overlay(s, &t, &m, system_dark)),
        );
    }

    // 自定义侧边栏弹窗
    if s.sidebar_custom_open {
        base = base.child(
            el().w_full()
                .h_full()
                .absolute(0.0, 0.0)
                .child(overlays::sidebar_customize_overlay(s, &t)),
        );
    }

    // AI 模型与思考强度选择器弹窗（与顶栏齿轮 API 设置解耦）
    if s.ai_model_picker_open {
        base = base.child(
            el().w_full()
                .h_full()
                .absolute(0.0, 0.0)
                .child(overlays::ai_model_picker_overlay(s, &t)),
        );
    }

    // 任意页面侧边预览抽屉（对应菜单「在侧边预览中打开」）
    if let Some(peek) = &s.page_peek {
        base = base.child(
            el().w_full()
                .h_full()
                .absolute(0.0, 0.0)
                .child(overlays::page_peek_overlay(s, peek, &t)),
        );
    }

    // 数据库行 Peek 预览抽屉（Side Peek / Center Peek / Mobile Bottom Sheet）
    if let Some(peek) = &s.row_peek {
        base = base.child(
            el().w_full()
                .h_full()
                .absolute(0.0, 0.0)
                .child(database::row_peek_overlay(s, peek, &t, &m)),
        );
    }

    base.on_key_preview(handle_global_key)
}

fn desktop_shell(
    s: &AppState,
    main_content: El,
    t: &NotionTheme,
    m: &LayoutMetrics,
    system_dark: bool,
) -> El {
    let sb_w = if s.sidebar_open { s.sidebar_width } else { 0.0 };
    let mut sidebar_shell = el()
        .key("sidebar-shell")
        .w(sb_w)
        .h_full()
        .clip_soft(0.0);
    if !s.resizing_panel {
        sidebar_shell = sidebar_shell.motion(motion::SNAPPY);
    }
    sidebar_shell = sidebar_shell.child(
        el().w(s.sidebar_width)
            .h_full()
            .child(sidebar::sidebar_view(s, t, system_dark, false)),
    );

    let ai_w = if s.ai_mode == AiPanelMode::SidePanel && s.nav_view != NavView::AiHome {
        s.ai_panel_width
    } else {
        0.0
    };
    let mut ai_drawer = el()
        .key("ai-side-drawer")
        .w(ai_w)
        .h_full()
        .clip_soft(0.0)
        .border_sides(
            [0.0, 0.0, 0.0, if ai_w > 0.0 { 1.0 } else { 0.0 }],
            t.border,
        );
    if !s.resizing_panel {
        ai_drawer = ai_drawer.motion(motion::SNAPPY);
    }
    if ai_w > 0.0 {
        ai_drawer = ai_drawer.child(
            el().w(s.ai_panel_width)
                .h_full()
                .child(ai_panel::ai_panel_body(s, t, m, false)),
        );
    }

    let mut shell = row()
        .w_full()
        .h_full()
        .fill(t.canvas)
        .child(sidebar_shell);

    if s.sidebar_open {
        shell = shell.child(resize_divider(
            "resize-sidebar",
            t,
            |st: &mut AppState, d: &mut Drag, _tx| match d.phase {
                Phase::Down => {
                    d.data = st.sidebar_width;
                    st.resizing_panel = true;
                }
                Phase::Move => {
                    st.sidebar_width = (d.data + d.dx).clamp(180.0, 380.0);
                }
                Phase::Up => {
                    st.resizing_panel = false;
                    let w = (d.data + d.dx).clamp(180.0, 380.0);
                    st.update_sidebar_prefs(|p| p.width = w);
                }
            },
        ));
    }

    // 嵌入式工作区：顶部多标签栏横向贯通主画布与右侧 AI 侧栏，下方左右平齐分栏无缝衔接
    let mut workspace_body = row()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .min_h(0.0)
        .w_full()
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .min_h(0.0)
                .h_full()
                .child(main_content),
        );

    if ai_w > 0.0 {
        workspace_body = workspace_body.child(resize_divider(
            "resize-ai-drawer",
            t,
            |st: &mut AppState, d: &mut Drag, _tx| match d.phase {
                Phase::Down => {
                    d.data = st.ai_panel_width;
                    st.resizing_panel = true;
                }
                Phase::Move => {
                    st.ai_panel_width = (d.data - d.dx).clamp(300.0, 560.0);
                }
                Phase::Up => {
                    st.resizing_panel = false;
                    st.ai_panel_width = (d.data - d.dx).clamp(300.0, 560.0);
                    st.persist_panel_widths();
                }
            },
        ));
    }

    workspace_body = workspace_body.child(ai_drawer);

    shell.child(
        col()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .h_full()
            .child(workspace_tab_bar(s, t))
            .child(workspace_body),
    )
}

/// Notion 1:1 顶部多标签页栏（直角平贴 + 1px 细竖线隔开，无圆角卡片，风格极度统一克制）
fn workspace_tab_bar(s: &AppState, t: &NotionTheme) -> El {
    let can_back = s.can_go_back();
    let can_fwd = s.can_go_forward();

    let mut nav_group = row()
        .h_full()
        .px(6.0)
        .gap(2.0)
        .center_y()
        .border_sides([0.0, 1.0, 0.0, 0.0], t.border);

    if !s.sidebar_open {
        nav_group = nav_group.child(
            el().key("tabbar-open-sb")
                .size(26.0, 26.0)
                .radius(radius::SM)
                .center()
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .help(s.locale.t("展开侧栏 (⌘\\)", "Open Sidebar (⌘\\)"))
                .on_press(|st: &mut AppState| st.sidebar_open = true)
                .child(sidebar_toggle_icon(t.ink_secondary)),
        );
    }

    // 历史后退 / 前进
    nav_group = nav_group
        .child(
            el().key("tab-nav-back")
                .size(26.0, 26.0)
                .radius(radius::SM)
                .center()
                .hover(if can_back {
                    t.hover
                } else {
                    rune::Color::TRANSPARENT
                })
                .cursor(if can_back {
                    Cursor::Pointer
                } else {
                    Cursor::Default
                })
                .help(s.locale.t("后退", "Back"))
                .on_press(|st: &mut AppState| st.nav_back())
                .child(ic(
                    &icons::CHEVRON_LEFT,
                    sz::DESK_ITEM,
                    if can_back {
                        t.ink_secondary
                    } else {
                        t.ink_placeholder
                    },
                )),
        )
        .child(
            el().key("tab-nav-fwd")
                .size(26.0, 26.0)
                .radius(radius::SM)
                .center()
                .hover(if can_fwd {
                    t.hover
                } else {
                    rune::Color::TRANSPARENT
                })
                .cursor(if can_fwd {
                    Cursor::Pointer
                } else {
                    Cursor::Default
                })
                .help(s.locale.t("前进", "Forward"))
                .on_press(|st: &mut AppState| st.nav_forward())
                .child(ic(
                    &icons::CHEVRON_RIGHT,
                    sz::DESK_ITEM,
                    if can_fwd {
                        t.ink_secondary
                    } else {
                        t.ink_placeholder
                    },
                )),
        );

    let mut tabs_row = row()
        .key("workspace-tabs-strip")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .gap(0.0)
        .center_y();

    for tab in &s.tabs {
        tabs_row = tabs_row.child(render_workspace_tab(s, tab, t));
    }

    // 右侧 `+` 新建标签页
    tabs_row = tabs_row.child(
        el().key("tab-new-btn")
            .w(36.0)
            .h_full()
            .center()
            .hover(t.hover)
            .cursor(Cursor::Pointer)
            .help(s.locale.t("新建标签页 (⌘T)", "New Tab (⌘T)"))
            .on_press(|st: &mut AppState| st.open_blank_new_tab())
            .child(ic(&icons::PLUS, sz::DESK_ITEM, t.ink_muted)),
    );

    row()
        .key("workspace-tab-bar")
        .w_full()
        .h(36.0)
        .gap(0.0)
        .center_y()
        .fill(t.sidebar)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
        .child(nav_group)
        .child(tabs_row)
}

fn render_workspace_tab(s: &AppState, tab: &WorkspaceTab, t: &NotionTheme) -> El {
    let active = s.active_tab_id.as_ref() == Some(&tab.id);
    let hovered = s.hovered_tab_id.as_ref() == Some(&tab.id);
    let show_close = (active || hovered) && s.tabs.len() > 1;
    let tid_act = tab.id.clone();
    let tid_close = tab.id.clone();
    let tid_hover = tab.id.clone();

    let (glyph, title): (&'static Icon, String) = match &tab.target {
        TabTarget::Page(pid) => {
            if let Some(p) = s.pages.iter().find(|p| &p.id == pid) {
                let g = icons::page_kind(p.kind);
                let name = if p.title.is_empty() {
                    s.locale.t("无标题", "Untitled")
                } else {
                    p.title.as_str()
                };
                (g, name.to_string())
            } else {
                (&icons::FILE_TEXT, s.locale.t("页面", "Page").to_string())
            }
        }
        TabTarget::Home => (&icons::HOME, s.locale.t("个人主页", "Home").to_string()),
        TabTarget::AiHome => (&icons::SPARKLE, "Runotion AI".to_string()),
    };

    let mut tab_el = row()
        .key(format!("tab-item-{}", tab.id))
        .h_full()
        .min_w(96.0)
        .max_w(216.0)
        .shrink()
        .px(12.0)
        .gap(7.0)
        .center_y()
        .fill(if active {
            t.canvas
        } else {
            rune::Color::TRANSPARENT
        })
        .border_sides([0.0, 1.0, 0.0, 0.0], t.border)
        .hover(if active { t.canvas } else { t.hover })
        .cursor(Cursor::Pointer)
        .on_press(move |st: &mut AppState| st.activate_tab(&tid_act))
        .on_hover_change(move |st: &mut AppState, entered, _tx| {
            if entered {
                st.hovered_tab_id = Some(tid_hover.clone());
            } else if st.hovered_tab_id.as_ref() == Some(&tid_hover) {
                st.hovered_tab_id = None;
            }
        })
        .child(ic(
            glyph,
            sz::DESK_SM,
            if active { t.ink } else { t.ink_muted },
        ))
        .child(
            text(title)
                .font(if active {
                    ui_ty::SIDEBAR_ACTIVE
                } else {
                    ui_ty::CAPTION
                })
                .color(if active { t.ink } else { t.ink_secondary })
                .truncate()
                .grow(1.0)
                .shrink(),
        );

    if show_close {
        tab_el = tab_el.child(
            el().key(format!("tab-close-{}", tab.id))
                .size(20.0, 20.0)
                .radius(radius::XS)
                .center()
                .hover(t.active)
                .cursor(Cursor::Pointer)
                .help(s.locale.t("关闭标签页 (⌘W)", "Close Tab (⌘W)"))
                .on_press(move |st: &mut AppState| st.close_tab(&tid_close))
                .child(ic(&icons::CLOSE, sz::DESK_CHEVRON, t.ink_muted)),
        );
    }

    tab_el
}

/// 移动端（iOS / Android）原生外壳：安全区避让 + 软键盘弹起自动隐藏 + 现代 iOS 悬浮玻璃胶囊导航岛 + 独立悬浮新建圆钮
fn mobile_shell(
    s: &AppState,
    main_content: El,
    t: &NotionTheme,
    m: &LayoutMetrics,
    system_dark: bool,
) -> El {
    let kb_open = m.keyboard_inset > 0.0;
    let home_active = !s.palette_open && (s.nav_view == NavView::Home || s.nav_view == NavView::Page);
    let search_active = s.palette_open;
    let ai_active = !s.palette_open && s.nav_view == NavView::AiHome;

    // 现代 iOS 26 悬浮玻璃主导航胶囊（选中项自动展开药丸底+文字，未选中项仅留精致矢量图标）
    let dock_bg = if t.dark {
        t.surface.alpha(0.92)
    } else {
        t.surface.alpha(0.96)
    };
    let dock_border = if t.dark {
        t.border_strong
    } else {
        t.border
    };

    let nav_capsule = row()
        .key("mobile-nav-capsule")
        .h(52.0)
        .px(5.0)
        .py(5.0)
        .gap(4.0)
        .center_y()
        .radius(radius::PILL)
        .fill(dock_bg)
        .border(1.0, dock_border)
        .box_shadow(t.popover_shadow())
        .child(mob_tab(
            "mt-home",
            &icons::HOME,
            s.locale.t("主页", "Home"),
            home_active,
            t,
            |st| {
                st.palette_open = false;
                st.navigate_to_view(NavView::Home);
            },
        ))
        .child(mob_tab(
            "mt-search",
            &icons::SEARCH,
            s.locale.t("搜索", "Search"),
            search_active,
            t,
            |st| {
                st.open_palette();
            },
        ))
        .child(mob_tab(
            "mt-ai",
            &icons::SPARKLE,
            "AI",
            ai_active,
            t,
            |st| {
                st.palette_open = false;
                st.navigate_to_view(NavView::AiHome);
            },
        ));

    // 右侧独立分离的主操作悬浮圆钮（Compose / New Page）
    let compose_orb = el()
        .key("mt-new")
        .size(52.0, 52.0)
        .radius(radius::PILL)
        .center()
        .fill(t.ai_accent)
        .hover(t.ai_accent_hover)
        .box_shadow(t.popover_shadow())
        .cursor(Cursor::Pointer)
        .help(s.locale.t("新建页面", "New Page"))
        .on_press(|st: &mut AppState| {
            st.palette_open = false;
            st.create_new_page(None);
        })
        .child(ic(&icons::SQUARE_PEN, 20.0, t.ai_on_accent));

    let dock_y = (m.height - m.safe_bottom - 66.0).max(0.0);
    let tab_bar = row()
        .key("mobile-tab-bar")
        .w_full()
        .h(56.0)
        .px(16.0)
        .gap(12.0)
        .center()
        .absolute(0.0, dock_y)
        .child(nav_capsule)
        .child(compose_orb);

    let mut shell = col()
        .w_full()
        .h_full()
        .pt(m.safe_top)
        .pb(if kb_open { m.keyboard_inset } else { m.safe_bottom })
        .fill(t.canvas)
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .w_full()
                .child(main_content),
        );

    if !kb_open {
        shell = shell.child(tab_bar);
    }

    if s.mobile_drawer_open {
        shell = shell.child(
            row()
                .key("mobile-drawer-backdrop")
                .w_full()
                .h_full()
                .absolute(0.0, 0.0)
                .fill(t.backdrop)
                .on_press(|st: &mut AppState| st.mobile_drawer_open = false)
                .child(
                    el().w((m.width * 0.80).min(300.0))
                        .h_full()
                        .pt(m.safe_top)
                        .pb(m.safe_bottom)
                        .fill(t.sidebar)
                        .on_press(|_: &mut AppState| {})
                        .child(sidebar::sidebar_view(s, t, system_dark, true)),
                ),
        );
    }

    shell
}

fn mob_tab(
    key: &'static str,
    glyph: &'static Icon,
    label: &str,
    active: bool,
    t: &NotionTheme,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    let color = if active { t.ink } else { t.ink_muted };
    let mut item = row()
        .key(key)
        .h(42.0)
        .px(if active { 15.0 } else { 14.0 })
        .gap(6.0)
        .center()
        .radius(radius::PILL)
        .fill(if active {
            t.active
        } else {
            rune::Color::TRANSPARENT
        })
        .hover(t.hover)
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .child(ic(glyph, 19.0, color));

    if active {
        item = item.child(text(label).font(ui_ty::SIDEBAR_ACTIVE).color(color));
    }

    item
}

fn handle_global_key(st: &mut AppState, ev: &KeyEvent, _tx: &mut Tx) -> bool {
    // 每次交互前同步脏编辑
    st.flush_edits_to_store();

    // 全局快捷键
    if ev.is_command('k') {
        if st.palette_open {
            st.palette_open = false;
        } else {
            st.open_palette();
        }
        return true;
    }
    if ev.is_command('\\') {
        st.sidebar_open = !st.sidebar_open;
        return true;
    }
    if ev.is_command('t') {
        st.open_blank_new_tab();
        return true;
    }
    if ev.is_command('w')
        && let Some(tid) = st.active_tab_id.clone()
    {
        st.close_tab(&tid);
        return true;
    }
    if ev.is_command('j') {
        st.ai_mode = if st.ai_mode == AiPanelMode::SidePanel {
            AiPanelMode::Closed
        } else {
            AiPanelMode::SidePanel
        };
        return true;
    }
    if ev.is_command('z') {
        if ev.mods.shift {
            st.redo();
        } else {
            st.undo();
        }
        return true;
    }

    // `⌘K` 面板导航
    if st.palette_open {
        st.refresh_palette_search();
        let len = st.palette_hits.len();
        match ev.key {
            Key::Escape => {
                st.palette_open = false;
                return true;
            }
            Key::Down if len > 0 => {
                st.palette_idx = (st.palette_idx + 1) % len;
                return true;
            }
            Key::Up if len > 0 => {
                st.palette_idx = if st.palette_idx == 0 {
                    len - 1
                } else {
                    st.palette_idx - 1
                };
                return true;
            }
            _ => return false,
        }
    }

    // `/` 斜杠菜单导航
    if st.slash_menu.is_some() {
        let cmds = st.filtered_slash_commands();
        let len = cmds.len();
        match ev.key {
            Key::Escape => {
                st.slash_menu = None;
                return true;
            }
            Key::Down if len > 0 => {
                if let Some(m) = &mut st.slash_menu {
                    m.selected_idx = (m.selected_idx + 1) % len;
                }
                return true;
            }
            Key::Up if len > 0 => {
                if let Some(m) = &mut st.slash_menu {
                    m.selected_idx = if m.selected_idx == 0 {
                        len - 1
                    } else {
                        m.selected_idx - 1
                    };
                }
                return true;
            }
            Key::Enter if len > 0 => {
                let idx = st.slash_menu.as_ref().map(|m| m.selected_idx).unwrap_or(0);
                if let Some(cmd) = cmds.get(idx) {
                    st.execute_slash_command(cmd.id);
                }
                return true;
            }
            _ => {}
        }
    }

    // Esc 依次关闭浮层
    if ev.key == Key::Escape {
        if st.page_menu.is_some() {
            st.close_page_menu();
            return true;
        }
        if st.ai_model_picker_open {
            st.ai_model_picker_open = false;
            return true;
        }
        if st.settings_open {
            st.settings_open = false;
            return true;
        }
        if st.sidebar_custom_open {
            st.sidebar_custom_open = false;
            return true;
        }
        if st.page_peek.is_some() {
            st.close_page_peek();
            return true;
        }
        if st.row_peek.is_some() {
            st.close_row_peek();
            return true;
        }
        if st.templates_open {
            st.templates_open = false;
            return true;
        }
        if st.import_sync_open {
            st.import_sync_open = false;
            return true;
        }
        if st.ai_settings_open {
            st.ai_settings_open = false;
            return true;
        }
        if st.ai_threads_drawer_open {
            st.ai_threads_drawer_open = false;
            return true;
        }
        if st.inline_ai.is_some() {
            st.inline_ai = None;
            return true;
        }
        if st.block_menu_id.is_some() {
            st.block_menu_id = None;
            return true;
        }
        if st.style_popover_open {
            st.style_popover_open = false;
            return true;
        }
        if st.trash_open {
            st.trash_open = false;
            return true;
        }
        if st.ai_mode != AiPanelMode::Closed {
            st.ai_mode = AiPanelMode::Closed;
            return true;
        }
    }

    // 编辑器块级按键：仅在正文块实际聚焦且无浮层/AI 输入聚焦时生效，避免截胡 AI 输入框或弹窗的 Backspace/Tab
    let modal_or_ai_focused = st.ai_input.focused
        || st.title_edit.focused
        || st.inline_ai.is_some()
        || st.ai_settings_open
        || st.ai_model_picker_open
        || st.settings_open
        || st.sidebar_custom_open
        || st.page_menu.is_some()
        || st.page_peek.is_some()
        || st.import_sync_open
        || st.templates_open
        || st.row_peek.is_some();
    if st.nav_view == NavView::Page
        && !modal_or_ai_focused
        && let Some(bid) = st.focused_block_id.clone()
        && st.block_edits.get(&bid).is_some_and(|e| e.focused)
    {
        if matches!(&ev.key, Key::Text(s) if s == " ")
            && !ev.mods.cmd
            && !ev.mods.ctrl
            && st
                .block_edits
                .get(&bid)
                .is_some_and(|e| e.text.is_empty())
        {
            st.open_inline_ai(&bid, "空行 AI 写作");
            return true;
        }
        if ev.key == Key::Backspace && !ev.mods.cmd && !ev.mods.ctrl {
            return st.handle_backspace_at_start(&bid);
        }
        if ev.key == Key::Tab {
            st.indent_block(&bid, ev.mods.shift);
            return true;
        }
    }

    false
}
