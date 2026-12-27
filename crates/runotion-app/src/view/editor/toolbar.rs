use crate::state::AppState;
use crate::theme::{NotionTheme, radius, ui_ty};
use rune::{Cursor, El, col, el, row, text};

pub(super) fn inline_format_toolbar(s: &AppState, t: &NotionTheme) -> El {
    let fmt_btn = |key: &'static str, label: &'static str, marker: &'static str, help: &'static str| {
        el().key(key)
            .h(24.0)
            .px(7.0)
            .radius(radius::XS)
            .center()
            .fill(t.surface_subtle)
            .border(1.0, t.border)
            .hover(t.hover)
            .cursor(Cursor::Pointer)
            .help(help)
            .on_press(move |st: &mut AppState| {
                let _ = st.toggle_inline_format(marker);
            })
            .child(text(label).font(ui_ty::MICRO).color(t.ink_secondary))
    };
    row()
        .key("inline-fmt-toolbar")
        .gap(4.0)
        .center_y()
        .child(fmt_btn(
            "fmt-bold",
            "B",
            "**",
            s.locale.t("加粗 (⌘B / Ctrl+B)", "Bold (⌘B / Ctrl+B)"),
        ))
        .child(fmt_btn(
            "fmt-italic",
            "I",
            "*",
            s.locale.t("斜体 (⌘I / Ctrl+I)", "Italic (⌘I / Ctrl+I)"),
        ))
        .child(fmt_btn(
            "fmt-code",
            "</>",
            "`",
            s.locale.t("行内代码 (⌘E / Ctrl+E)", "Inline Code (⌘E / Ctrl+E)"),
        ))
        .child(fmt_btn(
            "fmt-strike",
            "S",
            "~~",
            s.locale.t("删除线 (⌘⇧S)", "Strikethrough (⌘⇧S)"),
        ))
}

pub(super) fn backlinks_panel(s: &AppState, t: &NotionTheme) -> El {
    let count = s.active_backlinks.len();
    let header_title = match s.locale {
        crate::i18n::Locale::ZhCn => format!("反向链接 · {count}"),
        crate::i18n::Locale::EnUs => format!("Backlinks · {count}"),
    };
    let mut panel = col()
        .key("page-backlinks-panel")
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(8.0)
        .radius(radius::MD)
        .fill(t.surface_subtle)
        .border(1.0, t.border)
        .child(
            row()
                .key("page-backlinks-toggle")
                .w_full()
                .gap(6.0)
                .center_y()
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| st.backlinks_open = !st.backlinks_open)
                .child(
                    text(if s.backlinks_open { "▾" } else { "▸" })
                        .font(ui_ty::MICRO)
                        .color(t.ink_muted),
                )
                .child(text(header_title).font(ui_ty::SIDEBAR_ACTIVE).color(t.ink_secondary)),
        );

    if s.backlinks_open {
        for hit in &s.active_backlinks {
            let target_id = hit.source_page_id.clone();
            panel = panel.child(
                col()
                    .key(format!("backlink-{}", hit.source_page_id))
                    .w_full()
                    .px(10.0)
                    .py(7.0)
                    .gap(2.0)
                    .radius(radius::SM)
                    .fill(t.surface)
                    .border(1.0, t.border)
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .on_press(move |st: &mut AppState| st.open_page_from_sidebar(&target_id))
                    .child(
                        text(hit.source_title.as_str())
                            .font(ui_ty::BTN)
                            .color(t.blue)
                            .truncate(),
                    )
                    .child(
                        text(hit.snippet.as_str())
                            .font(ui_ty::MICRO)
                            .color(t.ink_muted)
                            .truncate(),
                    ),
            );
        }
    }
    panel
}
