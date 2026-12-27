//! Notion 经典浮层子模块：搜索/回收站/模板、页面样式与上下文菜单、AI/导入同步、系统设置中心

mod ai_sync;
mod page_menu;
mod page_style;
mod search_trash;
mod settings;

pub use ai_sync::{ai_model_picker_overlay, ai_settings_overlay, import_sync_overlay};
pub use page_menu::{page_context_menu_overlay, page_peek_overlay};
pub use page_style::{page_style_mobile_sheet, page_style_popover};
pub use search_trash::{history_overlay, search_palette_overlay, templates_overlay, trash_overlay};
pub use settings::{settings_hub_overlay, sidebar_customize_overlay};

use crate::i18n::Locale;
use crate::state::AppState;
use crate::theme::{NotionTheme, radius, ui_ty};
use rune::{Cursor, El, col, el, row, text, text_input};
use runotion_agent::ReasoningEffort;

pub(super) fn keychain_status_badge(s: &AppState, t: &NotionTheme) -> El {
    let backend = crate::state::keychain::active_backend_kind();
    let has_key = s.ai.route.api_key.as_deref().is_some_and(|k| !k.is_empty());
    let (label, accent) = if s.ai.api_key_in_keychain && has_key {
        (
            match s.locale {
                Locale::ZhCn => format!(
                    "已安全存入{}（不会明文写入 SQLite）",
                    backend.label(s.locale)
                ),
                Locale::EnUs => format!(
                    "Secured in {} (never written in plaintext to SQLite)",
                    backend.label(s.locale)
                ),
            },
            t.blue,
        )
    } else if backend.is_secure_os_store() {
        (
            match s.locale {
                Locale::ZhCn => format!(
                    "保存时将自动存入{}，不落盘明文",
                    backend.label(s.locale)
                ),
                Locale::EnUs => format!(
                    "API keys will be saved in {} when stored",
                    backend.label(s.locale)
                ),
            },
            t.ink_muted,
        )
    } else {
        (
            s.locale
                .t(
                    "当前环境无系统钥匙串，将回退至本地应用私有数据库",
                    "System keychain unavailable; falling back to local private database",
                )
                .to_string(),
            t.ink_muted,
        )
    };
    el().key("ai-keychain-status")
        .w_full()
        .px(10.0)
        .py(6.0)
        .radius(radius::SM)
        .fill(t.surface_subtle)
        .border(1.0, t.border)
        .child(text(label).font(ui_ty::MICRO).color(accent).wrap())
}

pub(super) fn effort_label(effort: ReasoningEffort, locale: Locale) -> &'static str {
    match effort {
        ReasoningEffort::Off => locale.t("关闭", "Off"),
        ReasoningEffort::Low => locale.t("低", "Low"),
        ReasoningEffort::Medium => locale.t("中", "Medium"),
        ReasoningEffort::High => locale.t("高", "High"),
    }
}


pub(super) fn preset_card(
    key: &'static str,
    title: &str,
    sub: &str,
    active: bool,
    t: &NotionTheme,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    col()
        .key(key)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .px(10.0)
        .py(8.0)
        .gap(2.0)
        .radius(radius::MD)
        .fill(if active { t.ai_soft } else { t.surface_subtle })
        .border(1.0, if active { t.ai_accent } else { t.border })
        .hover(t.ai_soft)
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .child(
            text(title)
                .font(ui_ty::SIDEBAR_ACTIVE)
                .color(if active { t.ai_accent } else { t.ink })
                .truncate(),
        )
        .child(text(sub).font(ui_ty::MICRO).color(t.ink_muted).truncate())
}


pub(super) fn settings_field(
    key: &'static str,
    label: &'static str,
    placeholder: &'static str,
    edit: &rune::TextEdit,
    t: &NotionTheme,
    accessor: impl Fn(&mut AppState) -> &mut rune::TextEdit + 'static,
) -> El {
    col()
        .w_full()
        .gap(4.0)
        .child(text(label).font(ui_ty::MICRO).color(t.ink_secondary))
        .child(
            el().w_full()
                .px(10.0)
                .py(7.0)
                .radius(radius::MD)
                .fill(t.surface_subtle)
                .border(1.0, t.border)
                .child(
                    text_input(edit, ui_ty::SIDEBAR_ITEM)
                        .key(key)
                        .label(label)
                        .placeholder(placeholder, t.ink_placeholder)
                        .color(t.ink)
                        .w_full()
                        .on_edit(accessor),
                ),
        )
}


/// 密钥脱敏摘要：仅暴露末 4 位，不把已存密钥完整回显到界面
pub(super) fn masked_secret_hint(secret: &str) -> String {
    let trimmed = secret.trim();
    let count = trimmed.chars().count();
    if count == 0 {
        return String::new();
    }
    if count <= 4 {
        return "••••".to_string();
    }
    let tail: String = trimmed.chars().skip(count - 4).collect();
    format!("••••{tail}")
}

/// 密钥输入框占位文案：已存在密钥时展示脱敏摘要并提示留空不修改
pub(super) fn secret_placeholder(locale: Locale, saved: Option<&str>, empty_hint: &str) -> String {
    match saved.map(str::trim).filter(|s| !s.is_empty()) {
        Some(secret) => format!(
            "{} {} · {}",
            locale.t("已保存", "Saved"),
            masked_secret_hint(secret),
            locale.t("留空不修改", "leave blank to keep"),
        ),
        None => empty_hint.to_string(),
    }
}

/// 掩码密钥输入框（默认隐藏，可显隐切换；不预填已持久化密钥）
#[allow(clippy::too_many_arguments)]
pub(super) fn secret_field(
    key: &'static str,
    label: &str,
    placeholder: String,
    edit: &rune::TextEdit,
    reveal: bool,
    t: &NotionTheme,
    locale: Locale,
    accessor: impl Fn(&mut AppState) -> &mut rune::TextEdit + 'static,
    toggle_reveal: impl Fn(&mut AppState) + 'static,
) -> El {
    row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            el().grow(1.0)
                .shrink()
                .min_w(0.0)
                .px(10.0)
                .py(7.0)
                .radius(radius::MD)
                .fill(t.surface_subtle)
                .border(1.0, t.border)
                .child(
                    text_input(edit, ui_ty::SIDEBAR_ITEM)
                        .key(key)
                        .label(label)
                        .placeholder(placeholder, t.ink_placeholder)
                        .color(t.ink)
                        .w_full()
                        .secure()
                        .revealed(reveal)
                        .on_edit(accessor),
                ),
        )
        .child(
            el().key(format!("{key}-reveal"))
                .h(30.0)
                .px(10.0)
                .radius(radius::SM)
                .center()
                .fill(t.surface_subtle)
                .border(1.0, t.border)
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .help(locale.t("切换显示/隐藏", "Toggle visibility"))
                .on_press(toggle_reveal)
                .child(
                    text(if reveal {
                        locale.t("隐藏", "Hide")
                    } else {
                        locale.t("显示", "Show")
                    })
                    .font(ui_ty::MICRO)
                    .color(t.ink_secondary),
                ),
        )
}

pub(super) fn effort_pill(
    key: &'static str,
    effort: ReasoningEffort,
    cur: ReasoningEffort,
    t: &NotionTheme,
    locale: Locale,
) -> El {
    let active = effort == cur;
    el().key(key)
        .grow(1.0)
        .h(28.0)
        .radius(radius::MD)
        .center()
        .fill(if active { t.ai_accent } else { t.surface_subtle })
        .border(1.0, if active { t.ai_accent } else { t.border })
        .hover(if active { t.ai_accent_hover } else { t.hover })
        .cursor(Cursor::Pointer)
        .on_press(move |st: &mut AppState| st.set_ai_reasoning_effort(effort))
        .child(
            text(effort_label(effort, locale))
                .font(ui_ty::MICRO)
                .color(if active { t.ai_on_accent } else { t.ink }),
        )
}


pub(super) fn seg_pill(
    key: &'static str,
    label: &str,
    active: bool,
    t: &NotionTheme,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    el().key(key)
        .h(26.0)
        .px(10.0)
        .radius(radius::SM)
        .center()
        .fill(if active { t.ai_accent } else { t.surface_subtle })
        .hover(if active { t.ai_accent_hover } else { t.hover })
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .child(
            text(label)
                .font(ui_ty::MICRO)
                .color(if active { t.ai_on_accent } else { t.ink_secondary }),
        )
}



pub(super) fn toggle_row(
    key: &'static str,
    label: &str,
    on: bool,
    t: &NotionTheme,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    row()
        .key(key)
        .w_full()
        .h(28.0)
        .px(4.0)
        .center_y()
        .radius(radius::SM)
        .hover(t.hover)
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .child(text(label).font(ui_ty::BTN).color(t.ink).grow(1.0))
        .child(
            el().size(32.0, 18.0)
                .radius(radius::PILL)
                .fill(if on { t.blue } else { t.border_strong })
                .child(
                    el().size(14.0, 14.0)
                        .radius(radius::PILL)
                        .fill(t.ink_inverse)
                        .absolute(if on { 16.0 } else { 2.0 }, 2.0),
                ),
        )
}


