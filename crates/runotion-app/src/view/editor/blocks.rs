//! 编辑器逐块渲染与拖拽排序交互（桌面手柄、蓝线落点、块正文分发）

use super::image::render_image_block;
use super::menus::{
    block_action_menu, inline_ai_bar, slash_menu_popover, wikilink_menu_popover,
};
use super::rich_blocks::{
    render_file_block, render_math_block, render_mermaid_block, render_simple_table_block,
    render_toc_block,
};
use crate::state::AppState;
use crate::state::drag_reorder::BlockDragPayload;
use crate::theme::{NotionTheme, PageTypography, radius, ui_ty};
use crate::view::icons::{self, ic, sz};
use crate::viewport::LayoutMetrics;
use rune::{Cursor, El, col, el, row, text, text_input};
use runotion_core::editor_ops::{DropPlacement, FlatBlockItem};
use runotion_core::{Block, BlockKind, Id};
use std::collections::{HashMap, HashSet};

/// 收集 `start_parent` 沿 parent 链向上的全部祖先（带环保护）
fn ancestor_ids(parent_of: &HashMap<&Id, &Id>, start_parent: Option<&Id>) -> HashSet<Id> {
    let mut ancestors = HashSet::new();
    let mut cur = start_parent.cloned();
    while let Some(id) = cur {
        if !ancestors.insert(id.clone()) {
            break;
        }
        cur = parent_of.get(&id).map(|p| (*p).clone());
    }
    ancestors
}

/// 收集属于 `BlockKind::ColumnList` 双栏容器实际渲染的块 ID（主列表跳过防重复）。
/// 仅认列为根的子树（ColumnList 的直接非 Column 子块不被任何列渲染，留给主列表兜底），
/// 且遇到 parent 链环上的祖先立即停止，避免把环上节点全部吞掉而绕过 flatten 的孤儿兜底。
pub(super) fn collect_column_descendant_ids(blocks: &[Block]) -> HashSet<Id> {
    let mut children_by_parent: HashMap<&Id, Vec<&Block>> = HashMap::new();
    let mut parent_of: HashMap<&Id, &Id> = HashMap::new();
    for b in blocks {
        if let Some(parent) = &b.parent_block_id {
            children_by_parent.entry(parent).or_default().push(b);
            parent_of.insert(&b.id, parent);
        }
    }
    let mut owned = HashSet::new();
    for list in blocks
        .iter()
        .filter(|b| matches!(b.kind, BlockKind::ColumnList))
    {
        let Some(kids) = children_by_parent.get(&list.id) else {
            continue;
        };
        for col in kids
            .iter()
            .filter(|b| matches!(b.kind, BlockKind::Column { .. }))
        {
            owned.insert(col.id.clone());
            let ancestors = ancestor_ids(&parent_of, col.parent_block_id.as_ref());
            let mut seen: HashSet<Id> = HashSet::new();
            seen.insert(col.id.clone());
            let mut stack = vec![col.id.clone()];
            while let Some(pid) = stack.pop() {
                let Some(desc) = children_by_parent.get(&pid) else {
                    continue;
                };
                for kid in desc {
                    if ancestors.contains(&kid.id) || !seen.insert(kid.id.clone()) {
                        continue;
                    }
                    owned.insert(kid.id.clone());
                    stack.push(kid.id.clone());
                }
            }
        }
    }
    owned
}

pub(super) fn render_block_row(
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
    let wiki_targets = if block.kind.is_text_editable() {
        s.resolve_block_wikilinks(&block.content.plain_text())
    } else {
        Vec::new()
    };
    let body_slot = if wiki_targets.is_empty() {
        el().grow(1.0).shrink().min_w(0.0).child(body)
    } else {
        let mut pills = row().w_full().pt(4.0).gap(6.0).center_y();
        for (target_id, title) in wiki_targets {
            let tid = target_id.clone();
            pills = pills.child(
                row()
                    .key(format!("wlink-{}-{target_id}", block.id))
                    .h(22.0)
                    .px(8.0)
                    .gap(4.0)
                    .center_y()
                    .radius(radius::SM)
                    .fill(t.surface_subtle)
                    .border(1.0, t.border)
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .on_press(move |st: &mut AppState| st.open_page_from_sidebar(&tid))
                    .child(text("↗").font(ui_ty::MICRO).color(t.blue))
                    .child(text(title).font(ui_ty::MICRO).color(t.blue)),
            );
        }
        col()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .child(body)
            .child(pills)
    };
    let content_row = if m.is_mobile() {
        // 移动端无左侧 gutter：为每块提供显式「更多」入口，打开块操作菜单（移动/复制/删除/转换）
        let bid_mobile_menu = block.id.clone();
        row_el
            .child(body_slot)
            .child(
                el().key(format!("blk-more-{}", block.id))
                    .size(26.0, 26.0)
                    .shrink_by(0.0)
                    .radius(radius::XS)
                    .center()
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .help(s.locale.t("块操作菜单", "Block actions"))
                    .on_press(move |st: &mut AppState| {
                        st.block_menu_id = if st.block_menu_id.as_ref() == Some(&bid_mobile_menu) {
                            None
                        } else {
                            Some(bid_mobile_menu.clone())
                        };
                    })
                    .child(ic(&icons::MORE_HORIZONTAL, sz::DESK_SM, t.ink_muted)),
            )
    } else {
        row_el.child(body_slot)
    };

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

    // 块级浮层（Inline AI / 斜杠 / 双向链接 / 块菜单）内联渲染，主列表与双栏内子块共用同一路径
    let overlay_pl = indent_px + if m.is_mobile() { 0.0 } else { 46.0 };
    if let Some(ai) = &s.inline_ai
        && ai.anchor_block_id == block.id
    {
        wrapper = wrapper
            .child(el().w_full().pl(overlay_pl).child(inline_ai_bar(ai, t, s.locale)));
    }
    if let Some(slash) = &s.slash_menu
        && slash.block_id == block.id
    {
        wrapper = wrapper
            .child(el().w_full().pl(overlay_pl).child(slash_menu_popover(s, t)));
    }
    if let Some(wiki) = &s.wikilink_menu
        && wiki.block_id == block.id
    {
        wrapper = wrapper
            .child(el().w_full().pl(overlay_pl).child(wikilink_menu_popover(s, t)));
    }
    if s.block_menu_id.as_ref() == Some(&block.id) {
        wrapper = wrapper.child(
            el().w_full()
                .pl(overlay_pl)
                .child(block_action_menu(&block.id, &block.kind, t, s.locale)),
        );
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

        BlockKind::Image { .. } => render_image_block(s, block, t, m),

        BlockKind::File { .. } => render_file_block(s, block, t),

        BlockKind::ColumnList => render_column_list_block(s, block, typo, t, m),

        BlockKind::SimpleTable { .. } => render_simple_table_block(s, block, t),

        BlockKind::Math { .. } => render_math_block(s, block, typo, t),

        BlockKind::Mermaid { .. } => render_mermaid_block(s, block, typo, t),

        BlockKind::TableOfContents => render_toc_block(s, block, t),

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


fn render_column_list_block(
    s: &AppState,
    list_block: &Block,
    typo: &PageTypography,
    t: &NotionTheme,
    m: &LayoutMetrics,
) -> El {
    let mut columns: Vec<&Block> = s
        .active_blocks
        .iter()
        .filter(|b| {
            b.parent_block_id.as_ref() == Some(&list_block.id)
                && matches!(b.kind, BlockKind::Column { .. })
        })
        .collect();
    columns.sort_by(|a, b| a.position.cmp(&b.position).then_with(|| a.id.cmp(&b.id)));

    let mut container = if m.is_mobile() {
        col().key(format!("col-list-{}", list_block.id)).w_full().my(6.0).gap(10.0)
    } else {
        row().key(format!("col-list-{}", list_block.id)).w_full().my(6.0).gap(14.0)
    };

    let flat = s.visible_flat_blocks();
    let mut children_by_parent: HashMap<&Id, Vec<&Block>> = HashMap::new();
    let mut parent_of: HashMap<&Id, &Id> = HashMap::new();
    for b in &s.active_blocks {
        if let Some(parent) = &b.parent_block_id {
            children_by_parent.entry(parent).or_default().push(b);
            parent_of.insert(&b.id, parent);
        }
    }
    let block_by_id: HashMap<&Id, &Block> = s.active_blocks.iter().map(|b| (&b.id, b)).collect();

    for col_blk in columns {
        let ratio = match col_blk.kind {
            BlockKind::Column { ratio } if ratio > 0.05 => ratio,
            _ => 0.5,
        };
        // 收集该列全部子孙（含多级嵌套，遇 parent 环上的祖先即停止），
        // 再排除更深层 ColumnList 的 Column 子树（由嵌套容器自行渲染），避免重复渲染
        let ancestors = ancestor_ids(&parent_of, col_blk.parent_block_id.as_ref());
        let mut subtree_ids: HashSet<Id> = HashSet::new();
        let mut stack = vec![col_blk.id.clone()];
        while let Some(pid) = stack.pop() {
            if let Some(kids) = children_by_parent.get(&pid) {
                for b in kids {
                    if ancestors.contains(&b.id) {
                        continue;
                    }
                    if subtree_ids.insert(b.id.clone()) {
                        stack.push(b.id.clone());
                    }
                }
            }
        }
        let mut nested_owned: HashSet<Id> = HashSet::new();
        for b in &s.active_blocks {
            if subtree_ids.contains(&b.id) && matches!(b.kind, BlockKind::ColumnList) {
                let Some(nested_kids) = children_by_parent.get(&b.id) else {
                    continue;
                };
                let mut nested: Vec<Id> = Vec::new();
                for c in nested_kids {
                    if subtree_ids.contains(&c.id)
                        && !ancestors.contains(&c.id)
                        && matches!(c.kind, BlockKind::Column { .. })
                        && nested_owned.insert(c.id.clone())
                    {
                        nested.push(c.id.clone());
                    }
                }
                while let Some(pid) = nested.pop() {
                    if let Some(kids) = children_by_parent.get(&pid) {
                        for c in kids {
                            if subtree_ids.contains(&c.id)
                                && !ancestors.contains(&c.id)
                                && nested_owned.insert(c.id.clone())
                            {
                                nested.push(c.id.clone());
                            }
                        }
                    }
                }
            }
        }
        let mut items: Vec<FlatBlockItem> = flat
            .iter()
            .filter(|it| {
                subtree_ids.contains(&it.block_id) && !nested_owned.contains(&it.block_id)
            })
            .cloned()
            .collect();
        if let Some(base_depth) = items.iter().map(|i| i.depth).min() {
            for item in &mut items {
                item.depth = item.depth.saturating_sub(base_depth);
            }
        }

        let mut col_el = col()
            .key(format!("col-pane-{}", col_blk.id))
            .grow(ratio)
            .shrink()
            .min_w(0.0)
            .px(10.0)
            .py(8.0)
            .gap(4.0)
            .radius(radius::MD)
            .fill(t.surface_subtle)
            .border(1.0, t.border);

        for item in &items {
            if let Some(child) = block_by_id.get(&item.block_id) {
                col_el = col_el.child(render_block_row(s, child, item, typo, t, m));
            }
        }
        container = container.child(col_el);
    }
    container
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
    let bid_paste = block_id.clone();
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
        .on_edit_opt(move |st: &mut AppState| st.block_edits.get_mut(&bid_edit));

    if preview_inline_md {
        input = input
            .on_submit(move |st: &mut AppState, _tx| st.split_block_on_enter(&bid_submit))
            .on_input_paste(
                move |st: &mut AppState, content: &rune::ClipboardContent, _tx| {
                    if !content.files().is_empty() && content.text().trim().is_empty() {
                        st.handle_dropped_files_on_page(content.files());
                        return true;
                    }
                    st.paste_markdown_into_block(&bid_paste, content.text())
                },
            );
    }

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

