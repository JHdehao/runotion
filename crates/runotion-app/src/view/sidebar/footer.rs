//! 左侧栏底部工具栏（设置 / 回收站 / 主题切换）

use crate::state::{AppState, SettingsTab};
use crate::theme::{NotionTheme, radius, ui_ty};
use crate::view::icons::{self, ic, sz};
use rune::{Cursor, El, el, row, text};

pub(super) fn sidebar_footer(s: &AppState, t: &NotionTheme, system_dark: bool) -> El {
    let trash_badge = if s.trash.is_empty() {
        None
    } else {
        Some(format!("{}", s.trash.len()))
    };

    // 左下角收敛为单行极简工具栏：左侧统一「⚙ 设置」入口 + 右侧轻量「回收站」「主题」图标钮
    row()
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
                .on_press(|st: &mut AppState| {
                    st.trash_open = !st.trash_open;
                    st.trash_confirm_id = None;
                })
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
        )
}
