//! 设置中心多标签浮层与侧栏自定义面板

use super::{keychain_status_badge, seg_pill, settings_field, toggle_row};
use crate::i18n::Locale;
use crate::state::{AppState, SettingsTab};
use crate::theme::{NotionTheme, ThemeMode, radius, ui_ty};
use crate::view::icons::{self, ic, sz};
use crate::viewport::LayoutMetrics;
use rune::{Cursor, El, FileDialogOptions, ScrollSpec, Tx, col, el, row, text, text_input};
use runotion_agent::ProviderKind;

/// 自定义侧边栏设置弹窗（控制各栏目显隐、「最近」条数与侧栏宽度，自动持久化）
pub fn sidebar_customize_overlay(s: &AppState, t: &NotionTheme) -> El {
    let prefs = &s.sidebar_prefs;

    let limit_row = row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            text(s.locale.t("「最近」显示条数", "Recent Items to Show"))
                .font(ui_ty::BTN)
                .color(t.ink)
                .grow(1.0),
        )
        .child(seg_pill(
            "sb-rec-lim-3",
            s.locale.t("3 条", "3 items"),
            prefs.recent_limit == 3,
            t,
            |st| st.update_sidebar_prefs(|p| p.recent_limit = 3),
        ))
        .child(seg_pill(
            "sb-rec-lim-5",
            s.locale.t("5 条", "5 items"),
            prefs.recent_limit == 5,
            t,
            |st| st.update_sidebar_prefs(|p| p.recent_limit = 5),
        ))
        .child(seg_pill(
            "sb-rec-lim-8",
            s.locale.t("8 条", "8 items"),
            prefs.recent_limit == 8,
            t,
            |st| st.update_sidebar_prefs(|p| p.recent_limit = 8),
        ));

    let width_row = row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            text(s.locale.t("侧边栏宽度", "Sidebar Width"))
                .font(ui_ty::BTN)
                .color(t.ink)
                .grow(1.0),
        )
        .child(seg_pill(
            "sb-w-compact",
            s.locale.t("紧凑", "Compact"),
            (prefs.width - 216.0).abs() < 4.0,
            t,
            |st| st.update_sidebar_prefs(|p| p.width = 216.0),
        ))
        .child(seg_pill(
            "sb-w-std",
            s.locale.t("标准", "Standard"),
            (prefs.width - 242.0).abs() < 4.0,
            t,
            |st| st.update_sidebar_prefs(|p| p.width = 242.0),
        ))
        .child(seg_pill(
            "sb-w-wide",
            s.locale.t("宽敞", "Wide"),
            (prefs.width - 280.0).abs() < 4.0,
            t,
            |st| st.update_sidebar_prefs(|p| p.width = 280.0),
        ));

    // 自定义板块管理（`+ 添加板块` + 已有板块列表管理）
    let mut sections_box = col()
        .w_full()
        .gap(6.0)
        .child(
            text(s.locale.t("自定义板块", "Custom Sections"))
                .font(ui_ty::SIDEBAR_SECTION)
                .color(t.ink_muted),
        )
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(
                    el().grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .px(10.0)
                        .py(6.0)
                        .radius(radius::MD)
                        .fill(t.surface_subtle)
                        .border(1.0, t.border)
                        .child(
                            text_input(&s.new_section_name, ui_ty::CAPTION)
                                .key("sbc-new-section-input")
                                .label(s.locale.t("新板块名称", "New Section Name"))
                                .placeholder(
                                    s.locale.t(
                                        "输入板块名称，例如：工作项目 / 常用工具",
                                        "Enter section name, e.g. Projects / Tools",
                                    ),
                                    t.ink_placeholder,
                                )
                                .color(t.ink)
                                .w_full()
                                .on_edit(|st: &mut AppState| &mut st.new_section_name)
                                .on_submit(|st: &mut AppState, _tx| st.add_sidebar_section()),
                        ),
                )
                .child(
                    el().key("sbc-add-section-btn")
                        .h(28.0)
                        .px(10.0)
                        .radius(radius::SM)
                        .center()
                        .fill(t.ai_accent)
                        .hover(t.ai_accent_hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.add_sidebar_section())
                        .child(
                            text(s.locale.t("+ 添加板块", "+ Add Section"))
                                .font(ui_ty::MICRO)
                                .color(t.ai_on_accent),
                        ),
                ),
        );

    for sec in &prefs.custom_sections {
        let sid_del = sec.id.clone();
        let sid_pin = sec.id.clone();
        let cur_in_sec = s
            .active_page_id
            .as_ref()
            .is_some_and(|pid| sec.page_ids.iter().any(|x| x == pid.as_str()));
        sections_box = sections_box.child(
            row()
                .key(format!("sbc-sec-item-{}", sec.id))
                .w_full()
                .h(30.0)
                .px(8.0)
                .gap(6.0)
                .center_y()
                .radius(radius::SM)
                .fill(t.surface_subtle)
                .child(
                    text(match s.locale {
                        Locale::ZhCn => format!("{}（{} 页）", sec.title, sec.page_ids.len()),
                        Locale::EnUs => format!("{} ({} pages)", sec.title, sec.page_ids.len()),
                    })
                        .font(ui_ty::CAPTION)
                        .color(t.ink)
                        .truncate()
                        .grow(1.0)
                        .shrink(),
                )
                .child(
                    el().key(format!("sbc-sec-toggle-cur-{}", sec.id))
                        .h(22.0)
                        .px(7.0)
                        .radius(radius::XS)
                        .center()
                        .fill(if cur_in_sec { t.ai_accent } else { t.surface })
                        .border(1.0, t.border)
                        .cursor(Cursor::Pointer)
                        .on_press(move |st: &mut AppState| {
                            if let Some(pid) = st.active_page_id.clone() {
                                st.toggle_page_in_section(&sid_pin, &pid);
                            }
                        })
                        .child(
                            text(if cur_in_sec {
                                s.locale.t("已收录", "Added")
                            } else {
                                s.locale.t("+ 收录当前页", "+ Add Current Page")
                            })
                                .font(ui_ty::MICRO)
                                .color(if cur_in_sec {
                                    t.ai_on_accent
                                } else {
                                    t.ink_secondary
                                }),
                        ),
                )
                .child(
                    el().key(format!("sbc-sec-del-{}", sec.id))
                        .size(20.0, 20.0)
                        .radius(radius::XS)
                        .center()
                        .hover(t.danger_soft)
                        .cursor(Cursor::Pointer)
                        .help(s.locale.t("删除板块", "Delete Section"))
                        .on_press(move |st: &mut AppState| st.delete_sidebar_section(&sid_del))
                        .child(ic(&icons::CLOSE, sz::DESK_SM, t.ink_muted)),
                ),
        );
    }

    let modal = col()
        .key("sidebar-custom-modal")
        .w_full()
        .max_w(440.0)
        .radius(radius::XL)
        .fill(t.surface)
        .border(1.0, t.border_strong)
        .box_shadow(t.popover_shadow())
        .child(
            row()
                .w_full()
                .h(44.0)
                .px(16.0)
                .gap(8.0)
                .center_y()
                .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
                .child(crate::view::sidebar_toggle_icon(t.ink_secondary))
                .child(
                    text(s.locale.t("自定义侧边栏", "Customize Sidebar"))
                        .font(ui_ty::WORKSPACE)
                        .color(t.ink)
                        .grow(1.0),
                )
                .child(
                    el().key("sb-custom-close")
                        .size(24.0, 24.0)
                        .radius(radius::SM)
                        .center()
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.sidebar_custom_open = false)
                        .child(ic(&icons::CLOSE, sz::DESK_ITEM, t.ink_muted)),
                ),
        )
        .child(
            col()
                .w_full()
                .px(16.0)
                .py(12.0)
                .gap(8.0)
                .child(toggle_row(
                    "sbc-quick",
                    s.locale
                        .t("显示快捷导航（搜索 / AI / 主页）", "Show Quick Nav (Search / AI / Home)"),
                    prefs.show_quick_nav,
                    t,
                    |st| {
                        st.update_sidebar_prefs(|p| p.show_quick_nav = !p.show_quick_nav);
                    },
                ))
                .child(toggle_row(
                    "sbc-recent",
                    s.locale.t("显示「最近」栏目", "Show Recent Section"),
                    prefs.show_recent,
                    t,
                    |st| {
                        st.update_sidebar_prefs(|p| p.show_recent = !p.show_recent);
                    },
                ))
                .child(toggle_row(
                    "sbc-fav",
                    s.locale.t("显示「收藏」栏目", "Show Favorites Section"),
                    prefs.show_favorites,
                    t,
                    |st| {
                        st.update_sidebar_prefs(|p| p.show_favorites = !p.show_favorites);
                    },
                ))
                .child(toggle_row(
                    "sbc-priv",
                    s.locale.t("显示「私人空间」目录", "Show Private Pages"),
                    prefs.show_private,
                    t,
                    |st| {
                        st.update_sidebar_prefs(|p| p.show_private = !p.show_private);
                    },
                ))
                .child(el().w_full().h(1.0).my(4.0).fill(t.divider))
                .child(limit_row)
                .child(width_row)
                .child(el().w_full().h(1.0).my(4.0).fill(t.divider))
                .child(sections_box),
        );

    col()
        .key("sidebar-custom-backdrop")
        .w_full()
        .h_full()
        .pt(64.0)
        .px(16.0)
        .center_y()
        .fill(t.backdrop)
        .on_press(|st: &mut AppState| st.sidebar_custom_open = false)
        .child(
            el().w_full()
                .max_w(440.0)
                .on_press(|_: &mut AppState| {})
                .child(modal),
        )
}


/// 统一收敛「设置」中心弹窗（桌面双栏 / iOS 移动端顶部横向 Tab 自适应，清爽收纳：常规 / 侧边栏 / AI 引擎 / 同步与备份）
pub fn settings_hub_overlay(
    s: &AppState,
    t: &NotionTheme,
    m: &LayoutMetrics,
    system_dark: bool,
) -> El {
    let is_mob = m.is_mobile();
    let cur = s.settings_tab;

    let tab_btn = |key: &'static str, tab: SettingsTab, label: &str| {
        let active = cur == tab;
        el().key(key)
            .h(30.0)
            .px(10.0)
            .radius(radius::MD)
            .center_y()
            .fill(if active {
                t.active
            } else {
                rune::Color::TRANSPARENT
            })
            .hover(t.hover)
            .cursor(Cursor::Pointer)
            .on_press(move |st: &mut AppState| st.open_settings(tab))
            .child(
                text(label)
                    .font(if active {
                        ui_ty::SIDEBAR_ACTIVE
                    } else {
                        ui_ty::SIDEBAR_ITEM
                    })
                    .color(if active { t.ink } else { t.ink_secondary }),
            )
    };

    let content: El = match cur {
        SettingsTab::General => settings_general_body(s, t, system_dark),
        SettingsTab::Sidebar => settings_sidebar_body(s, t),
        SettingsTab::Ai => settings_ai_body(s, t),
        SettingsTab::Sync => settings_sync_body(s, t),
    };

    let scroll_content = col()
        .key("settings-hub-scroll")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .min_h(0.0)
        .w_full()
        .px(if is_mob { 14.0 } else { 20.0 })
        .py(16.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(content);

    let body = if is_mob {
        col()
            .w_full()
            .grow(1.0)
            .shrink()
            .min_h(0.0)
            .child(
                row()
                    .w_full()
                    .px(10.0)
                    .py(8.0)
                    .gap(4.0)
                    .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
                    .child(tab_btn(
                        "st-tab-general",
                        SettingsTab::General,
                        s.locale.t("常规", "General"),
                    ))
                    .child(tab_btn(
                        "st-tab-sidebar",
                        SettingsTab::Sidebar,
                        s.locale.t("侧边栏", "Sidebar"),
                    ))
                    .child(tab_btn(
                        "st-tab-ai",
                        SettingsTab::Ai,
                        s.locale.t("AI", "AI"),
                    ))
                    .child(tab_btn(
                        "st-tab-sync",
                        SettingsTab::Sync,
                        s.locale.t("同步", "Sync"),
                    )),
            )
            .child(scroll_content)
    } else {
        row()
            .w_full()
            .grow(1.0)
            .shrink()
            .min_h(0.0)
            .child(
                col()
                    .w(156.0)
                    .h_full()
                    .px(8.0)
                    .py(12.0)
                    .gap(3.0)
                    .fill(t.sidebar)
                    .border_sides([0.0, 1.0, 0.0, 0.0], t.border)
                    .child(tab_btn(
                        "st-tab-general",
                        SettingsTab::General,
                        s.locale.t("常规与语言", "General"),
                    ))
                    .child(tab_btn(
                        "st-tab-sidebar",
                        SettingsTab::Sidebar,
                        s.locale.t("侧边栏与板块", "Sidebar"),
                    ))
                    .child(tab_btn(
                        "st-tab-ai",
                        SettingsTab::Ai,
                        s.locale.t("AI 接口", "AI API"),
                    ))
                    .child(tab_btn(
                        "st-tab-sync",
                        SettingsTab::Sync,
                        s.locale.t("同步与备份", "Sync & Backup"),
                    )),
            )
            .child(scroll_content)
    };

    let modal_w = if is_mob {
        (m.width - 20.0).max(300.0)
    } else {
        660.0
    };
    let modal_h = if is_mob {
        (m.height - m.safe_top - m.safe_bottom - 48.0).clamp(360.0, 620.0)
    } else {
        520.0
    };

    let modal = col()
        .key("settings-hub-modal")
        .w(modal_w)
        .h(modal_h)
        .radius(radius::XL)
        .fill(t.surface)
        .border(1.0, t.border_strong)
        .box_shadow(t.popover_shadow())
        .clip_soft(0.0)
        .child(
            row()
                .w_full()
                .h(44.0)
                .px(16.0)
                .gap(8.0)
                .center_y()
                .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
                .child(ic(&icons::SETTINGS, 18.0, t.ink_secondary))
                .child(
                    text(s.locale.t("设置", "Settings"))
                        .font(ui_ty::WORKSPACE)
                        .color(t.ink)
                        .grow(1.0),
                )
                .child(
                    el().key("settings-hub-close")
                        .size(26.0, 26.0)
                        .radius(radius::SM)
                        .center()
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.settings_open = false)
                        .child(ic(&icons::CLOSE, sz::DESK_ITEM, t.ink_muted)),
                ),
        )
        .child(body);

    col()
        .key("settings-hub-backdrop")
        .w_full()
        .h_full()
        .pt(if is_mob { m.safe_top + 20.0 } else { 64.0 })
        .px(10.0)
        .center_y()
        .fill(t.backdrop)
        .on_press(|st: &mut AppState| st.settings_open = false)
        .child(
            el().w(modal_w)
                .on_press(|_: &mut AppState| {})
                .child(modal),
        )
}

fn settings_general_body(s: &AppState, t: &NotionTheme, _system_dark: bool) -> El {
    col()
        .w_full()
        .gap(16.0)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text(s.locale.t("外观", "Appearance"))
                        .font(ui_ty::BTN)
                        .color(t.ink)
                        .grow(1.0),
                )
                .child(seg_pill(
                    "st-theme-light",
                    s.locale.t("浅色", "Light"),
                    s.theme_mode == ThemeMode::Light,
                    t,
                    |st| st.theme_mode = ThemeMode::Light,
                ))
                .child(seg_pill(
                    "st-theme-dark",
                    s.locale.t("深炭", "Dark"),
                    s.theme_mode == ThemeMode::Dark,
                    t,
                    |st| st.theme_mode = ThemeMode::Dark,
                ))
                .child(seg_pill(
                    "st-theme-sys",
                    s.locale.t("系统", "System"),
                    s.theme_mode == ThemeMode::System,
                    t,
                    |st| st.theme_mode = ThemeMode::System,
                )),
        )
        .child(el().w_full().h(1.0).fill(t.divider))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text(s.locale.t("语言", "Language"))
                        .font(ui_ty::BTN)
                        .color(t.ink)
                        .grow(1.0),
                )
                .child(seg_pill(
                    "st-lang-zh",
                    "中文",
                    s.locale == Locale::ZhCn,
                    t,
                    |st| st.set_locale(Locale::ZhCn),
                ))
                .child(seg_pill(
                    "st-lang-en",
                    "English",
                    s.locale == Locale::EnUs,
                    t,
                    |st| st.set_locale(Locale::EnUs),
                )),
        )
        .child(el().w_full().h(1.0).fill(t.divider))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text(s.locale.t("本地 MCP 端口", "Local MCP"))
                        .font(ui_ty::BTN)
                        .color(t.ink)
                        .grow(1.0),
                )
                .child(if let Some(ep) = &s.mcp_endpoint {
                    let ep_copy = ep.clone();
                    el().key("st-mcp-copy")
                        .h(26.0)
                        .px(8.0)
                        .radius(radius::SM)
                        .center()
                        .fill(t.surface_subtle)
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .help(s.locale.t("点击复制 MCP 端点地址", "Copy MCP endpoint"))
                        .on_press(move |st: &mut AppState, tx: &mut Tx| {
                            tx.copy(ep_copy.clone());
                            st.status_toast = Some(
                                st.locale
                                    .t("已复制 MCP 地址", "MCP endpoint copied")
                                    .to_string(),
                            );
                        })
                        .child(text(ep.as_str()).font(ui_ty::MICRO).color(t.ink_secondary))
                } else {
                    text(s.locale.t("未启用", "Inactive"))
                        .font(ui_ty::MICRO)
                        .color(t.ink_muted)
                }),
        )
        .child(el().w_full().h(1.0).fill(t.divider))
        .child(
            row()
                .w_full()
                .center_y()
                .child(
                    text(s.locale.t("版本", "Version"))
                        .font(ui_ty::BTN)
                        .color(t.ink)
                        .grow(1.0),
                )
                .child(text("Runotion v0.1.0").font(ui_ty::MICRO).color(t.ink_muted)),
        )
}

fn settings_sidebar_body(s: &AppState, t: &NotionTheme) -> El {
    let prefs = &s.sidebar_prefs;

    let limit_row = row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            text(s.locale.t("「最近」条数", "Recent Limit"))
                .font(ui_ty::BTN)
                .color(t.ink)
                .grow(1.0),
        )
        .child(seg_pill(
            "sb-rec-lim-3",
            "3",
            prefs.recent_limit == 3,
            t,
            |st| st.update_sidebar_prefs(|p| p.recent_limit = 3),
        ))
        .child(seg_pill(
            "sb-rec-lim-5",
            "5",
            prefs.recent_limit == 5,
            t,
            |st| st.update_sidebar_prefs(|p| p.recent_limit = 5),
        ))
        .child(seg_pill(
            "sb-rec-lim-8",
            "8",
            prefs.recent_limit == 8,
            t,
            |st| st.update_sidebar_prefs(|p| p.recent_limit = 8),
        ));

    let width_row = row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            text(s.locale.t("侧栏宽度", "Sidebar Width"))
                .font(ui_ty::BTN)
                .color(t.ink)
                .grow(1.0),
        )
        .child(seg_pill(
            "sb-w-compact",
            s.locale.t("紧凑", "Compact"),
            (prefs.width - 216.0).abs() < 4.0,
            t,
            |st| st.update_sidebar_prefs(|p| p.width = 216.0),
        ))
        .child(seg_pill(
            "sb-w-std",
            s.locale.t("标准", "Standard"),
            (prefs.width - 242.0).abs() < 4.0,
            t,
            |st| st.update_sidebar_prefs(|p| p.width = 242.0),
        ))
        .child(seg_pill(
            "sb-w-wide",
            s.locale.t("宽敞", "Wide"),
            (prefs.width - 280.0).abs() < 4.0,
            t,
            |st| st.update_sidebar_prefs(|p| p.width = 280.0),
        ));

    let mut sections_box = col()
        .w_full()
        .gap(6.0)
        .child(
            text(s.locale.t("自定义板块", "Custom Sections"))
                .font(ui_ty::SIDEBAR_SECTION)
                .color(t.ink_muted),
        )
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(
                    el().grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .px(10.0)
                        .py(6.0)
                        .radius(radius::MD)
                        .fill(t.surface_subtle)
                        .border(1.0, t.border)
                        .child(
                            text_input(&s.new_section_name, ui_ty::CAPTION)
                                .key("sbc-new-section-input")
                                .label(s.locale.t("新板块名称", "New Section Name"))
                                .placeholder(
                                    s.locale.t("输入板块名称…", "Section name..."),
                                    t.ink_placeholder,
                                )
                                .color(t.ink)
                                .w_full()
                                .on_edit(|st: &mut AppState| &mut st.new_section_name)
                                .on_submit(|st: &mut AppState, _tx| st.add_sidebar_section()),
                        ),
                )
                .child(
                    el().key("sbc-add-section-btn")
                        .h(28.0)
                        .px(10.0)
                        .radius(radius::SM)
                        .center()
                        .fill(t.ai_accent)
                        .hover(t.ai_accent_hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.add_sidebar_section())
                        .child(
                            text(s.locale.t("+ 添加板块", "+ Add Section"))
                                .font(ui_ty::MICRO)
                                .color(t.ai_on_accent),
                        ),
                ),
        );

    for sec in &prefs.custom_sections {
        let sid_del = sec.id.clone();
        let sid_pin = sec.id.clone();
        let cur_in_sec = s
            .active_page_id
            .as_ref()
            .is_some_and(|pid| sec.page_ids.iter().any(|x| x == pid.as_str()));
        sections_box = sections_box.child(
            row()
                .key(format!("sbc-sec-item-{}", sec.id))
                .w_full()
                .h(30.0)
                .px(8.0)
                .gap(6.0)
                .center_y()
                .radius(radius::SM)
                .fill(t.surface_subtle)
                .child(
                    text(format!("{} ({})", sec.title, sec.page_ids.len()))
                        .font(ui_ty::CAPTION)
                        .color(t.ink)
                        .truncate()
                        .grow(1.0)
                        .shrink(),
                )
                .child(
                    el().key(format!("sbc-sec-toggle-cur-{}", sec.id))
                        .h(22.0)
                        .px(7.0)
                        .radius(radius::XS)
                        .center()
                        .fill(if cur_in_sec { t.ai_accent } else { t.surface })
                        .border(1.0, t.border)
                        .cursor(Cursor::Pointer)
                        .on_press(move |st: &mut AppState| {
                            if let Some(pid) = st.active_page_id.clone() {
                                st.toggle_page_in_section(&sid_pin, &pid);
                            }
                        })
                        .child(
                            text(if cur_in_sec {
                                s.locale.t("已收录", "Added")
                            } else {
                                s.locale.t("+ 收录当前页", "+ Pin Current")
                            })
                            .font(ui_ty::MICRO)
                            .color(if cur_in_sec {
                                t.ai_on_accent
                            } else {
                                t.ink_secondary
                            }),
                        ),
                )
                .child(
                    el().key(format!("sbc-sec-del-{}", sec.id))
                        .size(20.0, 20.0)
                        .radius(radius::XS)
                        .center()
                        .hover(t.danger_soft)
                        .cursor(Cursor::Pointer)
                        .on_press(move |st: &mut AppState| st.delete_sidebar_section(&sid_del))
                        .child(ic(&icons::CLOSE, sz::DESK_SM, t.ink_muted)),
                ),
        );
    }

    col()
        .w_full()
        .gap(8.0)
        .child(toggle_row(
            "sbc-quick",
            s.locale.t("快捷导航（搜索 / AI / 主页）", "Quick Nav"),
            prefs.show_quick_nav,
            t,
            |st| st.update_sidebar_prefs(|p| p.show_quick_nav = !p.show_quick_nav),
        ))
        .child(toggle_row(
            "sbc-recent",
            s.locale.t("「最近」栏目", "Recent"),
            prefs.show_recent,
            t,
            |st| st.update_sidebar_prefs(|p| p.show_recent = !p.show_recent),
        ))
        .child(toggle_row(
            "sbc-fav",
            s.locale.t("「收藏」栏目", "Favorites"),
            prefs.show_favorites,
            t,
            |st| st.update_sidebar_prefs(|p| p.show_favorites = !p.show_favorites),
        ))
        .child(toggle_row(
            "sbc-priv",
            s.locale.t("「私人空间」目录", "Private"),
            prefs.show_private,
            t,
            |st| st.update_sidebar_prefs(|p| p.show_private = !p.show_private),
        ))
        .child(el().w_full().h(1.0).my(4.0).fill(t.divider))
        .child(limit_row)
        .child(width_row)
        .child(el().w_full().h(1.0).my(4.0).fill(t.divider))
        .child(sections_box)
}

fn settings_ai_body(s: &AppState, t: &NotionTheme) -> El {
    let draft = &s.ai_settings;
    let is_openai = draft.provider == ProviderKind::OpenAiCompat;
    let mut body = col()
        .w_full()
        .gap(10.0)
        .child(
            row()
                .w_full()
                .gap(6.0)
                .child(seg_pill(
                    "ais-pre-local",
                    s.locale.t("本地模型", "Local LLM"),
                    false,
                    t,
                    |st| st.apply_ai_preset("local"),
                ))
                .child(seg_pill("ais-pre-openai", "OpenAI", false, t, |st| {
                    st.apply_ai_preset("openai");
                }))
                .child(seg_pill("ais-pre-anthropic", "Anthropic", false, t, |st| {
                    st.apply_ai_preset("anthropic");
                })),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(seg_pill(
                    "ais-prov-openai",
                    s.locale.t("OpenAI 兼容", "OpenAI Compat"),
                    is_openai,
                    t,
                    |st| st.ai_settings.provider = ProviderKind::OpenAiCompat,
                ))
                .child(seg_pill(
                    "ais-prov-anthropic",
                    "Anthropic",
                    !is_openai,
                    t,
                    |st| st.ai_settings.provider = ProviderKind::Anthropic,
                )),
        )
        .child(settings_field(
            "ais-url-input",
            "Base URL",
            "http://127.0.0.1:11434/v1",
            &draft.base_url,
            t,
            |st| &mut st.ai_settings.base_url,
        ))
        .child(settings_field(
            "ais-model-input",
            s.locale.t("模型 ID", "Model ID"),
            "qwen2.5:14b",
            &draft.model,
            t,
            |st| &mut st.ai_settings.model,
        ))
        .child(settings_field(
            "ais-key-input",
            s.locale.t("API Key（本地可留空）", "API Key (optional locally)"),
            "sk-...",
            &draft.api_key,
            t,
            |st| &mut st.ai_settings.api_key,
        ))
        .child(keychain_status_badge(s, t))
        .child(toggle_row(
            "ais-writes-toggle",
            s.locale.t("允许 AI 直接修改页面", "Allow AI to edit pages"),
            draft.allow_writes,
            t,
            |st| st.ai_settings.allow_writes = !st.ai_settings.allow_writes,
        ));

    if let Some(err) = &draft.error_msg {
        body = body.child(
            el().w_full()
                .px(10.0)
                .py(6.0)
                .radius(radius::SM)
                .fill(t.danger_soft)
                .child(text(err.as_str()).font(ui_ty::MICRO).color(t.danger).wrap()),
        );
    }

    body.child(
        row()
            .w_full()
            .pt(4.0)
            .child(el().grow(1.0))
            .child(
                el().key("ai-settings-save")
                    .h(30.0)
                    .px(14.0)
                    .radius(radius::MD)
                    .center()
                    .fill(t.ai_accent)
                    .hover(t.ai_accent_hover)
                    .cursor(Cursor::Pointer)
                    .on_press(|st: &mut AppState| {
                        st.save_ai_settings();
                        if st.ai_settings.error_msg.is_none() {
                            st.settings_open = false;
                        }
                    })
                    .child(
                        text(s.locale.t("保存并生效", "Save"))
                            .font(ui_ty::BTN)
                            .color(t.ai_on_accent),
                    ),
            ),
    )
}

fn settings_sync_body(s: &AppState, t: &NotionTheme) -> El {
    let mut sync_sec = col()
        .w_full()
        .gap(10.0)
        .child(settings_field(
            "sync-endpoint-input",
            s.locale.t("同步地址（家主机 / Tailscale）", "Sync Endpoint"),
            "http://100.x.y.z:8788",
            &s.sync_endpoint_edit,
            t,
            |st| &mut st.sync_endpoint_edit,
        ))
        .child(settings_field(
            "sync-token-input",
            s.locale.t("同步 Token（可选）", "Sync Token (Optional)"),
            "RUNOTION_SYNCD_TOKEN",
            &s.sync_token_edit,
            t,
            |st| &mut st.sync_token_edit,
        ))
        .child(toggle_row(
            "sync-auto-toggle",
            s.locale.t("自动同步", "Auto Sync"),
            s.auto_sync_enabled,
            t,
            |st| st.toggle_auto_sync(),
        ))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    el().key("sync-export-backup")
                        .h(28.0)
                        .px(10.0)
                        .radius(radius::SM)
                        .center()
                        .fill(t.surface_subtle)
                        .border(1.0, t.border)
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| {
                            let _ = st.export_local_backup();
                        })
                        .child(
                            text(s.locale.t("导出备份", "Export Backup"))
                                .font(ui_ty::MICRO)
                                .color(t.ink),
                        ),
                )
                .child(
                    el().key("sync-export-markdown")
                        .h(28.0)
                        .px(10.0)
                        .radius(radius::SM)
                        .center()
                        .fill(t.surface_subtle)
                        .border(1.0, t.border)
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState, tx: &mut Tx| {
                            let opts = FileDialogOptions {
                                title: st
                                    .locale
                                    .t(
                                        "选择 Markdown 全库导出目录",
                                        "Choose Markdown Export Folder",
                                    )
                                    .to_string(),
                                ..Default::default()
                            };
                            tx.open_folder(opts, |st: &mut AppState, res, _| {
                                st.handle_export_markdown_dialog_result(res);
                            });
                        })
                        .child(
                            text(s.locale.t("导出 Markdown", "Export Markdown"))
                                .font(ui_ty::MICRO)
                                .color(t.ink),
                        ),
                )
                .child(el().grow(1.0))
                .child(
                    el().key("sync-save-btn")
                        .h(28.0)
                        .px(10.0)
                        .radius(radius::SM)
                        .center()
                        .fill(t.surface_subtle)
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.save_sync_config())
                        .child(text(s.locale.t("保存", "Save")).font(ui_ty::MICRO).color(t.ink)),
                )
                .child(
                    el().key("sync-now-btn")
                        .h(28.0)
                        .px(12.0)
                        .radius(radius::SM)
                        .center()
                        .fill(if s.sync_in_progress {
                            t.surface_subtle
                        } else {
                            t.ai_accent
                        })
                        .hover(if s.sync_in_progress {
                            t.surface_subtle
                        } else {
                            t.ai_accent_hover
                        })
                        .cursor(if s.sync_in_progress {
                            Cursor::Default
                        } else {
                            Cursor::Pointer
                        })
                        .on_press(|st: &mut AppState| {
                            if !st.sync_in_progress {
                                st.run_sync_now();
                            }
                        })
                        .child(
                            text(if s.sync_in_progress {
                                s.locale.t("同步中…", "Syncing...")
                            } else {
                                s.locale.t("↻ 立即同步", "↻ Sync Now")
                            })
                            .font(ui_ty::MICRO)
                            .color(if s.sync_in_progress {
                                t.ink_muted
                            } else {
                                t.ai_on_accent
                            }),
                        ),
                ),
        );

    if let Some(msg) = &s.sync_status {
        sync_sec = sync_sec.child(
            el().w_full()
                .px(10.0)
                .py(6.0)
                .radius(radius::SM)
                .fill(t.surface_subtle)
                .child(text(msg.as_str()).font(ui_ty::MICRO).color(t.ink_secondary).wrap()),
        );
    }

    let mut import_sec = col()
        .w_full()
        .gap(8.0)
        .child(
            text(s.locale.t("导入 Markdown / Notion CSV", "Import Markdown / CSV"))
                .font(ui_ty::SIDEBAR_SECTION)
                .color(t.ink_muted),
        )
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(
                    el().grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .px(10.0)
                        .py(6.0)
                        .radius(radius::MD)
                        .fill(t.surface_subtle)
                        .border(1.0, t.border)
                        .child(
                            text_input(&s.import_path_edit, ui_ty::CAPTION)
                                .key("import-path-input")
                                .label(s.locale.t("导入路径", "Import Path"))
                                .placeholder(
                                    s.locale.t("本地 .md / .csv 或文件夹路径", ".md / .csv or folder path"),
                                    t.ink_placeholder,
                                )
                                .color(t.ink)
                                .w_full()
                                .on_edit(|st: &mut AppState| &mut st.import_path_edit)
                                .on_submit(|st: &mut AppState, _tx| st.run_import_from_path()),
                        ),
                )
                .child(
                    el().key("import-path-btn")
                        .h(28.0)
                        .px(10.0)
                        .radius(radius::SM)
                        .center()
                        .fill(t.surface_subtle)
                        .border(1.0, t.border)
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.run_import_from_path())
                        .child(text(s.locale.t("导入", "Import")).font(ui_ty::MICRO).color(t.ink)),
                ),
        );

    if let Some(msg) = &s.import_status {
        import_sec = import_sec.child(
            el().w_full()
                .px(10.0)
                .py(6.0)
                .radius(radius::SM)
                .fill(t.surface_subtle)
                .child(text(msg.as_str()).font(ui_ty::MICRO).color(t.ink_secondary).wrap()),
        );
    }

    col()
        .w_full()
        .gap(14.0)
        .child(sync_sec)
        .child(el().w_full().h(1.0).fill(t.divider))
        .child(import_sec)
}

