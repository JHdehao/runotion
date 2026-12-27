//! 1:1 Notion 页面工作区与编辑器子模块（正文块、图片块、菜单/内联 AI、桌面与移动端主页）

mod blocks;
mod header;
mod image;
mod menus;
mod mobile_home;
mod rich_blocks;
mod toolbar;

pub use mobile_home::home_view;

use crate::state::media::{CachedImage, find_cover_file_rel};
use crate::state::AppState;
use crate::theme::{NotionTheme, PageTypography, radius, ui_ty};
use crate::view::icons::{self, ic, sz};
use crate::viewport::LayoutMetrics;
use blocks::render_block_row;
use header::{empty_workspace_view, small_ghost_action, top_breadcrumb_bar};
use menus::{
    block_action_menu, inline_ai_bar, mobile_editor_accessory_bar, slash_menu_popover,
    wikilink_menu_popover,
};
use rune::{
    Cursor, El, FileDialogOptions, ScrollSpec, SurfaceFit, Tx, col, el, row, text, text_input,
};
use runotion_core::{Block, BlockKind, Id, PageCover, PageKind};
use std::collections::HashMap;
use toolbar::{backlinks_panel, inline_format_toolbar};

pub fn page_workspace_view(
    s: &AppState,
    t: &NotionTheme,
    m: &LayoutMetrics,
    system_dark: bool,
) -> El {
    let Some(page) = s.active_page() else {
        return empty_workspace_view(s, t, m);
    };

    let topbar = top_breadcrumb_bar(s, page, t, m);
    if page.kind == PageKind::Database {
        return crate::view::database::full_page_database_view(s, page, topbar, t, m);
    }
    let typo = PageTypography::from_style(&page.style);

    let cover_el = page.cover.as_ref().map(|cov| {
        let cover_h = if m.is_mobile() { 110.0 } else { 156.0 };
        match cov {
            PageCover::Gradient { id } | PageCover::Color { token: id } => el()
                .key("page-cover")
                .w_full()
                .h(cover_h)
                .fill(t.cover_fill(id))
                .border_sides([0.0, 0.0, 1.0, 0.0], t.border),
            PageCover::File { file_id, .. } => {
                let mut base = el()
                    .key("page-cover")
                    .w_full()
                    .h(cover_h)
                    .fill(t.cover_warm_b)
                    .border_sides([0.0, 0.0, 1.0, 0.0], t.border);
                if let Some(rel) = find_cover_file_rel(file_id)
                    && let Some(CachedImage::Loaded { pixels, .. }) = s.image_cache.get(&rel)
                {
                    base = base.pixels_fit(pixels, SurfaceFit::Fill);
                }
                base
            }
        }
    });

    let h_pad = m.content_h_pad(page.style.full_width);
    let max_w = m.content_max_w(page.style.full_width);

    // 标题上方轻动作条（Add icon / Add cover / Ask AI）
    let page_controls = row()
        .w_full()
        .gap(8.0)
        .pb(6.0)
        .center_y()
        .child(small_ghost_action(
            "btn-add-icon",
            &icons::SMILE,
            s.locale.t("换图标", "Add Icon"),
            t,
            |st| {
                let next = match st.active_page().and_then(|p| p.icon.as_deref()) {
                    None => Some("📝".to_string()),
                    Some("📝") => Some("✦".to_string()),
                    Some("✦") => Some("🚀".to_string()),
                    Some("🚀") => Some("🧠".to_string()),
                    _ => Some("📝".to_string()),
                };
                st.set_active_icon(next);
            },
        ))
        .child(small_ghost_action(
            "btn-add-cover",
            &icons::IMAGE,
            s.locale.t("换封面", "Add Cover"),
            t,
            |st| {
                let next = match st.active_page().and_then(|p| p.cover.as_ref()) {
                    None => Some(PageCover::Gradient {
                        id: "notion-warm".to_string(),
                    }),
                    Some(PageCover::Gradient { id }) if id == "notion-warm" => {
                        Some(PageCover::Gradient {
                            id: "notion-lavender".to_string(),
                        })
                    }
                    Some(PageCover::Gradient { id }) if id == "notion-lavender" => {
                        Some(PageCover::Gradient {
                            id: "notion-sky".to_string(),
                        })
                    }
                    Some(PageCover::Gradient { id }) if id == "notion-sky" => None,
                    _ => Some(PageCover::Gradient {
                        id: "notion-warm".to_string(),
                    }),
                };
                st.set_active_cover(next);
            },
        ))
        .child(
            row()
                .key("btn-upload-cover")
                .h(26.0)
                .px(8.0)
                .gap(5.0)
                .radius(radius::SM)
                .center_y()
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState, tx: &mut Tx| {
                    let opts = FileDialogOptions {
                        title: st
                            .locale
                            .t("选择页面封面图片", "Choose Cover Image")
                            .to_string(),
                        ..Default::default()
                    }
                    .filter("Images", &["png", "jpg", "jpeg", "webp"]);
                    tx.open_file(opts, |st: &mut AppState, res, _| {
                        if let Ok(Some(path)) = res {
                            st.set_active_cover_image(&path);
                        }
                    });
                })
                .child(ic(&icons::IMAGE, sz::DESK_SM, t.ink_muted))
                .child(
                    text(s.locale.t("封面图", "Cover Image"))
                        .font(ui_ty::CAPTION)
                        .color(t.ink_muted),
                ),
        )
        .child(
            row()
                .key("btn-page-ask-ai")
                .h(26.0)
                .px(9.0)
                .gap(5.0)
                .radius(radius::SM)
                .center_y()
                .fill(t.ai_soft)
                .hover(t.ai_badge_bg)
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| {
                    if let Some(first_id) = st.active_blocks.first().map(|b| b.id.clone()) {
                        st.open_inline_ai(&first_id, "总结与续写当前页");
                    }
                })
                .child(ic(&icons::SPARKLE, sz::DESK_SM, t.ai_accent))
                .child(text("Ask AI").font(ui_ty::CAPTION).color(t.ai_accent)),
        )
        .child(el().grow(1.0))
        .child(inline_format_toolbar(s, t));

    // 页面大图标 + 标题直编（桌面端左缘与正文块严格齐平：gutter = 46px；手机端去桌面杂项按钮保持纯净阅读态）
    let gutter_pl = if m.is_mobile() { 0.0 } else { 46.0 };
    let mut header_col = col().w_full().pl(gutter_pl).pt(if m.is_mobile() {
        if cover_el.is_some() { 14.0 } else { 16.0 }
    } else if cover_el.is_some() {
        22.0
    } else {
        42.0
    });
    if let Some(ic) = &page.icon {
        header_col = header_col.child(
            el().pb(8.0)
                .child(text(ic.as_str()).font(typo.title).color(t.ink)),
        );
    }
    if !m.is_mobile() {
        header_col = header_col.child(page_controls);
    }
    header_col = header_col.child(
        text_input(&s.title_edit, typo.title)
            .key("page-title-input")
            .label(s.locale.t("页面标题", "Page Title"))
            .placeholder(s.locale.t("无标题", "Untitled"), t.ink_placeholder)
            .color(t.ink)
            .w_full()
            .py(4.0)
            .on_edit(|st: &mut AppState| &mut st.title_edit)
            .on_submit(|st: &mut AppState, _tx| {
                st.flush_edits_to_store();
                if let Some(first_id) = st.active_blocks.first().map(|b| b.id.clone())
                    && let Some(e) = st.block_edits.get_mut(&first_id)
                {
                    e.focused = true;
                    st.focused_block_id = Some(first_id);
                }
            }),
    );

    // 块树正文流（跳过已被 ColumnList 双栏容器消费的子孙块；按 ID 建索引避免逐块 O(n²) 查找）
    let flat = s.visible_flat_blocks();
    let column_owned_ids = blocks::collect_column_descendant_ids(&s.active_blocks);
    let block_by_id: HashMap<&Id, &Block> = s.active_blocks.iter().map(|b| (&b.id, b)).collect();
    let mut blocks_col = col().w_full().pt(12.0).gap(2.0);
    for item in &flat {
        if column_owned_ids.contains(&item.block_id) {
            continue;
        }
        if let Some(block) = block_by_id.get(&item.block_id) {
            blocks_col = blocks_col.child(render_block_row(s, block, item, &typo, t, m));

            // 若当前块激活了 Inline AI，在块正下方嵌入 Notion 紫光内联命令条与 Diff 预览（与正文左缘齐平）
            if let Some(ai) = &s.inline_ai
                && ai.anchor_block_id == block.id
            {
                blocks_col = blocks_col.child(
                    el().w_full()
                        .pl(gutter_pl)
                        .child(inline_ai_bar(ai, t, s.locale)),
                );
            }

            // 若当前块激活了 `/` 斜杠菜单，紧贴下方渲染 Notion 分类命令浮层
            if let Some(slash) = &s.slash_menu
                && slash.block_id == block.id
            {
                blocks_col =
                    blocks_col.child(el().w_full().pl(gutter_pl).child(slash_menu_popover(s, t)));
            }

            // 若当前块激活了 `[[` 双向链接自动补全浮层
            if let Some(wiki) = &s.wikilink_menu
                && wiki.block_id == block.id
            {
                blocks_col = blocks_col
                    .child(el().w_full().pl(gutter_pl).child(wikilink_menu_popover(s, t)));
            }

            // 若当前块激活了块菜单（点 `⋮⋮`）
            if s.block_menu_id.as_ref() == Some(&block.id) {
                blocks_col = blocks_col.child(
                    el().w_full()
                        .pl(gutter_pl)
                        .child(block_action_menu(&block.id, t, s.locale)),
                );
            }
        }
    }

    // 底部点击空白区域快速追加新段落（还原 Notion 页底可点即写）
    let tail_append =
        el().key("editor-tail-tap")
            .w_full()
            .h(120.0)
            .cursor(Cursor::Text)
            .on_press(|st: &mut AppState| {
                let last_id = st.active_blocks.last().map(|b| b.id.clone());
                let last_empty = st.active_blocks.last().is_some_and(|b| {
                    b.content.is_empty() && matches!(b.kind, BlockKind::Paragraph)
                });
                if !last_empty {
                    st.insert_block_after(last_id.as_ref(), BlockKind::Paragraph, "");
                } else if let Some(lid) = last_id
                    && let Some(e) = st.block_edits.get_mut(&lid)
                {
                    e.focused = true;
                    st.focused_block_id = Some(lid);
                }
            });

    let mut center_doc = col()
        .w_full()
        .max_w(max_w)
        .px(h_pad)
        .pb(if m.is_mobile() { 96.0 } else { 80.0 })
        .child(header_col)
        .child(blocks_col);

    if !s.active_backlinks.is_empty() {
        center_doc = center_doc.child(
            el().w_full()
                .pl(gutter_pl)
                .pt(16.0)
                .child(backlinks_panel(s, t)),
        );
    }
    center_doc = center_doc.child(tail_append);

    let mut scroll_inner = col().w_full().center_y();
    if let Some(cov) = cover_el {
        scroll_inner = scroll_inner.child(cov);
    }
    scroll_inner = scroll_inner.child(center_doc);

    let scroll_area = col()
        .key("editor-scroll")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .on_drop_files(|st: &mut AppState, paths, _tx| {
            st.handle_dropped_files_on_page(paths);
        })
        .child(scroll_inner);

    let mut root = col()
        .w_full()
        .h_full()
        .fill(t.canvas)
        .child(topbar)
        .child(scroll_area);

    // 页面目录大纲卡片已提升到 root_view 浮层（与侧栏/AI 栏同坐标空间），见 view::root_view
    // 移动端软键盘上方块工具条：仅在软键盘弹起或正文/标题聚焦编辑态显现，阅读态彻底隐藏避免双层底栏割裂
    let mobile_editing = m.keyboard_inset > 0.0
        || s.title_edit.focused
        || s.block_edits.values().any(|e| e.focused);
    if m.is_mobile() && mobile_editing {
        root = root.child(mobile_editor_accessory_bar(s, t, system_dark));
    }

    root
}


pub fn toc_popover(s: &AppState, t: &NotionTheme) -> El {
    let headings: Vec<(runotion_core::Id, u8, String)> = s
        .active_blocks
        .iter()
        .filter_map(|b| match b.kind {
            BlockKind::Heading { level } => {
                let raw = b.content.plain_text();
                let trimmed = raw.trim();
                let label = if trimmed.is_empty() {
                    s.locale.t("无标题章节", "Untitled heading").to_string()
                } else {
                    trimmed.to_string()
                };
                Some((b.id.clone(), level.clamp(1, 3), label))
            }
            _ => None,
        })
        .collect();

    let mut list = col()
        .w_full()
        .max_h(320.0)
        .gap(2.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    if headings.is_empty() {
        list = list.child(
            el().w_full().py(14.0).px(6.0).child(
                text(s.locale.t(
                    "暂无标题（使用 # / ## / ### 创建目录）",
                    "No headings yet (use # / ## / ###)",
                ))
                .font(ui_ty::MICRO)
                .color(t.ink_muted)
                .wrap(),
            ),
        );
    } else {
        for (hid, level, label) in headings {
            let indent = (level.saturating_sub(1) as f32) * 12.0;
            let target_id = hid.clone();
            list = list.child(
                el().key(format!("toc-pop-{hid}"))
                    .w_full()
                    .pl(6.0 + indent)
                    .pr(6.0)
                    .py(5.0)
                    .radius(radius::XS)
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .on_press(move |st: &mut AppState| st.focus_heading_block(&target_id))
                    .child(
                        text(label)
                            .font(if level == 1 {
                                ui_ty::SIDEBAR_ACTIVE
                            } else {
                                ui_ty::CAPTION
                            })
                            .color(if level == 1 { t.ink } else { t.ink_secondary })
                            .truncate(),
                    ),
            );
        }
    }

    col()
        .key("page-toc-popover")
        .w(256.0)
        .px(10.0)
        .py(10.0)
        .gap(6.0)
        .radius(radius::LG)
        .fill(t.surface)
        .border(1.0, t.border_strong)
        .box_shadow(t.popover_shadow())
        .child(
            row()
                .w_full()
                .pb(4.0)
                .center_y()
                .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
                .child(
                    text(s.locale.t("页面目录大纲", "Page Outline"))
                        .font(ui_ty::MICRO)
                        .color(t.ink_muted)
                        .grow(1.0),
                )
                .child(
                    el().key("toc-pop-close")
                        .size(20.0, 20.0)
                        .radius(radius::XS)
                        .center()
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.toc_open = false)
                        .child(ic(&icons::CLOSE, sz::DESK_CHEVRON, t.ink_muted)),
                ),
        )
        .child(list)
}
