//! 设置中心多标签浮层壳与侧栏自定义面板

mod tabs;

use super::{seg_pill, toggle_row};
use crate::i18n::Locale;
use crate::state::{AppState, SettingsTab};
use crate::theme::{NotionTheme, radius, ui_ty};
use crate::view::icons::{self, ic, sz};
use crate::viewport::LayoutMetrics;
use rune::{Cursor, El, ScrollSpec, col, el, row, text, text_input};
use tabs::{
    settings_ai_body, settings_general_body, settings_sidebar_body, settings_sync_body,
    settings_trash_body,
};

/// 侧边栏偏好设置共享主体（自定义侧边栏弹窗与设置中心「侧边栏」分栏共用同一套行与 widget key）
pub(super) fn sidebar_prefs_body(s: &AppState, t: &NotionTheme) -> El {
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

    col()
        .w_full()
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
        .child(sections_box)
}

/// 自定义侧边栏设置弹窗（控制各栏目显隐、「最近」条数与侧栏宽度，自动持久化）
pub fn sidebar_customize_overlay(s: &AppState, t: &NotionTheme, m: &LayoutMetrics) -> El {
    let avail_h = (m.height - m.safe_top - m.bottom_clearance() - 32.0).max(0.0);
    let body_max_h = (avail_h - 44.0).max(0.0);
    let modal = col()
        .key("sidebar-custom-modal")
        .w_full()
        .max_w(440.0)
        .max_h(avail_h)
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
                .shrink()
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
                .key("sidebar-custom-scroll")
                .w_full()
                .max_h(body_max_h)
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .px(16.0)
                .py(12.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(sidebar_prefs_body(s, t)),
        );

    col()
        .key("sidebar-custom-backdrop")
        .w_full()
        .h_full()
        .pt(m.safe_top + 16.0)
        .pb(m.bottom_clearance())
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
        SettingsTab::Trash => settings_trash_body(s, t),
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

    let trash_tab_label = if s.trash.is_empty() {
        s.locale.t("回收站", "Trash").to_string()
    } else {
        format!("{} ({})", s.locale.t("回收站", "Trash"), s.trash.len())
    };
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
                        s.locale.t("侧栏", "Sidebar"),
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
                    ))
                    .child(tab_btn(
                        "st-tab-trash",
                        SettingsTab::Trash,
                        &trash_tab_label,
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
                        s.locale.t("常规与主题", "General"),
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
                    ))
                    .child(tab_btn(
                        "st-tab-trash",
                        SettingsTab::Trash,
                        &trash_tab_label,
                    )),
            )
            .child(scroll_content)
    };

    // 含 Medium 平板/分屏与短窗口：宽高均按当前视口收敛，避免固定 660×520 溢出裁剪
    let modal_w = (m.width - 20.0).clamp(0.0, 660.0);
    let modal_h = if is_mob {
        let avail_h = (m.height - m.safe_top - m.bottom_clearance() - 48.0).max(0.0);
        avail_h.min(620.0)
    } else {
        520.0_f32.min(
            (m.height - 64.0 - m.safe_top - m.safe_bottom).max(320.0),
        )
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
        .pt(if is_mob { m.safe_top + 20.0 } else { 64.0 + m.safe_top })
        .pb(m.safe_bottom)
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

