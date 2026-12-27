//! 页面样式浮层（桌面/移动端）、页面右键菜单与侧边预览浮层

use super::toggle_row;
use crate::state::{AppState, PageMenuState, PagePeekState, TabTarget};
use crate::theme::{NotionTheme, radius, ui_ty};
use crate::view::icons::{self, ic, sz};
use crate::viewport::LayoutMetrics;
use rune::{Cursor, Drag, El, Phase, ScrollSpec, Tx, col, el, row, text, text_input};
use runotion_core::{FontFamily, Id};

/// 移动端 `•••` 底部滑出 Bottom Sheet（收纳换图标/换封面/Ask AI + 字体风格/小字/移入回收站）
pub fn page_style_mobile_sheet(s: &AppState, t: &NotionTheme, m: &LayoutMetrics) -> El {
    let Some(page) = s.active_page() else {
        return el();
    };
    let pid_trash = page.id.clone();
    let style = &page.style;

    let sheet = col()
        .key("style-popover")
        .w_full()
        .px(16.0)
        .pt(10.0)
        .pb(18.0 + m.safe_bottom)
        .gap(14.0)
        .radius(radius::XL)
        .fill(t.surface)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.border)
        .on_press(|_: &mut AppState| {})
        // iOS Bottom Sheet 顶部拖动手柄
        .child(
            row()
                .w_full()
                .center()
                .pb(2.0)
                .child(el().size(36.0, 4.0).radius(radius::PILL).fill(t.border_strong)),
        )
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
                                _ => None,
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
                                _ => None,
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


/// 侧边栏页面 `•••` 完整操作菜单（1:1 对标 Notion 页面菜单：最爱 / 从最近移除 / 离线查看 / 拷贝链接 / 副本 / 重命名 / 移动到 / 垃圾箱 / Wiki / 新标签 / 新窗口 / 侧边预览）
pub fn page_context_menu_overlay(
    s: &AppState,
    menu: &PageMenuState,
    t: &NotionTheme,
    m: &LayoutMetrics,
) -> El {
    let page = s.pages.iter().find(|p| p.id == menu.page_id);
    let is_fav = page.is_some_and(|p| p.is_favorite);
    let in_recent = menu.from_recent || s.recent_page_ids.contains(&menu.page_id);
    let offline_on = s.offline_pinned_pages.contains(&menu.page_id);
    let is_wiki = s.wiki_pages.contains(&menu.page_id);

    let pid_fav = menu.page_id.clone();
    let pid_rec = menu.page_id.clone();
    let pid_off = menu.page_id.clone();
    let pid_copy = menu.page_id.clone();
    let pid_dup = menu.page_id.clone();
    let pid_dup_priv = menu.page_id.clone();
    let pid_trash = menu.page_id.clone();
    let pid_wiki = menu.page_id.clone();
    let pid_tab = menu.page_id.clone();
    let pid_win = menu.page_id.clone();
    let pid_peek = menu.page_id.clone();

    let mut items = col()
        .w_full()
        .px(6.0)
        .py(6.0)
        .gap(2.0)
        .child(
            el().px(8.0)
                .pt(2.0)
                .pb(4.0)
                .child(
                    text(s.locale.t("页面", "Page"))
                        .font(ui_ty::MICRO)
                        .color(t.ink_muted),
                ),
        )
        .child(ctx_menu_row(
            "pm-fav",
            if is_fav { "★" } else { "☆" },
            if is_fav {
                s.locale.t("移出最爱", "Remove from Favorites")
            } else {
                s.locale.t("添加到最爱", "Add to Favorites")
            },
            None,
            false,
            t,
            move |st: &mut AppState| {
                st.toggle_favorite_page(&pid_fav);
                st.close_page_menu();
            },
        ));

    if in_recent {
        items = items.child(ctx_menu_row(
            "pm-remove-recent",
            "⊘",
            s.locale.t("从“最近”中移除", "Remove from Recent"),
            None,
            false,
            t,
            move |st: &mut AppState| st.remove_from_recent(&pid_rec),
        ));
    }

    // 支持离线查看（带胶囊开关）
    items = items
        .child(
            row()
                .key("pm-offline")
                .w_full()
                .h(30.0)
                .px(8.0)
                .gap(8.0)
                .center_y()
                .radius(radius::SM)
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut AppState| st.toggle_offline_pin(&pid_off))
                .child(
                    el().w(16.0)
                        .center()
                        .child(text("↓").font(ui_ty::CAPTION).color(t.ink_secondary)),
                )
                .child(
                    text(s.locale.t("支持离线查看", "Available Offline"))
                        .font(ui_ty::BTN)
                        .color(t.ink)
                        .grow(1.0),
                )
                .child(
                    row()
                        .w(30.0)
                        .h(17.0)
                        .px(2.0)
                        .radius(radius::PILL)
                        .center_y()
                        .fill(if offline_on {
                            t.ai_accent
                        } else {
                            t.border_strong
                        })
                        .child(if offline_on { el().grow(1.0) } else { el() })
                        .child(
                            el().size(13.0, 13.0)
                                .radius(radius::PILL)
                                .fill(t.ai_on_accent),
                        )
                        .child(if offline_on { el() } else { el().grow(1.0) }),
                ),
        )
        .child(el().w_full().h(1.0).my(3.0).fill(t.divider))
        .child(
            row()
                .key("pm-copy-link")
                .w_full()
                .h(30.0)
                .px(8.0)
                .gap(8.0)
                .center_y()
                .radius(radius::SM)
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut AppState, tx: &mut Tx| {
                    tx.copy(format!("runotion://page/{}", pid_copy.as_str()));
                    st.status_toast = Some(
                        st.locale
                            .t("已拷贝页面链接", "Page link copied")
                            .to_string(),
                    );
                    st.close_page_menu();
                })
                .child(
                    el().w(16.0)
                        .center()
                        .child(text("⎋").font(ui_ty::CAPTION).color(t.ink_secondary)),
                )
                .child(
                    text(s.locale.t("拷贝链接", "Copy Link"))
                        .font(ui_ty::BTN)
                        .color(t.ink)
                        .grow(1.0),
                ),
        )
        .child(ctx_menu_row(
            "pm-duplicate",
            "❐",
            s.locale.t("创建副本", "Duplicate"),
            if m.is_mobile() { None } else { Some("Ctrl+D") },
            false,
            t,
            move |st: &mut AppState| st.duplicate_page(&pid_dup, false),
        ))
        .child(ctx_menu_row(
            "pm-dup-private",
            "▤",
            s.locale.t("保存副本到私人", "Save Copy to Private"),
            None,
            false,
            t,
            move |st: &mut AppState| st.duplicate_page(&pid_dup_priv, true),
        ))
        .child(ctx_menu_row(
            "pm-rename",
            "✎",
            s.locale.t("重命名", "Rename"),
            if m.is_mobile() { None } else { Some("Ctrl+⇧+R") },
            false,
            t,
            |st: &mut AppState| st.start_page_menu_rename(),
        ));

    if menu.renaming {
        items = items.child(
            row()
                .key("pm-rename-box")
                .w_full()
                .px(6.0)
                .py(4.0)
                .gap(6.0)
                .center_y()
                .child(
                    el().grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .px(8.0)
                        .py(5.0)
                        .radius(radius::SM)
                        .fill(t.surface_subtle)
                        .border(1.0, t.border_strong)
                        .child(
                            text_input(&menu.rename_edit, ui_ty::CAPTION)
                                .key("pm-rename-input")
                                .label(s.locale.t("重命名页面", "Rename Page"))
                                .placeholder(
                                    s.locale.t("输入新标题", "Enter a new title"),
                                    t.ink_placeholder,
                                )
                                .color(t.ink)
                                .w_full()
                                .on_edit_opt(|st: &mut AppState| {
                                    st.page_menu.as_mut().map(|m| &mut m.rename_edit)
                                })
                                .on_submit(|st: &mut AppState, _tx| st.commit_page_menu_rename()),
                        ),
                )
                .child(
                    el().key("pm-rename-ok")
                        .h(26.0)
                        .px(9.0)
                        .radius(radius::SM)
                        .center()
                        .fill(t.ai_accent)
                        .hover(t.ai_accent_hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.commit_page_menu_rename())
                        .child(
                            text(s.locale.t("确定", "Confirm"))
                                .font(ui_ty::MICRO)
                                .color(t.ai_on_accent),
                        ),
                ),
        );
    }

    items = items.child(ctx_menu_row(
        "pm-move",
        "→",
        s.locale.t("移动到", "Move To"),
        if m.is_mobile() { None } else { Some("Ctrl+⇧+P") },
        false,
        t,
        |st: &mut AppState| {
            if let Some(m) = &mut st.page_menu {
                m.moving = !m.moving;
                m.renaming = false;
            }
        },
    ));

    if menu.moving {
        let pid_root = menu.page_id.clone();
        let mut targets = col()
            .key("pm-move-list")
            .w_full()
            .max_h(150.0)
            .px(6.0)
            .py(4.0)
            .gap(2.0)
            .radius(radius::SM)
            .fill(t.surface_subtle)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(
                row()
                    .key("pm-move-root")
                    .w_full()
                    .h(26.0)
                    .px(8.0)
                    .center_y()
                    .radius(radius::XS)
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .on_press(move |st: &mut AppState| st.move_page_to_parent(&pid_root, None))
                    .child(
                        text(s.locale.t("私人空间根目录", "Private Root"))
                            .font(ui_ty::CAPTION)
                            .color(t.ink),
                    ),
            );

        for candidate in &s.pages {
            if s.is_self_or_descendant(&menu.page_id, &candidate.id) {
                continue;
            }
            let pid_src = menu.page_id.clone();
            let pid_dst = candidate.id.clone();
            let label = if candidate.title.is_empty() {
                s.locale.t("无标题", "Untitled")
            } else {
                candidate.title.as_str()
            };
            targets = targets.child(
                row()
                    .key(format!("pm-move-to-{}", candidate.id))
                    .w_full()
                    .h(26.0)
                    .px(8.0)
                    .gap(6.0)
                    .center_y()
                    .radius(radius::XS)
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .on_press(move |st: &mut AppState| {
                        st.move_page_to_parent(&pid_src, Some(&pid_dst));
                    })
                    .child(ic(&icons::FILE_TEXT, sz::DESK_SM, t.ink_muted))
                    .child(text(label).font(ui_ty::CAPTION).color(t.ink).truncate()),
            );
        }
        items = items.child(targets);
    }

    items = items
        .child(ctx_menu_row(
            "pm-trash",
            "⊘",
            s.locale.t("移至垃圾箱", "Move to Trash"),
            None,
            true,
            t,
            move |st: &mut AppState| {
                st.trash_page(&pid_trash);
                st.close_page_menu();
            },
        ))
        .child(el().w_full().h(1.0).my(3.0).fill(t.divider))
        .child(ctx_menu_row(
            "pm-wiki",
            "⇄",
            if is_wiki {
                s.locale.t("转为普通页面", "Convert to Page")
            } else {
                s.locale.t("转换为 Wiki 百科", "Convert to Wiki")
            },
            None,
            false,
            t,
            move |st: &mut AppState| st.toggle_wiki_page(&pid_wiki),
        ));

    if !m.is_mobile() {
        items = items
            .child(el().w_full().h(1.0).my(3.0).fill(t.divider))
            .child(ctx_menu_row(
                "pm-open-tab",
                "↗",
                s.locale.t("在新标签中打开", "Open in New Tab"),
                Some("Ctrl+⇧+↵"),
                false,
                t,
                move |st: &mut AppState| {
                    st.open_in_new_tab(TabTarget::Page(pid_tab.clone()));
                    st.close_page_menu();
                },
            ))
            .child(ctx_menu_row(
                "pm-open-window",
                "▢",
                s.locale.t("在新窗口中打开", "Open in New Window"),
                None,
                false,
                t,
                move |st: &mut AppState| st.open_page_in_new_window(&pid_win),
            ))
            .child(ctx_menu_row(
                "pm-open-peek",
                "◫",
                s.locale.t("在侧边预览中打开", "Open in Side Peek"),
                Some("Alt+Click"),
                false,
                t,
                move |st: &mut AppState| st.open_page_side_peek(&pid_peek),
            ));
    }

    if m.is_mobile() {
        let sheet_h = (m.height * 0.56).clamp(340.0, 480.0);
        return col()
            .key("page-menu-backdrop")
            .w_full()
            .h_full()
            .fill(t.backdrop)
            .on_press(|st: &mut AppState| st.close_page_menu())
            .child(el().grow(1.0))
            .child(
                col()
                    .key("page-context-menu")
                    .w_full()
                    .h(sheet_h)
                    .pt(10.0)
                    .pb(m.safe_bottom + 8.0)
                    .radius(radius::XL)
                    .fill(t.surface)
                    .border_sides([1.0, 0.0, 0.0, 0.0], t.border)
                    .on_press(|_: &mut AppState| {})
                    .child(
                        row()
                            .w_full()
                            .center()
                            .pb(6.0)
                            .child(el().size(36.0, 4.0).radius(radius::PILL).fill(t.border_strong)),
                    )
                    .child(
                        col()
                            .key("page-menu-scroll")
                            .w_full()
                            .grow(1.0)
                            .shrink()
                            .min_h(0.0)
                            .px(10.0)
                            .scroll(ScrollSpec {
                                stick_bottom: false,
                            })
                            .child(items),
                    ),
            );
    }

    let card_w = 268.0;
    let card = col()
        .key("page-context-menu")
        .w(card_w)
        .max_h(560.0)
        .radius(radius::LG)
        .fill(t.surface)
        .border(1.0, t.border_strong)
        .box_shadow(t.popover_shadow())
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(items);

    let left_offset = if s.sidebar_open {
        (s.sidebar_width - 12.0).max(16.0)
    } else {
        16.0
    };
    let top_offset = 84.0;

    el().key("page-menu-backdrop")
        .w_full()
        .h_full()
        .on_press(|st: &mut AppState| st.close_page_menu())
        .child(
            el().absolute(left_offset, top_offset)
                .on_press(|_: &mut AppState| {})
                .child(card),
        )
}


fn ctx_menu_row(
    key: &'static str,
    icon: &str,
    label: &str,
    shortcut: Option<&str>,
    danger: bool,
    t: &NotionTheme,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    let fg = if danger { t.danger } else { t.ink };
    let mut r = row()
        .key(key)
        .w_full()
        .h(30.0)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(radius::SM)
        .hover(if danger { t.danger_soft } else { t.hover })
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .child(
            el().w(16.0).center().child(
                text(icon)
                    .font(ui_ty::CAPTION)
                    .color(if danger { t.danger } else { t.ink_secondary }),
            ),
        )
        .child(text(label).font(ui_ty::BTN).color(fg).grow(1.0));
    if let Some(sc) = shortcut {
        r = r.child(text(sc).font(ui_ty::MICRO).color(t.ink_muted));
    }
    r
}


/// 任意页面右侧侧边预览抽屉（对应菜单「在侧边预览中打开」）
pub fn page_peek_overlay(s: &AppState, peek: &PagePeekState, t: &NotionTheme) -> El {
    let pid_full = peek.page_id.clone();
    let mut body = col()
        .w_full()
        .px(24.0)
        .py(18.0)
        .gap(10.0)
        .child(
            text_input(&peek.title_edit, ui_ty::AI_HERO)
                .key("page-peek-title")
                .label(s.locale.t("侧边预览标题", "Side Peek Title"))
                .placeholder(s.locale.t("无标题", "Untitled"), t.ink_placeholder)
                .color(t.ink)
                .w_full()
                .on_edit_opt(|st: &mut AppState| st.page_peek.as_mut().map(|p| &mut p.title_edit)),
        );

    for b in &peek.blocks {
        if let Some(ed) = peek.block_edits.get(&b.id) {
            let bid: Id = b.id.clone();
            body = body.child(
                text_input(ed, ui_ty::MD_BODY)
                    .key(format!("page-peek-blk-{}", b.id))
                    .label(s.locale.t("正文块", "Block"))
                    .placeholder(s.locale.t("输入内容…", "Type something…"), t.ink_placeholder)
                    .color(t.ink)
                    .w_full()
                    .py(2.0)
                    .on_edit_opt(move |st: &mut AppState| {
                        st.page_peek.as_mut().and_then(|p| p.block_edits.get_mut(&bid))
                    }),
            );
        }
    }

    let drawer = col()
        .key("page-peek-panel")
        .w(s.page_peek_width)
        .max_w(780.0)
        .h_full()
        .fill(t.canvas)
        .border_sides([0.0, 0.0, 0.0, 1.0], t.border_strong)
        .box_shadow(t.popover_shadow())
        .child(
            row()
                .w_full()
                .h(44.0)
                .px(14.0)
                .gap(8.0)
                .center_y()
                .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
                .child(
                    el().key("page-peek-open-full")
                        .h(26.0)
                        .px(8.0)
                        .radius(radius::SM)
                        .center()
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(move |st: &mut AppState| {
                            st.close_page_peek();
                            st.select_page(&pid_full);
                        })
                        .child(
                            text(s.locale.t("⤢ 全页打开", "⤢ Open Full Page"))
                                .font(ui_ty::MICRO)
                                .color(t.ink_secondary),
                        ),
                )
                .child(el().grow(1.0))
                .child(
                    el().key("page-peek-close")
                        .size(26.0, 26.0)
                        .radius(radius::SM)
                        .center()
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.close_page_peek())
                        .child(ic(&icons::CLOSE, sz::DESK_ITEM, t.ink_muted)),
                ),
        )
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
        );

    row()
        .key("page-peek-backdrop")
        .w_full()
        .h_full()
        .fill(t.backdrop)
        .on_press(|st: &mut AppState| st.close_page_peek())
        .child(el().grow(1.0))
        .child(
            crate::view::resize_divider(
                "resize-page-peek",
                t,
                |st: &mut AppState, d: &mut Drag, _tx| match d.phase {
                    Phase::Down => {
                        d.data = st.page_peek_width;
                        st.resizing_panel = true;
                    }
                    Phase::Move => {
                        st.page_peek_width = (d.data - d.dx).clamp(360.0, 780.0);
                    }
                    Phase::Up => {
                        st.resizing_panel = false;
                        st.page_peek_width = (d.data - d.dx).clamp(360.0, 780.0);
                        st.persist_panel_widths();
                    }
                },
            )
            .on_press(|_: &mut AppState| {}),
        )
        .child(
            el().h_full()
                .on_press(|_: &mut AppState| {})
                .child(drawer),
        )
}


