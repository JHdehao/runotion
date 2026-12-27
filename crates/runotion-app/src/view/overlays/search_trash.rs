//! 搜索指令面板（⌘K）、回收站与内置模板库浮层

use crate::state::AppState;
use crate::theme::{NotionTheme, radius, ui_ty};
use crate::view::icons::{self, ic, sz};
use crate::viewport::LayoutMetrics;
use rune::{Cursor, El, ScrollSpec, col, el, row, text, text_input};
use runotion_core::{BUILTIN_TEMPLATES, TxSource};

/// `⌘K` 全局搜索与快捷跳转浮层（桌面：居中悬浮指令面板；手机：Notion iOS 全屏搜索页）
pub fn search_palette_overlay(s: &AppState, t: &NotionTheme, m: &LayoutMetrics) -> El {
    let is_mob = m.is_mobile();
    let mut results = col()
        .key("pal-list")
        .w_full()
        .px(if is_mob { 12.0 } else { 6.0 })
        .py(if is_mob { 8.0 } else { 6.0 })
        .gap(2.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    results = if is_mob {
        results.grow(1.0).shrink().min_h(0.0)
    } else {
        results.max_h(340.0)
    };

    if s.palette_hits.is_empty() {
        results = results.child(
            el().w_full().py(28.0).center().child(
                text(s.locale.t("未找到匹配页面或内容", "No matching pages or content"))
                    .font(ui_ty::CAPTION)
                    .color(t.ink_muted),
            ),
        );
    } else {
        for (idx, hit) in s.palette_hits.iter().enumerate() {
            let pid = hit.page_id.clone();
            let active = !is_mob && idx == s.palette_idx;
            results = results.child(
                row()
                    .key(format!("pal-hit-{idx}"))
                    .w_full()
                    .min_h(if is_mob { 48.0 } else { 36.0 })
                    .px(10.0)
                    .py(8.0)
                    .gap(10.0)
                    .center_y()
                    .radius(radius::MD)
                    .fill(if active {
                        t.active
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .on_press(move |st: &mut AppState| {
                        st.close_palette();
                        st.select_page(&pid);
                    })
                    .child(ic(
                        &icons::FILE_TEXT,
                        if is_mob { sz::MOB_ITEM } else { sz::DESK_ACTION },
                        t.ink_muted,
                    ))
                    .child(
                        col()
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .child(
                                text(if hit.title.is_empty() {
                                    s.locale.t("无标题", "Untitled")
                                } else {
                                    hit.title.as_str()
                                })
                                .font(ui_ty::SIDEBAR_ACTIVE)
                                .color(t.ink)
                                .truncate(),
                            )
                            .child(
                                text(hit.snippet.as_str())
                                    .font(ui_ty::MICRO)
                                    .color(t.ink_muted)
                                    .truncate(),
                            ),
                    ),
            );
        }
    }

    if is_mob {
        return col()
            .key("pal-backdrop")
            .w_full()
            .h_full()
            .pt(m.safe_top + 6.0)
            .pb(m.bottom_clearance())
            .fill(t.canvas)
            .on_press(|st: &mut AppState| {
                st.palette_query.focused = false;
            })
            .child(
                row()
                    .key("pal-modal")
                    .w_full()
                    .px(14.0)
                    .pb(10.0)
                    .gap(8.0)
                    .center_y()
                    .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
                    .child(
                        row()
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .h(38.0)
                            .px(10.0)
                            .gap(8.0)
                            .center_y()
                            .radius(radius::LG)
                            .fill(t.surface_subtle)
                            .child(ic(&icons::SEARCH, sz::MOB_ITEM, t.ink_muted))
                            .child(
                                text_input(&s.palette_query, ui_ty::SIDEBAR_ITEM)
                                    .key("pal-input")
                                    .label(s.locale.t("全局搜索", "Global Search"))
                                    .placeholder(
                                        s.locale.t("搜索页面或内容...", "Search pages or content..."),
                                        t.ink_placeholder,
                                    )
                                    .color(t.ink)
                                    .grow(1.0)
                                    .shrink()
                                    .on_edit(|st: &mut AppState| {
                                        st.refresh_palette_search();
                                        &mut st.palette_query
                                    })
                                    .on_submit(|st: &mut AppState, _tx| {
                                        if let Some(hit) = st.palette_hits.get(st.palette_idx).cloned() {
                                            st.close_palette();
                                            st.select_page(&hit.page_id);
                                        } else {
                                            st.palette_query.focused = false;
                                        }
                                    }),
                            ),
                    )
                    .child(
                        el().key("pal-close")
                            .h(34.0)
                            .px(8.0)
                            .center()
                            .cursor(Cursor::Pointer)
                            .on_press(|st: &mut AppState| st.close_palette())
                            .child(
                                text(s.locale.t("取消", "Cancel"))
                                    .font(ui_ty::SIDEBAR_ITEM)
                                    .color(t.ink_secondary),
                            ),
                    ),
            )
            .child(results);
    }

    let modal = col()
        .key("pal-modal")
        .w(560.0)
        .max_w(560.0)
        .radius(radius::XL)
        .fill(t.surface)
        .border(1.0, t.border_strong)
        .box_shadow(t.popover_shadow())
        .child(
            row()
                .w_full()
                .h(48.0)
                .px(14.0)
                .gap(10.0)
                .center_y()
                .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
                .child(ic(&icons::SEARCH, sz::DESK_ACTION, t.ink_muted))
                .child(
                    text_input(&s.palette_query, ui_ty::WORKSPACE)
                        .key("pal-input")
                        .label(s.locale.t("全局搜索", "Global Search"))
                        .placeholder(
                            s.locale.t(
                                "搜索页面标题、正文内容或输入指令...",
                                "Search page titles, content, or commands...",
                            ),
                            t.ink_placeholder,
                        )
                        .color(t.ink)
                        .grow(1.0)
                        .shrink()
                        .on_edit(|st: &mut AppState| {
                                        st.refresh_palette_search();
                                        &mut st.palette_query
                                    })
                        .on_submit(|st: &mut AppState, _tx| {
                            if let Some(hit) = st.palette_hits.get(st.palette_idx).cloned() {
                                st.palette_open = false;
                                st.select_page(&hit.page_id);
                            }
                        }),
                )
                .child(
                    el().key("pal-close")
                        .px(6.0)
                        .py(3.0)
                        .radius(radius::SM)
                        .fill(t.surface_subtle)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.palette_open = false)
                        .child(text("Esc").font(ui_ty::MICRO).color(t.ink_muted)),
                ),
        )
        .child(results);

    col()
        .key("pal-backdrop")
        .w_full()
        .h_full()
        .pt(88.0)
        .px(16.0)
        .center_y()
        .fill(t.backdrop)
        .on_press(|st: &mut AppState| st.palette_open = false)
        .child(el().on_press(|_: &mut AppState| {}).child(modal))
}


/// 回收站弹出层（支持恢复与永久删除）
pub fn trash_overlay(s: &AppState, t: &NotionTheme) -> El {
    let mut rows = col()
        .w_full()
        .max_h(320.0)
        .px(8.0)
        .py(8.0)
        .gap(4.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });

    if s.trash.is_empty() {
        rows = rows.child(
            el().w_full()
                .py(28.0)
                .center()
                .child(
                    text(s.locale.t("回收站为空", "Trash is empty"))
                        .font(ui_ty::CAPTION)
                        .color(t.ink_muted),
                ),
        );
    } else {
        for p in &s.trash {
            let pid_r = p.id.clone();
            let pid_d = p.id.clone();
            let pid_c = p.id.clone();
            let confirming = s.trash_confirm_id.as_ref() == Some(&p.id);
            rows = rows.child(
                row()
                    .key(format!("tr-{}", p.id))
                    .w_full()
                    .px(10.0)
                    .py(7.0)
                    .gap(8.0)
                    .center_y()
                    .radius(radius::MD)
                    .hover(t.hover)
                    .child(
                        text(if p.title.is_empty() {
                            s.locale.t("无标题", "Untitled")
                        } else {
                            p.title.as_str()
                        })
                        .font(ui_ty::SIDEBAR_ITEM)
                        .color(t.ink)
                        .truncate()
                        .grow(1.0),
                    )
                    .child(
                        el().key(format!("tr-res-{}", p.id))
                            .px(8.0)
                            .py(3.0)
                            .radius(radius::SM)
                            .fill(t.surface_subtle)
                            .hover(t.active)
                            .cursor(Cursor::Pointer)
                            .on_press(move |st: &mut AppState| st.restore_page(&pid_r))
                            .child(
                                text(s.locale.t("恢复", "Restore"))
                                    .font(ui_ty::MICRO)
                                    .color(t.ink),
                            ),
                    )
                    .child(if confirming {
                        row()
                            .gap(4.0)
                            .center_y()
                            .child(
                                el().key(format!("tr-del-cancel-{}", p.id))
                                    .px(8.0)
                                    .py(3.0)
                                    .radius(radius::SM)
                                    .fill(t.surface_subtle)
                                    .hover(t.active)
                                    .cursor(Cursor::Pointer)
                                    .on_press(|st: &mut AppState| st.trash_confirm_id = None)
                                    .child(
                                        text(s.locale.t("取消", "Cancel"))
                                            .font(ui_ty::MICRO)
                                            .color(t.ink),
                                    ),
                            )
                            .child(
                                el().key(format!("tr-del-confirm-{}", p.id))
                                    .px(8.0)
                                    .py(3.0)
                                    .radius(radius::SM)
                                    .fill(t.danger)
                                    .hover(t.danger_soft)
                                    .cursor(Cursor::Pointer)
                                    .on_press(move |st: &mut AppState| {
                                        st.trash_confirm_id = None;
                                        st.purge_page(&pid_d);
                                    })
                                    .child(
                                        text(s.locale.t("确认删除", "Confirm Delete"))
                                            .font(ui_ty::MICRO)
                                            .color(t.ink_inverse),
                                    ),
                            )
                    } else {
                        el().key(format!("tr-del-{}", p.id))
                            .px(8.0)
                            .py(3.0)
                            .radius(radius::SM)
                            .fill(t.danger_soft)
                            .hover(t.hover)
                            .cursor(Cursor::Pointer)
                            .on_press(move |st: &mut AppState| {
                                st.trash_confirm_id = Some(pid_c.clone());
                            })
                            .child(
                                text(s.locale.t("永久删", "Delete Forever"))
                                    .font(ui_ty::MICRO)
                                    .color(t.danger),
                            )
                    }),
            );
        }
    }

    let modal = col()
        .w_full()
        .max_w(420.0)
        .radius(radius::XL)
        .fill(t.surface)
        .border(1.0, t.border_strong)
        .box_shadow(t.popover_shadow())
        .child(
            row()
                .w_full()
                .h(42.0)
                .px(14.0)
                .center_y()
                .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
                .child(
                    text(s.locale.t("回收站", "Trash"))
                        .font(ui_ty::WORKSPACE)
                        .color(t.ink)
                        .grow(1.0),
                )
                .child(
                    el().key("tr-close")
                        .size(24.0, 24.0)
                        .radius(radius::SM)
                        .center()
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| {
                            st.trash_open = false;
                            st.trash_confirm_id = None;
                        })
                        .child(ic(&icons::CLOSE, sz::DESK_ITEM, t.ink_muted)),
                ),
        )
        .child(rows);

    col()
        .key("tr-backdrop")
        .w_full()
        .h_full()
        .pt(96.0)
        .px(16.0)
        .center_y()
        .fill(t.backdrop)
        .on_press(|st: &mut AppState| {
            st.trash_open = false;
            st.trash_confirm_id = None;
        })
        .child(
            el().w_full()
                .max_w(420.0)
                .on_press(|_: &mut AppState| {})
                .child(modal),
        )
}


/// Phase 4：5 套内置高质量模板中心浮层
pub fn templates_overlay(s: &AppState, t: &NotionTheme) -> El {
    let mut cards = col()
        .w_full()
        .max_h(420.0)
        .px(16.0)
        .py(14.0)
        .gap(10.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });

    for tpl in BUILTIN_TEMPLATES {
        let tid = tpl.id;
        cards = cards.child(
            row()
                .key(format!("tpl-card-{}", tpl.id))
                .w_full()
                .px(14.0)
                .py(12.0)
                .gap(12.0)
                .center_y()
                .radius(radius::LG)
                .fill(t.surface_subtle)
                .border(1.0, t.border)
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut AppState| st.apply_template(tid))
                .child(
                    el().size(36.0, 36.0)
                        .radius(radius::MD)
                        .fill(t.surface)
                        .border(1.0, t.border)
                        .center()
                        .child(text(tpl.icon).font(ui_ty::WORKSPACE).color(t.ink)),
                )
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(3.0)
                        .child(
                            row()
                                .gap(6.0)
                                .center_y()
                                .child(
                                    text(tpl.title)
                                        .font(ui_ty::SIDEBAR_ACTIVE)
                                        .color(t.ink)
                                        .truncate(),
                                )
                                .child(
                                    el().px(6.0)
                                        .py(1.0)
                                        .radius(radius::SM)
                                        .fill(if tpl.is_database {
                                            t.blue_soft
                                        } else {
                                            t.ai_soft
                                        })
                                        .child(
                                            text(if tpl.is_database {
                                                s.locale.t("数据库", "Database")
                                            } else {
                                                s.locale.t("页面", "Page")
                                            })
                                                .font(ui_ty::MICRO)
                                                .color(if tpl.is_database {
                                                    t.blue
                                                } else {
                                                    t.ai_accent
                                                }),
                                        ),
                                ),
                        )
                        .child(
                            text(tpl.desc)
                                .font(ui_ty::MICRO)
                                .color(t.ink_muted)
                                .truncate(),
                        ),
                )
                .child(
                    el().px(10.0)
                        .py(5.0)
                        .radius(radius::SM)
                        .fill(t.surface)
                        .border(1.0, t.border)
                        .child(
                            text(s.locale.t("使用", "Use"))
                                .font(ui_ty::MICRO)
                                .color(t.ink),
                        ),
                ),
        );
    }

    let modal = col()
        .key("templates-modal")
        .w_full()
        .max_w(540.0)
        .radius(radius::XL)
        .fill(t.surface)
        .border(1.0, t.border_strong)
        .box_shadow(t.popover_shadow())
        .child(
            row()
                .w_full()
                .h(46.0)
                .px(16.0)
                .gap(8.0)
                .center_y()
                .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
                .child(text("◈").font(ui_ty::WORKSPACE).color(t.blue))
                .child(
                    text(s.locale.t(
                        "内置模板库（5 套开箱即用）",
                        "Built-in Templates (5 ready to use)",
                    ))
                    .font(ui_ty::WORKSPACE)
                        .color(t.ink)
                        .grow(1.0),
                )
                .child(
                    el().key("tpl-close")
                        .size(24.0, 24.0)
                        .radius(radius::SM)
                        .center()
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.templates_open = false)
                        .child(ic(&icons::CLOSE, sz::DESK_ITEM, t.ink_muted)),
                ),
        )
        .child(cards);

    col()
        .key("tpl-backdrop")
        .w_full()
        .h_full()
        .pt(68.0)
        .px(16.0)
        .center_y()
        .fill(t.backdrop)
        .on_press(|st: &mut AppState| st.templates_open = false)
        .child(
            el().w_full()
                .max_w(540.0)
                .on_press(|_: &mut AppState| {})
                .child(modal),
        )
}

/// 可视化历史版本回滚面板（基于 SQLite `tx_journal` 事务日志，支持一键回溯用户与 AI 变更）
pub fn history_overlay(s: &AppState, t: &NotionTheme) -> El {
    let mut rows = col()
        .key("hist-list")
        .w_full()
        .max_h(380.0)
        .px(12.0)
        .py(10.0)
        .gap(6.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });

    if s.recent_tx_records.is_empty() {
        rows = rows.child(
            el().w_full().py(32.0).center().child(
                text(s.locale.t(
                    "暂无历史变更记录（编辑块或由 AI 修改页面后将自动记录快照）",
                    "No history entries yet (edits and AI changes are snapshotted automatically)",
                ))
                .font(ui_ty::CAPTION)
                .color(t.ink_muted)
                .wrap(),
            ),
        );
    } else {
        for (rec, undone) in &s.recent_tx_records {
            let tx_id = rec.id.clone();
            let is_ai = matches!(rec.source, TxSource::AiAgent { .. });
            let badge_label = match &rec.source {
                TxSource::AiAgent { .. } => "AI",
                TxSource::Sync { .. } => s.locale.t("同步", "Sync"),
                TxSource::User => s.locale.t("编辑", "Edit"),
            };
            let status_suffix = if *undone {
                s.locale.t(" · 已撤销", " · Undone")
            } else {
                ""
            };
            let summary = if rec.summary.trim().is_empty() {
                s.locale.t("未命名变更", "Untitled change").to_string()
            } else {
                format!("{}{}", rec.summary, status_suffix)
            };

            rows = rows.child(
                row()
                    .key(format!("hist-row-{}", rec.id))
                    .w_full()
                    .px(10.0)
                    .py(8.0)
                    .gap(8.0)
                    .center_y()
                    .radius(radius::MD)
                    .fill(t.surface_subtle)
                    .border(1.0, t.border)
                    .hover(t.hover)
                    .child(
                        el().px(6.0)
                            .py(2.0)
                            .radius(radius::XS)
                            .fill(if is_ai { t.ai_soft } else { t.blue_soft })
                            .child(
                                text(badge_label)
                                    .font(ui_ty::MICRO)
                                    .color(if is_ai { t.ai_accent } else { t.blue }),
                            ),
                    )
                    .child(
                        text(summary)
                            .font(ui_ty::SIDEBAR_ITEM)
                            .color(if *undone { t.ink_muted } else { t.ink })
                            .truncate()
                            .grow(1.0)
                            .shrink(),
                    )
                    .child(
                        el().key(format!("hist-restore-{}", rec.id))
                            .px(9.0)
                            .py(4.0)
                            .radius(radius::SM)
                            .fill(t.surface)
                            .border(1.0, t.border_strong)
                            .hover(t.active)
                            .cursor(Cursor::Pointer)
                            .on_press(move |st: &mut AppState| {
                                st.restore_tx_record(&tx_id);
                            })
                            .child(
                                text(s.locale.t("回滚至此变更前", "Restore Before"))
                                    .font(ui_ty::MICRO)
                                    .color(t.ink),
                            ),
                    ),
            );
        }
    }

    let modal = col()
        .key("history-modal")
        .w_full()
        .max_w(520.0)
        .radius(radius::XL)
        .fill(t.surface)
        .border(1.0, t.border_strong)
        .box_shadow(t.popover_shadow())
        .child(
            row()
                .w_full()
                .h(44.0)
                .px(16.0)
                .gap(8.0)
                .center_y()
                .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
                .child(text("↺").font(ui_ty::WORKSPACE).color(t.blue))
                .child(
                    text(s.locale.t("版本历史与回滚", "Version History & Rollback"))
                        .font(ui_ty::WORKSPACE)
                        .color(t.ink)
                        .grow(1.0),
                )
                .child(
                    el().key("hist-close")
                        .size(24.0, 24.0)
                        .radius(radius::SM)
                        .center()
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.history_open = false)
                        .child(ic(&icons::CLOSE, sz::DESK_ITEM, t.ink_muted)),
                ),
        )
        .child(rows);

    col()
        .key("hist-backdrop")
        .w_full()
        .h_full()
        .pt(76.0)
        .px(16.0)
        .center_y()
        .fill(t.backdrop)
        .on_press(|st: &mut AppState| st.history_open = false)
        .child(
            el().w_full()
                .max_w(520.0)
                .on_press(|_: &mut AppState| {})
                .child(modal),
        )
}


