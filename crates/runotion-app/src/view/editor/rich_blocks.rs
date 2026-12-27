//! 编辑器进阶结构块视图：简易表格（SimpleTable）、数学公式（Math）、Mermaid 图表块

use crate::i18n::Locale;
use crate::state::AppState;
use crate::theme::{NotionTheme, PageTypography, radius, ui_ty};
use crate::view::icons::{self, ic, sz};
use rune::{Cursor, El, FileDialogOptions, TextEdit, Tx, col, el, row, text, text_input};
use runotion_core::{Block, BlockKind, Id};

/// 渲染 `BlockKind::File`：本地文件附件卡片（支持原生文件选择、打开、更换与删除）
pub(super) fn render_file_block(s: &AppState, block: &Block, t: &NotionTheme) -> El {
    let BlockKind::File { name, .. } = &block.kind else {
        return el();
    };
    let bid_pick = block.id.clone();
    let bid_open = block.id.clone();
    let bid_del = block.id.clone();
    let rel = block.content.plain_text();
    let has_file = !name.trim().is_empty() && !rel.trim().is_empty();

    if !has_file {
        return row()
            .key(format!("file-empty-{}", block.id))
            .w_full()
            .my(6.0)
            .px(14.0)
            .py(12.0)
            .gap(10.0)
            .center_y()
            .radius(radius::MD)
            .fill(t.surface_subtle)
            .border(1.0, t.border_strong)
            .child(ic(&icons::FILE_TEXT, sz::DESK_ACTION, t.ink_secondary))
            .child(
                text(s.locale.t(
                    "选择本地文件作为附件（支持拖入页面）",
                    "Attach a local file (or drop onto the page)",
                ))
                .font(ui_ty::CAPTION)
                .color(t.ink_secondary)
                .grow(1.0)
                .shrink(),
            )
            .child(
                el().key(format!("file-pick-{}", block.id))
                    .h(26.0)
                    .px(10.0)
                    .radius(radius::SM)
                    .center()
                    .fill(t.blue)
                    .hover(t.blue_hover)
                    .cursor(Cursor::Pointer)
                    .on_press(move |st: &mut AppState, tx: &mut Tx| {
                        let target_id = bid_pick.clone();
                        let opts = FileDialogOptions {
                            title: st
                                .locale
                                .t("选择本地文件附件", "Choose File Attachment")
                                .to_string(),
                            ..Default::default()
                        };
                        tx.open_file(opts, move |st: &mut AppState, res, _| match res {
                            Ok(Some(path)) => st.set_block_file_from_path(&target_id, &path),
                            Ok(None) => {}
                            Err(e) => {
                                st.status_toast = Some(match st.locale {
                                    Locale::ZhCn => format!("无法打开文件选择器：{e}"),
                                    Locale::EnUs => format!("Unable to open file picker: {e}"),
                                });
                            }
                        });
                    })
                    .child(
                        text(s.locale.t("选择文件…", "Choose File…"))
                            .font(ui_ty::MICRO)
                            .color(t.ink_inverse),
                    ),
            )
            .child(
                el().key(format!("file-del-{}", block.id))
                    .size(24.0, 24.0)
                    .radius(radius::XS)
                    .center()
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .on_press(move |st: &mut AppState| st.delete_block(&bid_del))
                    .child(ic(&icons::CLOSE, sz::DESK_SM, t.ink_muted)),
            );
    }

    row()
        .key(format!("file-blk-{}", block.id))
        .w_full()
        .my(5.0)
        .px(12.0)
        .py(10.0)
        .gap(10.0)
        .center_y()
        .radius(radius::MD)
        .fill(t.surface_subtle)
        .border(1.0, t.border)
        .hover(t.hover)
        .child(ic(&icons::FILE_TEXT, sz::DESK_ACTION, t.blue))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(name.as_str())
                        .font(ui_ty::SIDEBAR_ACTIVE)
                        .color(t.ink)
                        .truncate(),
                )
                .child(
                    text(rel.as_str())
                        .font(ui_ty::MICRO)
                        .color(t.ink_muted)
                        .truncate(),
                ),
        )
        .child(
            el().key(format!("file-open-{}", block.id))
                .h(24.0)
                .px(8.0)
                .radius(radius::SM)
                .center()
                .fill(t.surface)
                .border(1.0, t.border)
                .hover(t.active)
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut AppState| st.open_file_block(&bid_open))
                .child(text(s.locale.t("打开", "Open")).font(ui_ty::MICRO).color(t.ink)),
        )
        .child(
            el().key(format!("file-replace-{}", block.id))
                .h(24.0)
                .px(8.0)
                .radius(radius::SM)
                .center()
                .fill(t.surface)
                .border(1.0, t.border)
                .hover(t.active)
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut AppState, tx: &mut Tx| {
                    let target_id = bid_pick.clone();
                    let opts = FileDialogOptions {
                        title: st.locale.t("更换附件文件", "Replace Attachment").to_string(),
                        ..Default::default()
                    };
                    tx.open_file(opts, move |st: &mut AppState, res, _| {
                        if let Ok(Some(path)) = res {
                            st.set_block_file_from_path(&target_id, &path);
                        }
                    });
                })
                .child(
                    text(s.locale.t("更换", "Replace"))
                        .font(ui_ty::MICRO)
                        .color(t.ink_secondary),
                ),
        )
        .child(
            el().key(format!("file-del-{}", block.id))
                .h(24.0)
                .px(8.0)
                .radius(radius::SM)
                .center()
                .fill(t.surface)
                .border(1.0, t.border)
                .hover(t.danger_soft)
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut AppState| st.delete_block(&bid_del))
                .child(text(s.locale.t("删除", "Delete")).font(ui_ty::MICRO).color(t.danger)),
        )
}

/// 渲染 `BlockKind::SimpleTable`：表头底色 + 单元格直编 + 底部行列增删控制条
pub(super) fn render_simple_table_block(
    s: &AppState,
    block: &Block,
    t: &NotionTheme,
) -> El {
    let BlockKind::SimpleTable {
        has_header_row,
        rows,
    } = &block.kind
    else {
        return el();
    };

    let col_count = rows.iter().map(Vec::len).max().unwrap_or(2).max(1);
    let mut grid = col()
        .key(format!("tbl-blk-{}", block.id))
        .w_full()
        .my(6.0)
        .radius(radius::MD)
        .fill(t.surface)
        .border(1.0, t.border_strong);

    for (r_idx, row_cells) in rows.iter().enumerate() {
        let is_header = *has_header_row && r_idx == 0;
        let mut r_el = row()
            .key(format!("tbl-r-{}-{r_idx}", block.id))
            .w_full()
            .fill(if is_header {
                t.surface_subtle
            } else {
                t.surface
            });
        if r_idx > 0 {
            r_el = r_el.border_sides([1.0, 0.0, 0.0, 0.0], t.border);
        }

        for c_idx in 0..col_count {
            let cell_val = row_cells.get(c_idx).cloned().unwrap_or_default();
            let cell_key = (block.id.clone(), r_idx, c_idx);
            let mut cell_fallback = TextEdit::new(&cell_val);
            cell_fallback.set_single_line(true);
            let edit_ref = s.table_cell_edits.get(&cell_key).unwrap_or(&cell_fallback);
            let bid_edit = block.id.clone();
            let fallback_val = cell_val.clone();
            let mut cell_box = el()
                .key(format!("tbl-c-{}-{r_idx}-{c_idx}", block.id))
                .grow(1.0)
                .shrink()
                .min_w(60.0)
                .px(8.0)
                .py(6.0);
            if c_idx > 0 {
                cell_box = cell_box.border_sides([0.0, 0.0, 0.0, 1.0], t.border);
            }
            let ph = if is_header {
                s.locale.t("表头", "Header")
            } else {
                s.locale.t("单元格", "Cell")
            };
            cell_box = cell_box.child(
                text_input(edit_ref, if is_header { ui_ty::SIDEBAR_ACTIVE } else { ui_ty::CAPTION })
                    .key(format!("tbl-in-{}-{r_idx}-{c_idx}", block.id))
                    .label(ph)
                    .placeholder(ph, t.ink_placeholder)
                    .color(t.ink)
                    .w_full()
                    .on_edit(move |st: &mut AppState| {
                        st.table_cell_edits
                            .entry((bid_edit.clone(), r_idx, c_idx))
                            .or_insert_with(|| {
                                let mut te = TextEdit::new(&fallback_val);
                                te.set_single_line(true);
                                te
                            })
                    }),
            );
            r_el = r_el.child(cell_box);
        }
        grid = grid.child(r_el);
    }

    let b_add_r = block.id.clone();
    let b_add_c = block.id.clone();
    let b_del_r = block.id.clone();
    let controls = row()
        .w_full()
        .px(8.0)
        .py(5.0)
        .gap(6.0)
        .center_y()
        .border_sides([1.0, 0.0, 0.0, 0.0], t.border)
        .fill(t.surface_subtle)
        .child(table_ctrl_btn(
            "tbl-add-row",
            &block.id,
            s.locale.t("+ 添加行", "+ Row"),
            t,
            move |st| st.table_add_row(&b_add_r),
        ))
        .child(table_ctrl_btn(
            "tbl-add-col",
            &block.id,
            s.locale.t("+ 添加列", "+ Column"),
            t,
            move |st| st.table_add_col(&b_add_c),
        ))
        .child(table_ctrl_btn(
            "tbl-del-row",
            &block.id,
            s.locale.t("- 删末行", "- Last Row"),
            t,
            move |st| st.table_remove_last_row(&b_del_r),
        ));

    grid.child(controls)
}

fn table_ctrl_btn(
    prefix: &'static str,
    block_id: &Id,
    label: &str,
    t: &NotionTheme,
    on_press: impl Fn(&mut AppState) + 'static,
) -> El {
    el().key(format!("{prefix}-{block_id}"))
        .h(22.0)
        .px(8.0)
        .radius(radius::XS)
        .center()
        .fill(t.surface)
        .border(1.0, t.border)
        .hover(t.hover)
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .child(text(label).font(ui_ty::MICRO).color(t.ink_secondary))
}

/// 渲染 `BlockKind::Math`：LaTeX 数学公式直编与卡片预览
pub(super) fn render_math_block(
    s: &AppState,
    block: &Block,
    typo: &PageTypography,
    t: &NotionTheme,
) -> El {
    let BlockKind::Math { expression } = &block.kind else {
        return el();
    };
    let bid_edit = block.id.clone();
    let fallback = TextEdit::new(expression);
    let edit_ref = s.block_edits.get(&block.id).unwrap_or(&fallback);
    let expr_fallback = expression.clone();

    col()
        .key(format!("math-blk-{}", block.id))
        .w_full()
        .my(6.0)
        .px(14.0)
        .py(10.0)
        .gap(6.0)
        .radius(radius::MD)
        .fill(t.surface_subtle)
        .border(1.0, t.border)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(6.0)
                .child(text("∑").font(ui_ty::BTN).color(t.ai_accent))
                .child(
                    text(s.locale.t("LaTeX 数学公式", "Math Equation (LaTeX)"))
                        .font(ui_ty::CODE_LANG)
                        .color(t.ink_muted),
                ),
        )
        .child(
            text_input(edit_ref, typo.code)
                .key(format!("math-in-{}", block.id))
                .label(s.locale.t("数学公式", "Math equation"))
                .placeholder("E = mc^2  |  \\sum_{i=1}^{n} x_i", t.ink_placeholder)
                .color(t.ink)
                .w_full()
                .on_edit(move |st: &mut AppState| {
                    st.block_edits
                        .entry(bid_edit.clone())
                        .or_insert_with(|| TextEdit::new(&expr_fallback))
                }),
        )
}

/// 渲染 `BlockKind::Mermaid`：Mermaid 流程图/时序图直编卡片（带语法节点摘要）
pub(super) fn render_mermaid_block(
    s: &AppState,
    block: &Block,
    typo: &PageTypography,
    t: &NotionTheme,
) -> El {
    let BlockKind::Mermaid { source } = &block.kind else {
        return el();
    };
    let bid_edit = block.id.clone();
    let fallback = TextEdit::new(source);
    let edit_ref = s.block_edits.get(&block.id).unwrap_or(&fallback);
    let src_fallback = source.clone();

    let edge_count = edit_ref
        .text
        .lines()
        .filter(|l| l.contains("-->") || l.contains("->>") || l.contains("->"))
        .count();
    let diagram_kind = edit_ref
        .text
        .lines()
        .find(|l| !l.trim().is_empty())
        .map(str::trim)
        .unwrap_or("flowchart TD");

    col()
        .key(format!("mermaid-blk-{}", block.id))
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
                .gap(8.0)
                .child(text("◇ Mermaid").font(ui_ty::CODE_LANG).color(t.blue))
                .child(
                    text(diagram_kind)
                        .font(ui_ty::MICRO)
                        .color(t.ink_muted)
                        .truncate(),
                )
                .child(el().grow(1.0))
                .child(
                    text(match s.locale {
                        crate::i18n::Locale::ZhCn => format!("{edge_count} 条连线"),
                        crate::i18n::Locale::EnUs => format!("{edge_count} edges"),
                    })
                    .font(ui_ty::MICRO)
                    .color(t.ink_muted),
                ),
        )
        .child(
            text_input(edit_ref, typo.code)
                .key(format!("mermaid-in-{}", block.id))
                .label("Mermaid")
                .placeholder("flowchart TD\n  A[Start] --> B[Runotion]", t.ink_placeholder)
                .color(t.ink)
                .w_full()
                .on_edit(move |st: &mut AppState| {
                    st.block_edits
                        .entry(bid_edit.clone())
                        .or_insert_with(|| TextEdit::new(&src_fallback))
                }),
        )
}

/// 渲染 `BlockKind::TableOfContents`：自动扫描当前页 H1–H3 标题生成可点击跳转目录卡片
pub(super) fn render_toc_block(s: &AppState, block: &Block, t: &NotionTheme) -> El {
    let headings: Vec<(Id, u8, String)> = s
        .active_blocks
        .iter()
        .filter_map(|b| match b.kind {
            BlockKind::Heading { level } => {
                let title = b.content.plain_text();
                let clean = title.trim();
                let label = if clean.is_empty() {
                    s.locale.t("无标题章节", "Untitled heading").to_string()
                } else {
                    clean.to_string()
                };
                Some((b.id.clone(), level.clamp(1, 3), label))
            }
            _ => None,
        })
        .collect();

    let mut card = col()
        .key(format!("toc-blk-{}", block.id))
        .w_full()
        .my(6.0)
        .px(14.0)
        .py(10.0)
        .gap(4.0)
        .radius(radius::MD)
        .fill(t.surface_subtle)
        .border(1.0, t.border)
        .child(
            row()
                .w_full()
                .pb(4.0)
                .gap(6.0)
                .center_y()
                .child(text("☰").font(ui_ty::CAPTION).color(t.ink_muted))
                .child(
                    text(s.locale.t("页面目录", "Table of Contents"))
                        .font(ui_ty::MICRO)
                        .color(t.ink_muted),
                ),
        );

    if headings.is_empty() {
        card = card.child(
            text(s.locale.t(
                "当前页面暂无标题（输入 # / ## / ### 添加标题后自动生成目录）",
                "No headings yet (add # / ## / ### headings to populate TOC)",
            ))
            .font(ui_ty::MICRO)
            .color(t.ink_muted),
        );
    } else {
        for (hid, level, label) in headings {
            let indent = (level.saturating_sub(1) as f32) * 14.0;
            let target_id = hid.clone();
            card = card.child(
                el().key(format!("toc-item-{}-{}", block.id, hid))
                    .w_full()
                    .pl(6.0 + indent)
                    .pr(6.0)
                    .py(4.0)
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
                            .color(t.blue)
                            .truncate(),
                    ),
            );
        }
    }
    card
}
