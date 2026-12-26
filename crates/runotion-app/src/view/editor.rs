//! 1:1 Notion 页面工作区 + 高质量逐块编辑器（含桌面手柄、`/` 斜杠菜单、Inline AI 紫光 Diff、移动端键盘工具条）

use crate::i18n::Locale;
use crate::state::drag_reorder::BlockDragPayload;
use crate::state::{AiPanelMode, AppState, NavView};
use crate::theme::{NotionTheme, PageTypography, radius, ui_ty};
use crate::view::icons::{self, ic, sz};
use crate::viewport::LayoutMetrics;
use rune::{Cursor, El, Icon, ScrollSpec, col, el, row, text, text_input};
use runotion_core::editor_ops::{DropPlacement, FlatBlockItem};
use runotion_core::{Block, BlockKind, Id, Page, PageCover, PageKind};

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
        let fill = match cov {
            PageCover::Gradient { id } | PageCover::Color { token: id } => t.cover_fill(id),
            PageCover::File { .. } => t.cover_warm_b,
        };
        el().key("page-cover")
            .w_full()
            .h(if m.is_mobile() { 110.0 } else { 156.0 })
            .fill(fill)
            .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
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
                    _ => None,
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
                    _ => None,
                };
                st.set_active_cover(next);
            },
        ))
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
        );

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

    // 块树正文流
    let flat = s.visible_flat_blocks();
    let mut blocks_col = col().w_full().pt(12.0).gap(2.0);
    for item in &flat {
        if let Some(block) = s.active_blocks.iter().find(|b| b.id == item.block_id) {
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

            // 若当前块激活了块菜单（点 `⋮⋮`）
            if s.block_menu_id.as_ref() == Some(&block.id) {
                blocks_col = blocks_col.child(
                    el().w_full()
                        .pl(gutter_pl)
                        .child(block_action_menu(&block.id, t)),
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

    let center_doc = col()
        .w_full()
        .max_w(max_w)
        .px(h_pad)
        .pb(if m.is_mobile() { 96.0 } else { 80.0 })
        .child(header_col)
        .child(blocks_col)
        .child(tail_append);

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

    // 移动端软键盘上方块工具条：仅在软键盘弹起或正文/标题聚焦编辑态显现，阅读态彻底隐藏避免双层底栏割裂
    let mobile_editing = m.keyboard_inset > 0.0
        || s.title_edit.focused
        || s.block_edits.values().any(|e| e.focused);
    if m.is_mobile() && mobile_editing {
        root = root.child(mobile_editor_accessory_bar(s, t, system_dark));
    }

    root
}

fn top_breadcrumb_bar(s: &AppState, page: &Page, t: &NotionTheme, m: &LayoutMetrics) -> El {
    let mut left = row().center_y().gap(6.0).grow(1.0).shrink().min_w(0.0);

    if m.is_mobile() {
        // Notion iOS 详情页顶栏：左上角标准 iOS 返回箭头返回工作区主页，不弹桌面窄抽屉
        left = left
            .child(
                el().key("top-open-sb")
                    .size(38.0, 38.0)
                    .radius(radius::SM)
                    .center()
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .help(s.locale.t("返回主页", "Back to Home"))
                    .on_press(|st: &mut AppState| {
                        st.style_popover_open = false;
                        st.navigate_to_view(NavView::Home);
                    })
                    .child(ic(&icons::CHEVRON_LEFT, 24.0, t.ink)),
            )
            .child(
                text(if page.title.is_empty() {
                    s.locale.t("无标题", "Untitled")
                } else {
                    page.title.as_str()
                })
                .font(ui_ty::SIDEBAR_ACTIVE)
                .color(t.ink)
                .truncate()
                .grow(1.0)
                .shrink(),
            );
    } else {
        if !s.sidebar_open {
            left = left.child(
                el().key("top-open-sb")
                    .size(28.0, 28.0)
                    .radius(radius::SM)
                    .center()
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .help("展开侧栏")
                    .on_press(|st: &mut AppState| {
                        st.sidebar_open = true;
                    })
                    .child(crate::view::sidebar_toggle_icon(t.ink_secondary)),
            );
        }

        // 渲染面包屑链（最多溯源 4 级防溢出）
        let mut chain: Vec<&Page> = vec![page];
        let mut cur_parent = page.parent_id.as_ref();
        let mut guard = 0;
        while let Some(pid) = cur_parent
            && guard < 4
        {
            if let Some(p) = s.pages.iter().find(|x| &x.id == pid) {
                chain.push(p);
                cur_parent = p.parent_id.as_ref();
            } else {
                break;
            }
            guard += 1;
        }
        chain.reverse();

        for (idx, p) in chain.iter().enumerate() {
            if idx > 0 {
                left = left.child(text("/").font(ui_ty::BREADCRUMB).color(t.ink_muted));
            }
            let pid = p.id.clone();
            let label = format!(
                "{}{}",
                p.icon
                    .as_deref()
                    .map(|i| format!("{i} "))
                    .unwrap_or_default(),
                if p.title.is_empty() {
                    s.locale.t("无标题", "Untitled")
                } else {
                    p.title.as_str()
                }
            );
            left = left.child(
                el().key(format!("bc-{}", p.id))
                    .px(6.0)
                    .py(3.0)
                    .radius(radius::SM)
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .on_press(move |st: &mut AppState| st.select_page(&pid))
                    .child(
                        text(label)
                            .font(ui_ty::BREADCRUMB)
                            .color(if idx + 1 == chain.len() {
                                t.ink
                            } else {
                                t.ink_secondary
                            })
                            .truncate(),
                    ),
            );
        }
    }

    let mut right = row().center_y().gap(4.0).shrink();
    if let Some(toast) = &s.status_toast
        && !m.is_mobile()
    {
        right = right.child(
            el().px(8.0)
                .py(3.0)
                .radius(radius::SM)
                .fill(t.surface_subtle)
                .child(
                    text(toast.as_str())
                        .font(ui_ty::MICRO)
                        .color(t.ink_secondary),
                ),
        );
    }

    let top_btn_sz = if m.is_mobile() { 38.0 } else { 30.0 };
    let top_ic_sz = if m.is_mobile() {
        sz::MOB_NAV
    } else {
        sz::DESK_ACTION
    };
    right = right.child(
        el().key("top-fav")
            .size(top_btn_sz, top_btn_sz)
            .radius(radius::SM)
            .center()
            .hover(t.hover)
            .cursor(Cursor::Pointer)
            .help("收藏此页")
            .on_press(|st: &mut AppState| st.toggle_favorite_active())
            .child(ic(
                if page.is_favorite {
                    &icons::STAR_FILLED
                } else {
                    &icons::STAR
                },
                top_ic_sz,
                if page.is_favorite {
                    t.star_gold
                } else {
                    t.ink_muted
                },
            )),
    );
    if !m.is_mobile() {
        right = right.child(
            row()
                .key("top-ai-toggle")
                .h(30.0)
                .px(10.0)
                .gap(5.0)
                .radius(radius::SM)
                .center_y()
                .fill(if s.ai_mode == AiPanelMode::SidePanel {
                    t.ai_soft
                } else {
                    rune::Color::TRANSPARENT
                })
                .hover(t.ai_soft)
                .cursor(Cursor::Pointer)
                .help("打开/关闭 Runotion AI 侧栏 (⌘J)")
                .on_press(|st: &mut AppState| {
                    st.ai_mode = if st.ai_mode == AiPanelMode::SidePanel {
                        AiPanelMode::Closed
                    } else {
                        AiPanelMode::SidePanel
                    };
                })
                .child(ic(&icons::SPARKLE, sz::DESK_SM, t.ai_accent))
                .child(text("AI").font(ui_ty::BTN).color(t.ai_accent)),
        );
    }
    right = right.child(
        el().key("top-more")
            .size(top_btn_sz, top_btn_sz)
            .radius(radius::SM)
            .center()
            .fill(if s.style_popover_open {
                t.active
            } else {
                rune::Color::TRANSPARENT
            })
            .hover(t.hover)
            .cursor(Cursor::Pointer)
            .help("页面样式与更多操作")
            .on_press(|st: &mut AppState| st.style_popover_open = !st.style_popover_open)
            .child(ic(&icons::MORE_HORIZONTAL, top_ic_sz, t.ink_secondary)),
    );

    row()
        .w_full()
        .h(if m.is_mobile() { 48.0 } else { 44.0 })
        .px(12.0)
        .center_y()
        .gap(8.0)
        .fill(t.canvas)
        .child(left)
        .child(right)
}

fn render_block_row(
    s: &AppState,
    block: &Block,
    item: &FlatBlockItem,
    typo: &PageTypography,
    t: &NotionTheme,
    m: &LayoutMetrics,
) -> El {
    let bid_add = block.id.clone();
    let bid_menu = block.id.clone();
    let bid_hover = block.id.clone();
    let bid_drag = block.id.clone();
    let bid_drag_start = block.id.clone();
    let bid_accept = block.id.clone();
    let bid_drop_hover = block.id.clone();
    let bid_drop = block.id.clone();
    let indent_px = (item.depth as f32) * 24.0;
    let is_being_dragged = s.dragging_block_id.as_ref() == Some(&block.id);
    let drop_line = s
        .drag_drop_target
        .as_ref()
        .filter(|dt| dt.target_block_id == block.id)
        .map(|dt| dt.placement);
    let show_handles = s.hovered_block_id.as_ref() == Some(&block.id)
        || s.block_menu_id.as_ref() == Some(&block.id)
        || is_being_dragged;

    let preview_label = {
        let plain = block.content.plain_text();
        let trimmed = plain.trim();
        if !trimmed.is_empty() {
            let mut out: String = trimmed.chars().take(24).collect();
            if trimmed.chars().count() > 24 {
                out.push('…');
            }
            out
        } else {
            match &block.kind {
                BlockKind::Image { caption, .. } if !caption.trim().is_empty() => {
                    format!("🖼 {}", caption.trim())
                }
                BlockKind::Image { .. } => s.locale.t("🖼 图片块", "🖼 Image").to_string(),
                BlockKind::Divider => s.locale.t("— 分割线", "— Divider").to_string(),
                BlockKind::InlineDatabase { .. } => {
                    s.locale.t("⊞ 内嵌数据库", "⊞ Database").to_string()
                }
                _ => s.locale.t("移动块", "Move block").to_string(),
            }
        }
    };

    // 标题块顶部间距放在整行上，确保左侧 `+ ⋮⋮` 手柄始终对准标题第一行中线
    let row_pt = match block.kind {
        BlockKind::Heading { level: 1 } => 18.0,
        BlockKind::Heading { level: 2 } => 12.0,
        BlockKind::Heading { level: 3 } => 8.0,
        _ => 2.0,
    };
    let handle_pt = match block.kind {
        BlockKind::Heading { level: 1 } => 8.0,
        BlockKind::Heading { level: 2 } => 5.0,
        _ => 3.0,
    };

    // 桌面左侧 Notion 标志性 `+` 与 `⋮⋮` 手柄：默认隐藏，鼠标悬停该块或打开块菜单时浮现
    let mut row_el = row()
        .key(format!("blk-row-{}", block.id))
        .w_full()
        .pl(indent_px)
        .pt(row_pt)
        .pb(2.0)
        .gap(4.0);
    if is_being_dragged {
        row_el = row_el.opacity(0.42);
    }

    if !m.is_mobile() {
        row_el = row_el.on_hover_change(move |st: &mut AppState, entered, _tx| {
            if entered {
                st.hovered_block_id = Some(bid_hover.clone());
            } else if st.hovered_block_id.as_ref() == Some(&bid_hover) {
                st.hovered_block_id = None;
            }
        });
        let gutter = if show_handles {
            row()
                .w(42.0)
                .pt(handle_pt)
                .gap(2.0)
                .shrink()
                .child(
                    el().key(format!("blk-plus-{}", block.id))
                        .size(20.0, 24.0)
                        .radius(radius::XS)
                        .center()
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .help(s.locale.t("在下方插入块", "Add block below"))
                        .on_press(move |st: &mut AppState| {
                            st.insert_block_after(Some(&bid_add), BlockKind::Paragraph, "");
                        })
                        .child(ic(&icons::PLUS, sz::DESK_ITEM, t.ink_muted)),
                )
                .child(
                    el().key(format!("blk-grip-{}", block.id))
                        .size(20.0, 24.0)
                        .radius(radius::XS)
                        .center()
                        .hover(t.hover)
                        .cursor(if is_being_dragged {
                            Cursor::Grabbing
                        } else {
                            Cursor::Grab
                        })
                        .help(s.locale.t(
                            "拖拽排序，或点击打开块菜单",
                            "Drag to reorder, or click for block menu",
                        ))
                        .drag_payload(BlockDragPayload { block_id: bid_drag })
                        .drag_preview_label(preview_label)
                        .on_payload_drag_start(move |st: &mut AppState, _p, _tx| {
                            st.begin_block_drag(&bid_drag_start);
                        })
                        .on_payload_drag_end(|st: &mut AppState, _outcome, _tx| {
                            st.end_block_drag();
                        })
                        .on_press(move |st: &mut AppState| {
                            st.block_menu_id = if st.block_menu_id.as_ref() == Some(&bid_menu) {
                                None
                            } else {
                                Some(bid_menu.clone())
                            };
                        })
                        .child(ic(&icons::GRIP_VERTICAL, sz::DESK_ITEM, t.ink_muted)),
                )
        } else {
            el().w(42.0).shrink()
        };
        row_el = row_el.child(gutter);
    }

    let body = render_block_body(s, block, item, typo, t, m);
    let content_row = row_el.child(el().grow(1.0).shrink().min_w(0.0).child(body));

    let mut wrapper = col()
        .key(format!("blk-wrap-{}", block.id))
        .w_full()
        .accepts_payload(move |_st: &AppState, payload| {
            payload
                .downcast_ref::<BlockDragPayload>()
                .is_some_and(|p| p.block_id != bid_accept)
        })
        .on_payload_hover(move |st: &mut AppState, hover, _tx| {
            if hover.left() {
                st.clear_block_drag_hover(&bid_drop_hover);
            } else if let Some(pt) = hover.point() {
                let placement = if pt.y < pt.h * 0.5 {
                    DropPlacement::Before
                } else {
                    DropPlacement::After
                };
                st.update_block_drag_hover(&bid_drop_hover, placement);
            }
        })
        .on_payload_drop_as(
            move |st: &mut AppState, payload: &BlockDragPayload, pt, _tx| {
                let placement = if pt.y < pt.h * 0.5 {
                    DropPlacement::Before
                } else {
                    DropPlacement::After
                };
                let _ = st.reorder_block_by_drop(&payload.block_id, &bid_drop, placement);
            },
        );

    let line_pl = indent_px + if m.is_mobile() { 0.0 } else { 46.0 };
    if drop_line == Some(DropPlacement::Before) {
        wrapper = wrapper.child(drop_indicator_line(line_pl, t));
    }
    wrapper = wrapper.child(content_row);
    if drop_line == Some(DropPlacement::After) {
        wrapper = wrapper.child(drop_indicator_line(line_pl, t));
    }
    wrapper
}

fn drop_indicator_line(left_pad: f32, t: &NotionTheme) -> El {
    row()
        .w_full()
        .pl(left_pad)
        .h(6.0)
        .center_y()
        .child(el().size(6.0, 6.0).radius(3.0).fill(t.blue).shrink())
        .child(el().grow(1.0).h(2.5).radius(1.5).fill(t.blue))
}

fn render_block_body(
    s: &AppState,
    block: &Block,
    item: &FlatBlockItem,
    typo: &PageTypography,
    t: &NotionTheme,
    m: &LayoutMetrics,
) -> El {
    match &block.kind {
        BlockKind::Divider => el()
            .w_full()
            .py(12.0)
            .child(el().w_full().h(1.0).fill(t.divider)),

        BlockKind::Heading { level } => {
            let (style, ph) = match level {
                1 => (typo.h1, s.locale.t("一级标题", "Heading 1")),
                2 => (typo.h2, s.locale.t("二级标题", "Heading 2")),
                _ => (typo.h3, s.locale.t("三级标题", "Heading 3")),
            };
            el().w_full()
                .pb(2.0)
                .child(block_text_input(s, &block.id, style, t.ink, ph, t))
        }

        BlockKind::BulletedList => row()
            .w_full()
            .gap(8.0)
            .child(
                el().w(16.0)
                    .pt(2.0)
                    .center()
                    .child(text("•").font(typo.body).color(t.ink)),
            )
            .child(el().grow(1.0).shrink().min_w(0.0).child(block_text_input(
                s,
                &block.id,
                typo.body,
                t.ink,
                s.locale.t("列表项", "List item"),
                t,
            ))),

        BlockKind::NumberedList => {
            let num = format!("{}.", item.list_index.unwrap_or(1));
            row()
                .w_full()
                .gap(8.0)
                .child(
                    el().min_w(20.0)
                        .pt(2.0)
                        .child(text(num).font(typo.body).color(t.ink_secondary)),
                )
                .child(el().grow(1.0).shrink().min_w(0.0).child(block_text_input(
                    s,
                    &block.id,
                    typo.body,
                    t.ink,
                    s.locale.t("列表项", "List item"),
                    t,
                )))
        }

        BlockKind::Todo { checked } => {
            let checked = *checked;
            let bid = block.id.clone();
            let text_style = if checked { typo.body_strike } else { typo.body };
            let text_color = if checked { t.ink_muted } else { t.ink };
            row()
                .w_full()
                .gap(9.0)
                .child(
                    el().key(format!("todo-chk-{}", block.id))
                        .mt(4.0)
                        .size(16.0, 16.0)
                        .radius(radius::XS)
                        .center()
                        .fill(if checked {
                            t.blue
                        } else {
                            rune::Color::TRANSPARENT
                        })
                        .border(1.5, if checked { t.blue } else { t.border_strong })
                        .cursor(Cursor::Pointer)
                        .on_press(move |st: &mut AppState| st.toggle_todo(&bid))
                        .child(
                            text(if checked { "✓" } else { "" })
                                .font(ui_ty::MICRO)
                                .color(t.ink_inverse),
                        ),
                )
                .child(el().grow(1.0).shrink().min_w(0.0).child(block_text_input(
                    s,
                    &block.id,
                    text_style,
                    text_color,
                    s.locale.t("待办事项", "To-do"),
                    t,
                )))
        }

        BlockKind::Toggle { collapsed } => {
            let collapsed = *collapsed;
            let bid = block.id.clone();
            row()
                .w_full()
                .gap(6.0)
                .child(
                    el().key(format!("tog-{}", block.id))
                        .mt(3.0)
                        .size(20.0, 20.0)
                        .radius(radius::XS)
                        .center()
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(move |st: &mut AppState| st.toggle_collapse(&bid))
                        .child(
                            text(if collapsed { "▸" } else { "▾" })
                                .font(ui_ty::BTN)
                                .color(t.ink_secondary),
                        ),
                )
                .child(el().grow(1.0).shrink().min_w(0.0).child(block_text_input(
                    s,
                    &block.id,
                    typo.body,
                    t.ink,
                    s.locale.t("折叠标题", "Toggle"),
                    t,
                )))
        }

        BlockKind::Quote => row()
            .w_full()
            .my(4.0)
            .pl(14.0)
            .py(2.0)
            .border_sides([0.0, 0.0, 0.0, 3.0], t.quote_bar)
            .child(el().grow(1.0).shrink().min_w(0.0).child(block_text_input(
                s,
                &block.id,
                typo.quote,
                t.ink,
                s.locale.t("输入引用内容", "Write a quote"),
                t,
            ))),

        BlockKind::Callout { icon, color } => row()
            .w_full()
            .my(6.0)
            .px(14.0)
            .py(12.0)
            .gap(10.0)
            .radius(radius::MD)
            .fill(t.callout_bg(color))
            .child(text(icon.as_str()).font(typo.body).color(t.ink))
            .child(el().grow(1.0).shrink().min_w(0.0).child(block_text_input(
                s,
                &block.id,
                typo.body,
                t.ink,
                s.locale.t("输入提示内容...", "Write a callout..."),
                t,
            ))),

        BlockKind::Code { language } => {
            let lang_label = if language.is_empty() {
                "plain text"
            } else {
                language.as_str()
            };
            col()
                .w_full()
                .my(6.0)
                .px(14.0)
                .py(10.0)
                .gap(6.0)
                .radius(radius::MD)
                .fill(t.code_bg)
                .border(1.0, t.border)
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .child(text(lang_label).font(ui_ty::CODE_LANG).color(t.ink_muted)),
                )
                .child(block_text_input_inner(
                    s,
                    &block.id,
                    typo.code,
                    t.ink,
                    s.locale.t("// 输入代码...", "// Write code..."),
                    t,
                    false,
                ))
        }

        BlockKind::SubPage { target_page_id } => {
            let target_id = target_page_id.clone();
            let title = s
                .pages
                .iter()
                .find(|p| p.id == target_id)
                .map(|p| p.title.as_str())
                .unwrap_or_else(|| s.locale.t("子页面", "Subpage"));
            row()
                .w_full()
                .py(4.0)
                .px(6.0)
                .gap(8.0)
                .center_y()
                .radius(radius::SM)
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut AppState| st.select_page(&target_id))
                .child(text("📄").font(typo.body).color(t.ink_secondary))
                .child(text(title).font(typo.body).color(t.blue))
        }

        BlockKind::InlineDatabase { database_id } => {
            crate::view::database::inline_database_block_view(s, database_id, t, m)
        }

        BlockKind::Image { .. } => crate::view::editor_image::render_image_block(s, block, t, m),

        _ => block_text_input(
            s,
            &block.id,
            typo.body,
            t.ink,
            s.locale.t(
                "按 Space 唤起 AI，输入 / 插入块...",
                "Press Space for AI, / for blocks...",
            ),
            t,
        ),
    }
}

fn block_text_input(
    s: &AppState,
    block_id: &Id,
    style: rune::TextStyle,
    color: rune::Color,
    placeholder: &str,
    t: &NotionTheme,
) -> El {
    block_text_input_inner(s, block_id, style, color, placeholder, t, true)
}

fn block_text_input_inner(
    s: &AppState,
    block_id: &Id,
    style: rune::TextStyle,
    color: rune::Color,
    placeholder: &str,
    t: &NotionTheme,
    preview_inline_md: bool,
) -> El {
    let Some(edit) = s.block_edits.get(block_id) else {
        return el();
    };
    let bid_edit = block_id.clone();
    let bid_submit = block_id.clone();
    let ph = if s.focused_block_id.as_ref() == Some(block_id) {
        placeholder
    } else {
        ""
    };

    let mut input = text_input(edit, style)
        .key(format!("blk-ed-{block_id}"))
        .label(placeholder)
        .placeholder(ph, t.ink_placeholder)
        .color(color)
        .w_full()
        .py(2.0)
        .on_edit_opt(move |st: &mut AppState| st.block_edits.get_mut(&bid_edit))
        .on_submit(move |st: &mut AppState, _tx| st.split_block_on_enter(&bid_submit));

    // 未聚焦时以行内富文本样式呈现并隐去 ** / * / ` 定界符，点击聚焦即恢复原文编辑
    if preview_inline_md && !edit.focused && !edit.text.is_empty() {
        let (spans, concealed) =
            crate::view::markdown::inline_markdown_decorations(&edit.text, t);
        if !spans.is_empty() {
            input = input.spans(spans).conceal(concealed);
        }
    }
    input
}

/// Notion 正文内联 AI 命令条 + 紫光流式 Diff 预览 + 经典决策栏
fn inline_ai_bar(ai: &crate::state::InlineAiState, t: &NotionTheme, locale: Locale) -> El {
    let mut panel = col()
        .key("inline-ai-bar")
        .w_full()
        .my(8.0)
        .px(12.0)
        .py(12.0)
        .gap(10.0)
        .radius(radius::LG)
        .fill(t.surface)
        .border(1.25, t.ai_border)
        .box_shadow(t.ai_glow_shadow());

    // 若已生成草稿，呈现 Notion 标志性紫光 Diff 预览区
    if let Some(draft) = &ai.draft_preview {
        panel = panel.child(
            col()
                .w_full()
                .px(12.0)
                .py(12.0)
                .gap(6.0)
                .radius(radius::MD)
                .fill(t.ai_diff_bg)
                .border_sides([0.0, 0.0, 0.0, 3.0], t.ai_accent)
                .child(
                    row()
                        .gap(6.0)
                        .center_y()
                        .child(ic(&icons::SPARKLE, sz::DESK_SM, t.ai_accent))
                        .child(
                            text(locale.t("AI 建议预览", "AI Suggestion Preview"))
                                .font(ui_ty::MICRO)
                                .color(t.ai_accent),
                        ),
                )
                .child(if draft.is_empty() && ai.generating {
                    text(locale.t("正在生成…", "Generating…"))
                        .font(ui_ty::MD_BODY)
                        .color(t.ink_muted)
                        .w_full()
                        .wrap()
                } else {
                    crate::view::markdown::render_markdown(draft.as_str(), t)
                }),
        );
    }

    // 输入行
    panel = panel.child(
        row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(ic(&icons::SPARKLE, sz::DESK_ACTION, t.ai_accent))
            .child(
                el().grow(1.0).shrink().min_w(0.0).child(
                    text_input(&ai.prompt, ui_ty::MD_BODY)
                        .key("inline-ai-input")
                        .label(locale.t("告诉 AI 你想写什么", "Tell AI what to write"))
                        .placeholder(
                            locale.t(
                                "告诉 Runotion AI 写什么、改什么或总结什么...",
                                "Tell Runotion AI what to write, edit, or summarize...",
                            ),
                            t.ink_placeholder,
                        )
                        .color(t.ink)
                        .w_full()
                        .min_h(24.0)
                        .py(2.0)
                        .on_edit_opt(|st: &mut AppState| st.inline_ai.as_mut().map(|a| &mut a.prompt))
                        .on_submit(|st: &mut AppState, _tx| st.trigger_inline_ai_preview(None)),
                ),
            )
            .child(
                el().key(if ai.generating {
                    "inline-ai-stop"
                } else {
                    "inline-ai-go"
                })
                .h(26.0)
                .px(10.0)
                .radius(radius::SM)
                .center()
                .fill(t.ai_accent)
                .hover(t.ai_accent_hover)
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| {
                    if st.inline_ai.as_ref().is_some_and(|a| a.generating) {
                        st.stop_ai();
                    } else {
                        st.trigger_inline_ai_preview(None);
                    }
                })
                .child(
                    text(if ai.generating {
                        locale.t("停止", "Stop")
                    } else {
                        locale.t("生成", "Generate")
                    })
                        .font(ui_ty::CAPTION)
                        .color(t.ai_on_accent),
                ),
            ),
    );

    // 决策栏或快捷预设芯片
    if ai.draft_preview.is_some() && !ai.generating {
        panel = panel.child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(ai_action_pill(
                    "ai-accept",
                    locale.t("✓ 采纳替换", "✓ Replace"),
                    true,
                    t,
                    |st| st.accept_inline_ai(false),
                ))
                .child(ai_action_pill(
                    "ai-insert",
                    locale.t("↓ 插入下方", "↓ Insert Below"),
                    false,
                    t,
                    |st| st.accept_inline_ai(true),
                ))
                .child(ai_action_pill(
                    "ai-retry",
                    locale.t("↻ 重试", "↻ Retry"),
                    false,
                    t,
                    |st| {
                        st.trigger_inline_ai_preview(Some("换一种更精炼的表达"))
                    },
                ))
                .child(el().grow(1.0))
                .child(ai_action_pill(
                    "ai-discard",
                    locale.t("放弃", "Discard"),
                    false,
                    t,
                    |st| {
                        st.inline_ai = None;
                    },
                )),
        );
    } else {
        panel = panel.child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(ai_action_pill(
                    "ai-q-sum",
                    locale.t("总结当前页", "Summarize Page"),
                    false,
                    t,
                    |st| st.trigger_inline_ai_preview(Some("总结当前页核心要点")),
                ))
                .child(ai_action_pill(
                    "ai-q-todo",
                    locale.t("提取行动项", "Extract Action Items"),
                    false,
                    t,
                    |st| st.trigger_inline_ai_preview(Some("提取可执行待办")),
                ))
                .child(ai_action_pill(
                    "ai-q-polish",
                    locale.t("润色改写", "Polish & Rewrite"),
                    false,
                    t,
                    |st| st.trigger_inline_ai_preview(Some("专业清晰润色")),
                ))
                .child(el().grow(1.0))
                .child(ai_action_pill("ai-close", "Esc", false, t, |st| {
                    st.inline_ai = None;
                })),
        );
    }

    panel
}

fn ai_action_pill(
    key: &'static str,
    label: &str,
    primary: bool,
    t: &NotionTheme,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    el().key(key)
        .h(26.0)
        .px(10.0)
        .radius(radius::SM)
        .center()
        .fill(if primary {
            t.ai_accent
        } else {
            t.surface_subtle
        })
        .hover(if primary { t.ai_accent_hover } else { t.hover })
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .child(
            text(label)
                .font(ui_ty::CAPTION)
                .color(if primary { t.ai_on_accent } else { t.ink }),
        )
}

/// Notion `/` 斜杠命令面板
fn slash_menu_popover(s: &AppState, t: &NotionTheme) -> El {
    let cmds = s.filtered_slash_commands();
    let selected = s.slash_menu.as_ref().map(|m| m.selected_idx).unwrap_or(0);

    let mut list = col()
        .key("slash-menu")
        .w(290.0)
        .max_h(300.0)
        .my(4.0)
        .px(6.0)
        .py(6.0)
        .gap(2.0)
        .radius(radius::LG)
        .fill(t.surface)
        .border(1.0, t.border_strong)
        .box_shadow(t.popover_shadow())
        .scroll(ScrollSpec {
            stick_bottom: false,
        });

    let mut last_cat = "";
    for (idx, cmd) in cmds.iter().enumerate() {
        if cmd.category != last_cat {
            last_cat = cmd.category;
            list = list.child(
                el().px(8.0)
                    .pt(6.0)
                    .pb(2.0)
                    .child(text(cmd.category).font(ui_ty::MICRO).color(t.ink_muted)),
            );
        }
        let cid = cmd.id;
        let is_ai = cid == "ask_ai";
        list = list.child(
            row()
                .key(format!("slash-{cid}"))
                .w_full()
                .px(8.0)
                .py(6.0)
                .gap(10.0)
                .center_y()
                .radius(radius::MD)
                .fill(if idx == selected {
                    t.active
                } else {
                    rune::Color::TRANSPARENT
                })
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut AppState| st.execute_slash_command(cid))
                .child(
                    el().size(30.0, 30.0)
                        .radius(radius::SM)
                        .fill(if is_ai { t.ai_soft } else { t.surface_subtle })
                        .border(1.0, if is_ai { t.ai_border } else { t.border })
                        .center()
                        .child(text(cmd.icon).font(ui_ty::BTN).color(if is_ai {
                            t.ai_accent
                        } else {
                            t.ink
                        })),
                )
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .child(text(cmd.title).font(ui_ty::BTN).color(if is_ai {
                            t.ai_accent
                        } else {
                            t.ink
                        }))
                        .child(
                            text(cmd.desc)
                                .font(ui_ty::MICRO)
                                .color(t.ink_muted)
                                .truncate(),
                        ),
                ),
        );
    }

    list
}

/// 点击块左侧 `⋮⋮` 弹出的 Notion 块操作菜单
fn block_action_menu(block_id: &Id, t: &NotionTheme) -> El {
    let b_ai = block_id.clone();
    let b_h1 = block_id.clone();
    let b_todo = block_id.clone();
    let b_call = block_id.clone();
    let b_up = block_id.clone();
    let b_dn = block_id.clone();
    let b_dup = block_id.clone();
    let b_del = block_id.clone();

    col()
        .key("block-action-menu")
        .w(210.0)
        .my(4.0)
        .px(6.0)
        .py(6.0)
        .gap(2.0)
        .radius(radius::LG)
        .fill(t.surface)
        .border(1.0, t.border_strong)
        .box_shadow(t.popover_shadow())
        .child(menu_row(
            "bm-ai",
            "✦",
            "Ask AI 改写此块",
            true,
            false,
            t,
            move |st| st.open_inline_ai(&b_ai, "改写当前块"),
        ))
        .child(el().w_full().h(1.0).my(3.0).fill(t.divider))
        .child(menu_row(
            "bm-h1",
            "H1",
            "转为一级标题",
            false,
            false,
            t,
            move |st| st.turn_block_into(&b_h1, BlockKind::Heading { level: 1 }, false),
        ))
        .child(menu_row(
            "bm-todo",
            "☑",
            "转为待办",
            false,
            false,
            t,
            move |st| st.turn_block_into(&b_todo, BlockKind::Todo { checked: false }, false),
        ))
        .child(menu_row(
            "bm-callout",
            "💡",
            "转为提示框",
            false,
            false,
            t,
            move |st| {
                st.turn_block_into(
                    &b_call,
                    BlockKind::Callout {
                        icon: "💡".to_string(),
                        color: "blue".to_string(),
                    },
                    false,
                )
            },
        ))
        .child({
            let b_img = block_id.clone();
            menu_row(
                "bm-image",
                "🖼",
                "转为图片块",
                false,
                false,
                t,
                move |st| {
                    st.turn_block_into(
                        &b_img,
                        BlockKind::Image {
                            file_id: None,
                            url: None,
                            caption: String::new(),
                            width_pct: 100,
                        },
                        false,
                    );
                    st.image_path_edits
                        .insert(b_img.clone(), rune::TextEdit::new(""));
                },
            )
        })
        .child(el().w_full().h(1.0).my(3.0).fill(t.divider))
        .child(menu_row(
            "bm-up",
            "↑",
            "上移一层",
            false,
            false,
            t,
            move |st| st.move_block_vertical(&b_up, true),
        ))
        .child(menu_row(
            "bm-dn",
            "↓",
            "下移一层",
            false,
            false,
            t,
            move |st| st.move_block_vertical(&b_dn, false),
        ))
        .child(menu_row(
            "bm-dup",
            "❐",
            "复制块",
            false,
            false,
            t,
            move |st| st.duplicate_block(&b_dup),
        ))
        .child(menu_row(
            "bm-del",
            "🗑",
            "删除",
            false,
            true,
            t,
            move |st| st.delete_block(&b_del),
        ))
}

fn menu_row(
    key: &'static str,
    icon: &str,
    label: &str,
    ai: bool,
    danger: bool,
    t: &NotionTheme,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    let fg = if danger {
        t.danger
    } else if ai {
        t.ai_accent
    } else {
        t.ink
    };
    row()
        .key(key)
        .w_full()
        .h(28.0)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(radius::SM)
        .hover(if danger { t.danger_soft } else { t.hover })
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .child(
            el().w(18.0)
                .center()
                .child(text(icon).font(ui_ty::CAPTION).color(fg)),
        )
        .child(text(label).font(ui_ty::BTN).color(fg))
}

/// Notion 移动端（iOS / Android）软键盘上方标志性横向工具条
fn mobile_editor_accessory_bar(s: &AppState, t: &NotionTheme, _system_dark: bool) -> El {
    let focused = s.focused_block_id.clone();
    let f1 = focused.clone();
    let f2 = focused.clone();
    let f3 = focused.clone();
    let f4 = focused.clone();
    let f5 = focused.clone();

    row()
        .key("mobile-kb-bar")
        .w_full()
        .h(42.0)
        .px(10.0)
        .gap(6.0)
        .center_y()
        .fill(t.sidebar)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.border)
        .clip_soft(0.0)
        .child(mob_tool_btn("mob-plus", "+", false, t, move |st| {
            st.insert_block_after(f1.as_ref(), BlockKind::Paragraph, "");
        }))
        .child(mob_tool_btn("mob-ai", "✦ AI", true, t, move |st| {
            if let Some(id) = f2
                .clone()
                .or_else(|| st.active_blocks.first().map(|b| b.id.clone()))
            {
                st.open_inline_ai(&id, "移动端 AI 写作");
            }
        }))
        .child(mob_tool_btn("mob-h2", "H2", false, t, move |st| {
            if let Some(id) = &f3 {
                st.turn_block_into(id, BlockKind::Heading { level: 2 }, false);
            }
        }))
        .child(mob_tool_btn("mob-todo", "☑", false, t, move |st| {
            if let Some(id) = &f4 {
                st.turn_block_into(id, BlockKind::Todo { checked: false }, false);
            }
        }))
        .child(mob_tool_btn("mob-indent", "⇥", false, t, move |st| {
            if let Some(id) = &f5 {
                st.indent_block(id, false);
            }
        }))
        .child(mob_tool_btn("mob-undo", "↺", false, t, |st| st.undo()))
}

fn mob_tool_btn(
    key: &'static str,
    label: &str,
    ai: bool,
    t: &NotionTheme,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    el().key(key)
        .h(30.0)
        .px(11.0)
        .radius(radius::MD)
        .center()
        .fill(if ai { t.ai_soft } else { t.surface })
        .border(1.0, if ai { t.ai_border } else { t.border })
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .child(
            text(label)
                .font(ui_ty::BTN)
                .color(if ai { t.ai_accent } else { t.ink }),
        )
}

fn small_ghost_action(
    key: &'static str,
    glyph: &'static Icon,
    label: &str,
    t: &NotionTheme,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    row()
        .key(key)
        .h(26.0)
        .px(8.0)
        .gap(5.0)
        .radius(radius::SM)
        .center_y()
        .hover(t.hover)
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .child(ic(glyph, sz::DESK_SM, t.ink_muted))
        .child(text(label).font(ui_ty::CAPTION).color(t.ink_muted))
}

fn empty_workspace_view(s: &AppState, t: &NotionTheme, m: &LayoutMetrics) -> El {
    let mut root = col().w_full().h_full().fill(t.canvas);
    if m.is_mobile() || !s.sidebar_open {
        let is_mob = m.is_mobile();
        root = root.child(
            row()
                .w_full()
                .h(44.0)
                .px(12.0)
                .center_y()
                .child(
                    el().key("empty-open-sb")
                        .size(28.0, 28.0)
                        .radius(radius::SM)
                        .center()
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .help("展开侧栏 (⌘\\)")
                        .on_press(move |st: &mut AppState| {
                            if is_mob {
                                st.mobile_drawer_open = !st.mobile_drawer_open;
                            } else {
                                st.sidebar_open = true;
                            }
                        })
                        .child(crate::view::sidebar_toggle_icon(t.ink_secondary)),
                ),
        );
    }
    root.child(
        col()
            .w_full()
            .grow(1.0)
            .center()
            .gap(12.0)
            .child(
                text(s.locale.t("暂无打开的页面", "No page open"))
                    .font(ui_ty::WORKSPACE)
                    .color(t.ink_muted),
            )
            .child(
                el().key("empty-new-page")
                    .h(34.0)
                    .px(14.0)
                    .radius(radius::MD)
                    .center()
                    .fill(t.blue)
                    .hover(t.blue_hover)
                    .cursor(Cursor::Pointer)
                    .on_press(|st: &mut AppState| st.create_new_page(None))
                    .child(
                        text(s.locale.t("+ 新建第一篇页面", "+ New Page"))
                            .font(ui_ty::BTN)
                            .color(t.ink_inverse),
                    ),
            ),
    )
}

/// Notion 个人主页（桌面：简洁欢迎总览；移动端：Notion iOS 1:1 全屏工作区主屏，含最近卡片、收藏与完整页面树）
pub fn home_view(s: &AppState, t: &NotionTheme, m: &LayoutMetrics, system_dark: bool) -> El {
    if m.is_mobile() {
        return mobile_workspace_home_view(s, t, system_dark);
    }

    let mut recent = row().w_full().gap(12.0);
    for p in s.pages.iter().take(4) {
        let pid = p.id.clone();
        recent = recent.child(
            col()
                .key(format!("home-card-{}", p.id))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .h(108.0)
                .px(14.0)
                .py(14.0)
                .gap(8.0)
                .radius(radius::LG)
                .fill(t.surface)
                .border(1.0, t.border)
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut AppState| st.select_page(&pid))
                .child(ic(icons::page_kind(p.kind), 24.0, t.ink_muted))
                .child(
                    text(if p.title.is_empty() {
                        s.locale.t("无标题", "Untitled")
                    } else {
                        p.title.as_str()
                    })
                    .font(ui_ty::SIDEBAR_ACTIVE)
                    .color(t.ink)
                    .truncate(),
                ),
        );
    }

    let mut page_root = col().w_full().h_full().fill(t.canvas);
    if !s.sidebar_open {
        let mut bar = row()
            .w_full()
            .h(44.0)
            .px(12.0)
            .gap(8.0)
            .center_y()
            .child(
                el().key("home-open-sb")
                    .size(28.0, 28.0)
                    .radius(radius::SM)
                    .center()
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .help("展开侧栏 (⌘\\)")
                    .on_press(|st: &mut AppState| {
                        st.sidebar_open = true;
                    })
                    .child(crate::view::sidebar_toggle_icon(t.ink_secondary)),
            )
            .child(
                text(s.locale.t("个人主页", "Home"))
                    .font(ui_ty::BREADCRUMB)
                    .color(t.ink_secondary)
                    .grow(1.0),
            );
        if s.active_page_id.is_some() {
            bar = bar.child(
                el().key("home-back-page")
                    .h(26.0)
                    .px(9.0)
                    .radius(radius::SM)
                    .center()
                    .fill(t.surface_subtle)
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .on_press(|st: &mut AppState| st.nav_view = NavView::Page)
                    .child(
                        text(s.locale.t("← 返回页面", "← Back to Page"))
                            .font(ui_ty::MICRO)
                            .color(t.ink_secondary),
                    ),
            );
        }
        page_root = page_root.child(bar);
    }

    page_root.child(
        col()
            .w_full()
            .grow(1.0)
            .shrink()
            .min_h(0.0)
            .center_y()
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(
                col()
                    .w_full()
                    .max_w(780.0)
                    .px(48.0)
                    .py(52.0)
                    .gap(24.0)
                    .child(
                        col()
                            .gap(6.0)
                            .child(
                                text(s.locale.t("个人主页", "Home"))
                                    .font(ui_ty::AI_HERO)
                                    .color(t.ink),
                            )
                            .child(
                                text(s.locale.t(
                                    "你的离线优先 AI 个人知识工作台",
                                    "Your offline-first AI knowledge workspace",
                                ))
                                .font(ui_ty::SIDEBAR_ITEM)
                                .color(t.ink_muted),
                            ),
                    )
                    // AI 主角快速入口卡片
                    .child(
                        row()
                            .key("home-ai-banner")
                            .w_full()
                            .px(16.0)
                            .py(16.0)
                            .gap(12.0)
                            .center_y()
                            .radius(radius::LG)
                            .fill(t.ai_soft)
                            .border(1.0, t.ai_border)
                            .cursor(Cursor::Pointer)
                            .on_press(|st: &mut AppState| st.nav_view = NavView::AiHome)
                            .child(ic(&icons::SPARKLE, 26.0, t.ai_accent))
                            .child(
                                col()
                                    .grow(1.0)
                                    .gap(2.0)
                                    .child(
                                        text(s.locale.t("问问 Runotion AI", "Ask Runotion AI"))
                                            .font(ui_ty::WORKSPACE)
                                            .color(t.ai_accent),
                                    )
                                    .child(
                                        text(s.locale.t(
                                            "检索全库、整理今日待办、或一句话帮你搭建页面结构",
                                            "Search your workspace, organize today's todos, or build pages with one sentence",
                                        ))
                                            .font(ui_ty::CAPTION)
                                            .color(t.ink_secondary)
                                            .wrap(),
                                    ),
                            ),
                    )
                    .child(
                        col()
                            .w_full()
                            .gap(10.0)
                            .child(
                                text(s.locale.t("最近访问", "Recently Visited"))
                                    .font(ui_ty::SIDEBAR_SECTION)
                                    .color(t.ink_muted),
                            )
                            .child(recent),
                    ),
            ),
    )
}

/// Notion iOS 原生一级工作区首页（全屏目录流：顶栏工作区 + 最近双列卡片 + 收藏 + 可展开私人空间树 + 自定义板块）
fn mobile_workspace_home_view(s: &AppState, t: &NotionTheme, system_dark: bool) -> El {
    let header = row()
        .key("mob-home-header")
        .w_full()
        .h(52.0)
        .px(16.0)
        .gap(10.0)
        .center_y()
        .child(
            el().size(28.0, 28.0)
                .radius(radius::SM)
                .fill(t.ink)
                .center()
                .child(text("R").font(ui_ty::WORKSPACE).color(t.ai_on_accent)),
        )
        .child(
            text("Runotion")
                .font(ui_ty::WORKSPACE)
                .color(t.ink)
                .truncate()
                .grow(1.0),
        )
        .child(
            el().key("mob-home-theme")
                .size(38.0, 38.0)
                .radius(radius::SM)
                .center()
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut AppState| st.theme_mode = st.theme_mode.toggle(system_dark))
                .child(ic(
                    icons::theme_icon(s.theme_mode.resolve_dark(system_dark)),
                    sz::MOB_NAV,
                    t.ink_muted,
                )),
        )
        .child(
            el().key("mob-home-trash")
                .size(38.0, 38.0)
                .radius(radius::SM)
                .center()
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| st.trash_open = !st.trash_open)
                .child(ic(&icons::TRASH, sz::MOB_NAV, t.ink_muted)),
        )
        .child(
            el().key("mob-home-settings")
                .size(38.0, 38.0)
                .radius(radius::SM)
                .center()
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| st.open_settings(crate::state::SettingsTab::General))
                .child(ic(&icons::SETTINGS, sz::MOB_NAV, t.ink_muted)),
        );

    let mut body = col()
        .key("mob-home-body")
        .w_full()
        .px(16.0)
        .pt(6.0)
        .pb(96.0)
        .gap(18.0);

    // 顶部轻搜索入口（点按直入全屏搜索）
    body = body.child(
        row()
            .key("mob-home-search")
            .w_full()
            .h(42.0)
            .px(14.0)
            .gap(10.0)
            .center_y()
            .radius(radius::LG)
            .fill(t.surface_subtle)
            .hover(t.hover)
            .cursor(Cursor::Pointer)
            .on_press(|st: &mut AppState| st.open_palette())
            .child(ic(&icons::SEARCH, sz::MOB_ITEM, t.ink_muted))
            .child(
                text(s.locale.t("搜索页面或内容...", "Search pages or content..."))
                    .font(ui_ty::SIDEBAR_ITEM)
                    .color(t.ink_muted),
            ),
    );

    // 1. 「最近」双列卡片（Notion iOS Jump back in）
    let recent_pages = s.recent_pages();
    if s.sidebar_prefs.show_recent && !recent_pages.is_empty() {
        let collapsed = s.sidebar_prefs.recent_collapsed;
        let mut sec = col().w_full().gap(10.0).child(
            row()
                .key("mob-sec-recent")
                .w_full()
                .h(30.0)
                .center_y()
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| {
                    st.update_sidebar_prefs(|p| p.recent_collapsed = !p.recent_collapsed);
                })
                .child(
                    text(s.locale.t("最近", "Jump back in"))
                        .font(ui_ty::SIDEBAR_SECTION)
                        .color(t.ink_muted)
                        .grow(1.0),
                )
                .child(ic(
                    icons::chevron_toggle(collapsed),
                    sz::MOB_CHEVRON,
                    t.ink_muted,
                )),
        );
        if !collapsed {
            let cards_pages: Vec<&Page> = recent_pages.into_iter().take(4).collect();
            let mut grid = col().w_full().gap(10.0);
            for chunk in cards_pages.chunks(2) {
                let mut pair = row().w_full().gap(10.0);
                for p in chunk {
                    let pid = p.id.clone();
                    let title = if p.title.is_empty() {
                        s.locale.t("无标题", "Untitled")
                    } else {
                        p.title.as_str()
                    };
                    pair = pair.child(
                        col()
                            .key(format!("mob-rec-card-{}", p.id))
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .h(90.0)
                            .px(14.0)
                            .py(14.0)
                            .gap(10.0)
                            .radius(radius::LG)
                            .fill(t.surface)
                            .border(1.0, t.border)
                            .hover(t.hover)
                            .cursor(Cursor::Pointer)
                            .on_press(move |st: &mut AppState| st.select_page(&pid))
                            .child(ic(icons::page_kind(p.kind), sz::MOB_CARD, t.ink_muted))
                            .child(
                                text(title)
                                    .font(ui_ty::SIDEBAR_ACTIVE)
                                    .color(t.ink)
                                    .truncate(),
                            ),
                    );
                }
                if chunk.len() == 1 {
                    pair = pair.child(el().grow(1.0).shrink().min_w(0.0));
                }
                grid = grid.child(pair);
            }
            sec = sec.child(grid);
        }
        body = body.child(sec);
    }

    // 2. 「收藏」大触控列表（Apple HIG 48pt 行高）
    if s.sidebar_prefs.show_favorites && !s.favorites.is_empty() {
        let collapsed = s.sidebar_prefs.favorites_collapsed;
        let mut sec = col().w_full().gap(6.0).child(
            row()
                .key("mob-sec-fav")
                .w_full()
                .h(30.0)
                .center_y()
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| {
                    st.update_sidebar_prefs(|p| p.favorites_collapsed = !p.favorites_collapsed);
                })
                .child(
                    text(s.locale.t("收藏", "Favorites"))
                        .font(ui_ty::SIDEBAR_SECTION)
                        .color(t.ink_muted)
                        .grow(1.0),
                )
                .child(ic(
                    icons::chevron_toggle(collapsed),
                    sz::MOB_CHEVRON,
                    t.ink_muted,
                )),
        );
        if !collapsed {
            let mut card = col()
                .w_full()
                .radius(radius::LG)
                .fill(t.surface)
                .border(1.0, t.border);
            for (idx, p) in s.favorites.iter().enumerate() {
                card = card.child(mobile_page_list_row(
                    s,
                    p,
                    0,
                    false,
                    false,
                    idx > 0,
                    "mob-fav",
                    t,
                ));
            }
            sec = sec.child(card);
        }
        body = body.child(sec);
    }

    // 3. 「私人空间」完整可展开页面树（Notion iOS 核心目录）
    if s.sidebar_prefs.show_private {
        let collapsed = s.sidebar_prefs.private_collapsed;
        let mut sec = col().w_full().gap(6.0).child(
            row()
                .key("mob-sec-private")
                .w_full()
                .h(34.0)
                .gap(6.0)
                .center_y()
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| {
                    st.update_sidebar_prefs(|p| p.private_collapsed = !p.private_collapsed);
                })
                .child(
                    text(s.locale.t("私人空间", "Private"))
                        .font(ui_ty::SIDEBAR_SECTION)
                        .color(t.ink_muted),
                )
                .child(ic(
                    icons::chevron_toggle(collapsed),
                    sz::MOB_CHEVRON,
                    t.ink_muted,
                ))
                .child(el().grow(1.0))
                .child(
                    el().key("mob-add-db")
                        .size(34.0, 34.0)
                        .radius(radius::SM)
                        .center()
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.create_new_database(None))
                        .child(ic(&icons::TABLE, sz::MOB_ACTION, t.ink_muted)),
                )
                .child(
                    el().key("mob-add-root")
                        .size(34.0, 34.0)
                        .radius(radius::SM)
                        .center()
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.create_new_page(None))
                        .child(ic(&icons::PLUS, sz::MOB_ITEM, t.ink_muted)),
                ),
        );
        if !collapsed {
            let mut tree_rows: Vec<El> = Vec::new();
            collect_mobile_page_tree(s, None, 0, t, &mut tree_rows);
            let mut card = col()
                .w_full()
                .radius(radius::LG)
                .fill(t.surface)
                .border(1.0, t.border);
            for row_el in tree_rows {
                card = card.child(row_el);
            }
            sec = sec.child(card);
        }
        body = body.child(sec);
    }

    // 4. 用户自定义板块
    for custom in &s.sidebar_prefs.custom_sections {
        let sid_toggle = custom.id.clone();
        let mut sec = col().w_full().gap(6.0).child(
            row()
                .key(format!("mob-csec-{}", custom.id))
                .w_full()
                .h(30.0)
                .center_y()
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut AppState| st.toggle_sidebar_section_collapse(&sid_toggle))
                .child(
                    text(custom.title.as_str())
                        .font(ui_ty::SIDEBAR_SECTION)
                        .color(t.ink_muted)
                        .grow(1.0),
                )
                .child(ic(
                    icons::chevron_toggle(custom.collapsed),
                    sz::MOB_CHEVRON,
                    t.ink_muted,
                )),
        );
        if !custom.collapsed {
            let mut card = col()
                .w_full()
                .radius(radius::LG)
                .fill(t.surface)
                .border(1.0, t.border);
            let mut idx = 0usize;
            for raw_pid in &custom.page_ids {
                if let Some(p) = s.pages.iter().find(|x| x.id.as_str() == raw_pid) {
                    card = card.child(mobile_page_list_row(
                        s,
                        p,
                        0,
                        false,
                        false,
                        idx > 0,
                        &format!("mob-c-{}", custom.id),
                        t,
                    ));
                    idx += 1;
                }
            }
            if idx > 0 {
                sec = sec.child(card);
            }
        }
        body = body.child(sec);
    }

    col()
        .w_full()
        .h_full()
        .fill(t.canvas)
        .child(header)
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
        )
}

fn collect_mobile_page_tree(
    s: &AppState,
    parent: Option<&Id>,
    depth: usize,
    t: &NotionTheme,
    out: &mut Vec<El>,
) {
    let children: Vec<&Page> = s
        .pages
        .iter()
        .filter(|p| p.parent_id.as_ref() == parent)
        .collect();
    for p in children {
        let has_kids = s.pages.iter().any(|c| c.parent_id.as_ref() == Some(&p.id));
        let expanded = s.expanded_pages.contains(&p.id);
        let top_div = !out.is_empty();
        out.push(mobile_page_list_row(
            s, p, depth, has_kids, expanded, top_div, "mob-tree", t,
        ));
        if has_kids && expanded {
            collect_mobile_page_tree(s, Some(&p.id), depth + 1, t, out);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn mobile_page_list_row(
    s: &AppState,
    page: &Page,
    depth: usize,
    has_kids: bool,
    expanded: bool,
    top_divider: bool,
    key_prefix: &str,
    t: &NotionTheme,
) -> El {
    let pid_open = page.id.clone();
    let pid_exp = page.id.clone();
    let pid_add = page.id.clone();
    let pid_menu = page.id.clone();
    let title = if page.title.is_empty() {
        s.locale.t("无标题", "Untitled")
    } else {
        page.title.as_str()
    };
    let indent = 14.0 + (depth as f32) * 18.0;

    let mut r = row()
        .key(format!("{key_prefix}-{}", page.id))
        .w_full()
        .h(48.0)
        .pl(indent)
        .pr(8.0)
        .gap(10.0)
        .center_y()
        .hover(t.hover)
        .cursor(Cursor::Pointer)
        .on_press(move |st: &mut AppState| st.select_page(&pid_open));

    if top_divider {
        r = r.border_sides([1.0, 0.0, 0.0, 0.0], t.divider);
    }

    if has_kids {
        r = r.child(
            el().key(format!("{key_prefix}-exp-{}", page.id))
                .size(28.0, 28.0)
                .radius(radius::XS)
                .center()
                .on_press(move |st: &mut AppState| {
                    if st.expanded_pages.contains(&pid_exp) {
                        st.expanded_pages.remove(&pid_exp);
                    } else {
                        st.expanded_pages.insert(pid_exp.clone());
                    }
                })
                .child(ic(
                    icons::chevron_toggle(!expanded),
                    sz::MOB_CHEVRON,
                    t.ink_muted,
                )),
        );
    }

    r.child(ic(icons::page_kind(page.kind), sz::MOB_ITEM, t.ink_muted))
        .child(
            text(title)
                .font(ui_ty::SIDEBAR_ITEM)
                .color(t.ink)
                .truncate()
                .grow(1.0)
                .shrink(),
        )
        .child(
            el().key(format!("{key_prefix}-add-{}", page.id))
                .size(34.0, 34.0)
                .radius(radius::SM)
                .center()
                .hover(t.active)
                .on_press(move |st: &mut AppState| st.create_new_page(Some(pid_add.clone())))
                .child(ic(&icons::PLUS, sz::MOB_ACTION, t.ink_muted)),
        )
        .child(
            el().key(format!("{key_prefix}-more-{}", page.id))
                .size(34.0, 34.0)
                .radius(radius::SM)
                .center()
                .hover(t.active)
                .on_press(move |st: &mut AppState| st.open_page_menu(&pid_menu, false))
                .child(ic(&icons::MORE_HORIZONTAL, sz::MOB_ACTION, t.ink_muted)),
        )
}
