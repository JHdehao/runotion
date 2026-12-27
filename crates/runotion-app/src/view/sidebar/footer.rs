//! 左侧栏底部工具栏（统一收敛至「设置」入口，主题与回收站均在设置中心内管理）

use crate::state::{AppState, SettingsTab};
use crate::theme::{NotionTheme, radius, ui_ty};
use crate::view::icons::{self, ic, sz};
use rune::{Cursor, El, row, text};

pub(super) fn sidebar_footer(s: &AppState, t: &NotionTheme, _system_dark: bool) -> El {
    // 左下角收敛为单行极简统一「⚙ 设置」入口（主题外观、侧栏、AI、同步与回收站均在其内）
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
                .help(s.locale.t(
                    "主题外观、侧边栏、AI、同步与回收站",
                    "Settings, Theme & Trash",
                ))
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
}
