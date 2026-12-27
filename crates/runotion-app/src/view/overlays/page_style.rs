//! 页面样式浮层（桌面右上角弹出卡与移动端底部滑出抽屉）

use super::toggle_row;
use crate::state::AppState;
use crate::theme::{NotionTheme, radius, ui_ty};
use crate::view::icons::{self, ic, sz};
use crate::viewport::LayoutMetrics;
use rune::{Cursor, El, ScrollSpec, Tx, col, el, row, text};
use runotion_core::FontFamily;

/// 移动端 `•••` 底部滑出 Bottom Sheet（收纳换图标/换封面/Ask AI + 字体风格/小字/移入回收站）
pub fn page_style_mobile_sheet(s: &AppState, t: &NotionTheme, m: &LayoutMetrics) -> El {
    let Some(page) = s.active_page() else {
        return el();
    };
    let pid_trash = page.id.clone();
    let style = &page.style;

    let sheet_body = col()
        .key("style-sheet-scroll")
        .w_full()
        .max_h((m.height * 0.85 - 56.0).max(0.0))
        .shrink()
        .min_h(0.0)
        .px(16.0)
        .pb(12.0 + m.safe_bottom)
        .gap(14.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        // 快捷三联动作：换图标 / 换封面 / Ask AI（平时不在阅读页顶部占位）
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(
                    col()
                        .key("btn-add-icon")
                        .grow(1.0)
                        .h(62.0)
                        .center()
                        .gap(6.0)
                        .radius(radius::MD)
                        .fill(t.surface_subtle)
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| {
                            let next = match st.active_page().and_then(|p| p.icon.as_deref()) {
                                None => Some("📝".to_string()),
                                Some("📝") => Some("✦".to_string()),
                                Some("✦") => Some("🚀".to_string()),
                                Some("🚀") => Some("🧠".to_string()),
                                // 自定义/同步图标不直接清空，轮换回首个预设
                                _ => Some("📝".to_string()),
                            };
                            st.set_active_icon(next);
                        })
                        .child(ic(&icons::SMILE, sz::MOB_CARD, t.ink))
                        .child(text(s.locale.t("换图标", "Icon")).font(ui_ty::MICRO).color(t.ink_secondary)),
                )
                .child(
                    col()
                        .key("btn-add-cover")
                        .grow(1.0)
                        .h(62.0)
                        .center()
                        .gap(6.0)
                        .radius(radius::MD)
                        .fill(t.surface_subtle)
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| {
                            let next = match st.active_page().and_then(|p| p.cover.as_ref()) {
                                None => Some(runotion_core::PageCover::Gradient {
                                    id: "notion-warm".to_string(),
                                }),
                                Some(runotion_core::PageCover::Gradient { id })
                                    if id == "notion-warm" =>
                                {
                                    Some(runotion_core::PageCover::Gradient {
                                        id: "notion-lavender".to_string(),
                                    })
                                }
                                Some(runotion_core::PageCover::Gradient { id })
                                    if id == "notion-lavender" =>
                                {
                                    Some(runotion_core::PageCover::Gradient {
                                        id: "notion-sky".to_string(),
                                    })
                                }
                                Some(runotion_core::PageCover::Gradient { id })
                                    if id == "notion-sky" =>
                                {
                                    None
                                }
                                // 上传图片 / 纯色 / 自定义封面轮换回首个预设，避免误清空用户封面
                                _ => Some(runotion_core::PageCover::Gradient {
                                    id: "notion-warm".to_string(),
                                }),
                            };
                            st.set_active_cover(next);
                        })
                        .child(ic(&icons::IMAGE, sz::MOB_CARD, t.ink))
                        .child(text(s.locale.t("换封面", "Cover")).font(ui_ty::MICRO).color(t.ink_secondary)),
                )
                .child(
                    col()
                        .key("btn-page-ask-ai")
                        .grow(1.0)
                        .h(62.0)
                        .center()
                        .gap(6.0)
                        .radius(radius::MD)
                        .fill(t.ai_soft)
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| {
                            st.style_popover_open = false;
                            if let Some(first_id) = st.active_blocks.first().map(|b| b.id.clone()) {
                                st.open_inline_ai(&first_id, "总结与续写当前页");
                            }
                        })
                        .child(ic(&icons::SPARKLE, sz::MOB_CARD, t.ai_accent))
                        .child(text("Ask AI").font(ui_ty::MICRO).color(t.ai_accent)),
                ),
        )
        .child(
            text(s.locale.t("字体风格", "Typography"))
                .font(ui_ty::MICRO)
                .color(t.ink_muted),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(font_card(
                    "font-def",
                    "Ag",
                    s.locale.t("默认", "Default"),
                    style.font == FontFamily::Default,
                    t,
                    |st| st.cycle_active_font(FontFamily::Default),
                ))
                .child(font_card(
                    "font-ser",
                    "Ag",
                    s.locale.t("衬线", "Serif"),
                    style.font == FontFamily::Serif,
                    t,
                    |st| st.cycle_active_font(FontFamily::Serif),
                ))
                .child(font_card(
                    "font-mono",
                    "Ag",
                    s.locale.t("等宽", "Mono"),
                    style.font == FontFamily::Mono,
                    t,
                    |st| st.cycle_active_font(FontFamily::Mono),
                )),
        )
        .child(toggle_row(
            "opt-small-text",
            s.locale.t("小号字", "Small Text"),
            style.small_text,
            t,
            |st| st.update_active_style(|p| p.small_text = !p.small_text),
        ))
        .child(el().w_full().h(1.0).fill(t.divider))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(
                    col()
                        .key("mob-opt-copy-md")
                        .grow(1.0)
                        .h(52.0)
                        .center()
                        .gap(4.0)
                        .radius(radius::MD)
                        .fill(t.surface_subtle)
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState, tx: &mut Tx| {
                            st.style_popover_open = false;
                            match st.active_page_markdown() {
                                Ok(md) => {
                                    tx.copy(md);
                                    st.status_toast = Some(
                                        st.locale
                                            .t("已复制当前页 Markdown", "Copied page Markdown")
                                            .to_string(),
                                    );
                                }
                                Err(e) => st.status_toast = Some(e),
                            }
                        })
                        .child(text("⧉").font(ui_ty::SIDEBAR_ITEM).color(t.ink))
                        .child(text(s.locale.t("复制 MD", "Copy MD")).font(ui_ty::MICRO).color(t.ink_secondary)),
                )
                .child(
                    col()
                        .key("mob-opt-export-md")
                        .grow(1.0)
                        .h(52.0)
                        .center()
                        .gap(4.0)
                        .radius(radius::MD)
                        .fill(t.surface_subtle)
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| {
                            st.style_popover_open = false;
                            if let Err(e) = st.export_active_page_markdown(None) {
                                st.status_toast = Some(e);
                            }
                        })
                        .child(text("↓").font(ui_ty::SIDEBAR_ITEM).color(t.ink))
                        .child(text(s.locale.t("导出 .md", "Export .md")).font(ui_ty::MICRO).color(t.ink_secondary)),
                )
                .child(
                    col()
                        .key("mob-opt-history")
                        .grow(1.0)
                        .h(52.0)
                        .center()
                        .gap(4.0)
                        .radius(radius::MD)
                        .fill(t.surface_subtle)
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.open_history_panel())
                        .child(text("↺").font(ui_ty::SIDEBAR_ITEM).color(t.ink))
                        .child(text(s.locale.t("版本历史", "History")).font(ui_ty::MICRO).color(t.ink_secondary)),
                ),
        )
        .child(el().w_full().h(1.0).fill(t.divider))
        .child(
            row()
                .key("opt-trash-page")
                .w_full()
                .h(44.0)
                .px(10.0)
                .gap(10.0)
                .center_y()
                .radius(radius::MD)
                .hover(t.danger_soft)
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut AppState| {
                    st.style_popover_open = false;
                    st.trash_page(&pid_trash);
                })
                .child(ic(&icons::TRASH, sz::MOB_ITEM, t.danger))
                .child(
                    text(s.locale.t("移入回收站", "Move to Trash"))
                        .font(ui_ty::SIDEBAR_ITEM)
                        .color(t.danger),
                ),
        );

    // Bottom Sheet 高度上限 85% 视口，主体可滚动，短屏/横屏/软键盘下拖动手柄与操作区仍可触达
    let sheet = col()
        .key("style-popover")
        .w_full()
        .max_h(m.height * 0.85)
        .radius(radius::XL)
        .fill(t.surface)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.border)
        .on_press(|_: &mut AppState| {})
        .child(
            row()
                .w_full()
                .px(16.0)
                .pt(10.0)
                .pb(4.0)
                .center()
                .child(el().size(36.0, 4.0).radius(radius::PILL).fill(t.border_strong)),
        )
        .child(sheet_body);

    col()
        .key("style-sheet-backdrop")
        .w_full()
        .h_full()
        .fill(t.backdrop)
        .on_press(|st: &mut AppState| st.style_popover_open = false)
        .child(el().grow(1.0))
        .child(sheet)
}


/// 右上角 `•••` 页面样式面板（Default / Serif / Mono、小字、全宽、删除）
pub fn page_style_popover(s: &AppState, t: &NotionTheme) -> El {
    let Some(page) = s.active_page() else {
        return el();
    };
    let pid_trash = page.id.clone();
    let style = &page.style;

    col()
        .key("style-popover")
        .w(244.0)
        .px(12.0)
        .py(12.0)
        .gap(10.0)
        .radius(radius::LG)
        .fill(t.surface)
        .border(1.0, t.border_strong)
        .box_shadow(t.popover_shadow())
        .child(
            text(s.locale.t("字体风格", "Typography"))
                .font(ui_ty::MICRO)
                .color(t.ink_muted),
        )
        .child(
            row()
                .w_full()
                .gap(6.0)
                .child(font_card(
                    "font-def",
                    "Ag",
                    s.locale.t("默认", "Default"),
                    style.font == FontFamily::Default,
                    t,
                    |st| st.cycle_active_font(FontFamily::Default),
                ))
                .child(font_card(
                    "font-ser",
                    "Ag",
                    s.locale.t("衬线", "Serif"),
                    style.font == FontFamily::Serif,
                    t,
                    |st| st.cycle_active_font(FontFamily::Serif),
                ))
                .child(font_card(
                    "font-mono",
                    "Ag",
                    s.locale.t("等宽", "Mono"),
                    style.font == FontFamily::Mono,
                    t,
                    |st| st.cycle_active_font(FontFamily::Mono),
                )),
        )
        .child(el().w_full().h(1.0).fill(t.divider))
        .child(toggle_row(
            "opt-small-text",
            s.locale.t("小号字", "Small Text"),
            style.small_text,
            t,
            |st| {
                st.update_active_style(|p| p.small_text = !p.small_text);
            },
        ))
        .child(toggle_row(
            "opt-full-width",
            s.locale.t("全宽页面", "Full Width"),
            style.full_width,
            t,
            |st| {
                st.update_active_style(|p| p.full_width = !p.full_width);
            },
        ))
        .child(el().w_full().h(1.0).fill(t.divider))
        .child(
            row()
                .key("opt-copy-page-md")
                .w_full()
                .h(30.0)
                .px(8.0)
                .gap(8.0)
                .center_y()
                .radius(radius::SM)
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState, tx: &mut Tx| {
                    st.style_popover_open = false;
                    match st.active_page_markdown() {
                        Ok(md) => {
                            tx.copy(md);
                            st.status_toast = Some(
                                st.locale
                                    .t("已复制当前页 Markdown", "Copied page Markdown")
                                    .to_string(),
                            );
                        }
                        Err(e) => st.status_toast = Some(e),
                    }
                })
                .child(text("⧉").font(ui_ty::CAPTION).color(t.ink_secondary))
                .child(
                    text(s.locale.t("复制为 Markdown", "Copy as Markdown"))
                        .font(ui_ty::BTN)
                        .color(t.ink),
                ),
        )
        .child(
            row()
                .key("opt-export-page-md")
                .w_full()
                .h(30.0)
                .px(8.0)
                .gap(8.0)
                .center_y()
                .radius(radius::SM)
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| {
                    st.style_popover_open = false;
                    if let Err(e) = st.export_active_page_markdown(None) {
                        st.status_toast = Some(e);
                    }
                })
                .child(text("↓").font(ui_ty::CAPTION).color(t.ink_secondary))
                .child(
                    text(s.locale.t("导出单页 .md", "Export Page (.md)"))
                        .font(ui_ty::BTN)
                        .color(t.ink),
                ),
        )
        .child(
            row()
                .key("opt-open-history")
                .w_full()
                .h(30.0)
                .px(8.0)
                .gap(8.0)
                .center_y()
                .radius(radius::SM)
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| st.open_history_panel())
                .child(text("↺").font(ui_ty::CAPTION).color(t.ink_secondary))
                .child(
                    text(s.locale.t("版本历史回滚", "Version History"))
                        .font(ui_ty::BTN)
                        .color(t.ink),
                ),
        )
        .child(el().w_full().h(1.0).fill(t.divider))
        .child(
            row()
                .key("opt-trash-page")
                .w_full()
                .h(30.0)
                .px(8.0)
                .gap(8.0)
                .center_y()
                .radius(radius::SM)
                .hover(t.danger_soft)
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut AppState| {
                    st.style_popover_open = false;
                    st.trash_page(&pid_trash);
                })
                .child(text("🗑").font(ui_ty::CAPTION).color(t.danger))
                .child(
                    text(s.locale.t("移入回收站", "Move to Trash"))
                        .font(ui_ty::BTN)
                        .color(t.danger),
                ),
        )
}


fn font_card(
    key: &'static str,
    sample: &str,
    label: &str,
    active: bool,
    t: &NotionTheme,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    col()
        .key(key)
        .grow(1.0)
        .py(8.0)
        .center()
        .gap(2.0)
        .radius(radius::MD)
        .fill(if active {
            t.blue_soft
        } else {
            t.surface_subtle
        })
        .border(1.0, if active { t.blue } else { t.border })
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .child(
            text(sample)
                .font(ui_ty::WORKSPACE)
                .color(if active { t.blue } else { t.ink }),
        )
        .child(text(label).font(ui_ty::MICRO).color(t.ink_secondary))
}


