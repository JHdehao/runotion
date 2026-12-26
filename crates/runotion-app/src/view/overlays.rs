//! Notion 经典浮层：`⌘K` 全局搜索面板、右上角 `•••` 页面样式面板、回收站面板

use crate::i18n::Locale;
use crate::state::{AppState, PageMenuState, PagePeekState, SettingsTab, TabTarget};
use crate::theme::{NotionTheme, ThemeMode, radius, ui_ty};
use crate::view::icons::{self, ic, sz};
use crate::viewport::LayoutMetrics;
use rune::{Cursor, Drag, El, Phase, ScrollSpec, Tx, col, el, row, text, text_input};
use runotion_agent::{ProviderKind, ReasoningEffort};
use runotion_core::{BUILTIN_TEMPLATES, FontFamily, Id};

fn effort_label(effort: ReasoningEffort, locale: Locale) -> &'static str {
    match effort {
        ReasoningEffort::Off => locale.t("关闭", "Off"),
        ReasoningEffort::Low => locale.t("低", "Low"),
        ReasoningEffort::Medium => locale.t("中", "Medium"),
        ReasoningEffort::High => locale.t("高", "High"),
    }
}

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
                        st.palette_open = false;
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
                                    .on_edit(|st: &mut AppState| &mut st.palette_query)
                                    .on_submit(|st: &mut AppState, _tx| {
                                        if let Some(hit) = st.palette_hits.get(st.palette_idx).cloned() {
                                            st.palette_open = false;
                                            st.select_page(&hit.page_id);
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
                            .on_press(|st: &mut AppState| st.palette_open = false)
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
                        .on_edit(|st: &mut AppState| &mut st.palette_query)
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

fn toggle_row(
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
                    .child(
                        el().key(format!("tr-del-{}", p.id))
                            .px(8.0)
                            .py(3.0)
                            .radius(radius::SM)
                            .fill(t.danger_soft)
                            .cursor(Cursor::Pointer)
                            .on_press(move |st: &mut AppState| st.purge_page(&pid_d))
                            .child(
                                text(s.locale.t("永久删", "Delete Forever"))
                                    .font(ui_ty::MICRO)
                                    .color(t.danger),
                            ),
                    ),
            );
        }
    }

    let modal = col()
        .w(420.0)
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
                        .on_press(|st: &mut AppState| st.trash_open = false)
                        .child(ic(&icons::CLOSE, sz::DESK_ITEM, t.ink_muted)),
                ),
        )
        .child(rows);

    col()
        .key("tr-backdrop")
        .w_full()
        .h_full()
        .pt(96.0)
        .center_y()
        .fill(t.backdrop)
        .on_press(|st: &mut AppState| st.trash_open = false)
        .child(el().on_press(|_: &mut AppState| {}).child(modal))
}

/// AI 模型与代理设置浮层（预设切换、端点/模型/密钥编辑、Agentic 写库开关）
pub fn ai_settings_overlay(s: &AppState, t: &NotionTheme) -> El {
    let draft = &s.ai_settings;
    let is_local = draft.provider == ProviderKind::OpenAiCompat
        && (draft.base_url.text.contains("127.0.0.1") || draft.base_url.text.contains("localhost"));
    let is_anthropic = draft.provider == ProviderKind::Anthropic;
    let is_openai = !is_local && !is_anthropic;

    let mut body = col()
        .w_full()
        .px(16.0)
        .py(14.0)
        .gap(12.0)
        .child(
            text(s.locale.t("快捷预设", "Quick Presets"))
                .font(ui_ty::MICRO)
                .color(t.ink_muted),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(preset_card(
                    "ai-preset-local",
                    s.locale.t("本地模型", "Local LLM"),
                    "Ollama / vLLM / llama.cpp",
                    is_local,
                    t,
                    |st| st.apply_ai_preset("local"),
                ))
                .child(preset_card(
                    "ai-preset-openai",
                    s.locale.t("OpenAI 兼容", "OpenAI Compatible"),
                    "Chat Completions",
                    is_openai,
                    t,
                    |st| st.apply_ai_preset("openai"),
                ))
                .child(preset_card(
                    "ai-preset-anthropic",
                    "Anthropic",
                    "Claude Messages",
                    is_anthropic,
                    t,
                    |st| st.apply_ai_preset("anthropic"),
                )),
        )
        .child(settings_field(
            "ai-set-label",
            s.locale.t("显示名称", "Display Name"),
            s.locale.t("例如：Local LLM", "e.g. Local LLM"),
            &draft.label,
            t,
            |st| &mut st.ai_settings.label,
        ))
        .child(settings_field(
            "ai-set-url",
            "API Base URL",
            "http://127.0.0.1:11434/v1",
            &draft.base_url,
            t,
            |st| &mut st.ai_settings.base_url,
        ))
        .child(settings_field(
            "ai-set-model",
            s.locale.t("模型 ID", "Model ID"),
            "qwen2.5:14b",
            &draft.model,
            t,
            |st| &mut st.ai_settings.model,
        ))
        .child(settings_field(
            "ai-set-key",
            s.locale.t("API Key（本地模型可留空）", "API Key (optional locally)"),
            "sk-...",
            &draft.api_key,
            t,
            |st| &mut st.ai_settings.api_key,
        ))
        .child(el().w_full().h(1.0).fill(t.divider))
        .child(toggle_row(
            "ai-set-writes",
            s.locale.t(
                "允许 AI 自主修改页面（支持 ⌘Z 撤销）",
                "Allow AI to edit pages (⌘Z to undo)",
            ),
            draft.allow_writes,
            t,
            |st| {
                st.ai_settings.allow_writes = !st.ai_settings.allow_writes;
            },
        ));

    if let Some(err) = &draft.error_msg {
        body = body.child(
            el().key("ai-settings-err")
                .w_full()
                .px(10.0)
                .py(7.0)
                .radius(radius::SM)
                .fill(t.danger_soft)
                .child(text(err.as_str()).font(ui_ty::MICRO).color(t.danger).wrap()),
        );
    }

    let footer = row()
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(8.0)
        .center_y()
        .border_sides([1.0, 0.0, 0.0, 0.0], t.border)
        .child(
            text(match draft.provider {
                ProviderKind::OpenAiCompat => s
                    .locale
                    .t("协议：OpenAI 兼容 SSE", "Protocol: OpenAI-compatible SSE"),
                ProviderKind::Anthropic => s
                    .locale
                    .t("协议：Anthropic Messages SSE", "Protocol: Anthropic Messages SSE"),
            })
            .font(ui_ty::MICRO)
            .color(t.ink_muted)
            .grow(1.0),
        )
        .child(
            el().key("ai-settings-cancel")
                .h(30.0)
                .px(12.0)
                .radius(radius::MD)
                .center()
                .fill(t.surface_subtle)
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| st.ai_settings_open = false)
                .child(
                    text(s.locale.t("取消", "Cancel"))
                        .font(ui_ty::BTN)
                        .color(t.ink_secondary),
                ),
        )
        .child(
            el().key("ai-settings-save")
                .h(30.0)
                .px(14.0)
                .radius(radius::MD)
                .center()
                .fill(t.ai_accent)
                .hover(t.ai_accent_hover)
                .cursor(Cursor::Pointer)
                .on_press(|st: &mut AppState| st.save_ai_settings())
                .child(
                    text(s.locale.t("保存并生效", "Save & Apply"))
                        .font(ui_ty::BTN)
                        .color(t.ai_on_accent),
                ),
        );

    let modal = col()
        .key("ai-settings-modal")
        .w_full()
        .max_w(468.0)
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
                .child(ic(&icons::SPARKLE, 18.0, t.ai_accent))
                .child(
                    text(s.locale.t("AI 模型与代理设置", "AI Model & API Settings"))
                        .font(ui_ty::WORKSPACE)
                        .color(t.ink)
                        .grow(1.0),
                )
                .child(
                    el().key("ai-settings-close")
                        .size(24.0, 24.0)
                        .radius(radius::SM)
                        .center()
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.ai_settings_open = false)
                        .child(ic(&icons::CLOSE, sz::DESK_ITEM, t.ink_muted)),
                ),
        )
        .child(body)
        .child(footer);

    col()
        .key("ai-settings-backdrop")
        .w_full()
        .h_full()
        .pt(68.0)
        .px(16.0)
        .center_y()
        .fill(t.backdrop)
        .on_press(|st: &mut AppState| st.ai_settings_open = false)
        .child(
            el().w_full()
                .max_w(468.0)
                .on_press(|_: &mut AppState| {})
                .child(modal),
        )
}

fn preset_card(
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

fn settings_field(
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

/// Phase 4：Markdown / Notion 导入 + Tailscale 多端同步设置浮层
pub fn import_sync_overlay(s: &AppState, t: &NotionTheme) -> El {
    let mut sync_sec = col()
        .w_full()
        .gap(10.0)
        .child(
            row()
                .w_full()
                .center_y()
                .child(
                    text(s.locale.t(
                        "Local-First Tailscale 多端同步（runotion-syncd）",
                        "Local-First Tailscale Sync (runotion-syncd)",
                    ))
                    .font(ui_ty::SIDEBAR_ACTIVE)
                    .color(t.ink)
                    .grow(1.0),
                )
                .child(
                    el().px(8.0)
                        .py(2.0)
                        .radius(radius::PILL)
                        .fill(t.blue_soft)
                        .child(
                            text(match s.locale {
                                Locale::ZhCn => format!("待同步 {} 条", s.sync_pending_count),
                                Locale::EnUs => format!("{} pending", s.sync_pending_count),
                            })
                            .font(ui_ty::MICRO)
                            .color(t.blue),
                        ),
                ),
        )
        .child(settings_field(
            "sync-endpoint-input",
            s.locale
                .t("家主机 / Tailscale 同步地址", "Sync Server / Tailscale Address"),
            "http://100.x.y.z:8788",
            &s.sync_endpoint_edit,
            t,
            |st| &mut st.sync_endpoint_edit,
        ))
        .child(settings_field(
            "sync-token-input",
            s.locale
                .t("共享同步 Token（可选）", "Shared Sync Token (optional)"),
            s.locale
                .t("与 RUNOTION_SYNCD_TOKEN 一致", "Same as RUNOTION_SYNCD_TOKEN"),
            &s.sync_token_edit,
            t,
            |st| &mut st.sync_token_edit,
        ))
        .child(toggle_row(
            "sync-auto-toggle",
            s.locale
                .t("自动后台同步", "Auto-Sync in Background"),
            s.auto_sync_enabled,
            t,
            |st| st.toggle_auto_sync(),
        ))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text(match s.locale {
                        Locale::ZhCn => format!("设备 ID：{}", s.sync_config.device_id),
                        Locale::EnUs => format!("Device ID: {}", s.sync_config.device_id),
                    })
                    .font(ui_ty::MICRO)
                    .color(t.ink_muted)
                    .grow(1.0),
                )
                .child(
                    el().key("sync-save-btn")
                        .h(28.0)
                        .px(10.0)
                        .radius(radius::SM)
                        .center()
                        .fill(t.surface_subtle)
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.save_sync_config())
                        .child(
                            text(s.locale.t("保存配置", "Save Config"))
                                .font(ui_ty::MICRO)
                                .color(t.ink),
                        ),
                )
                .child(
                    el().key("sync-now-btn")
                        .h(28.0)
                        .px(12.0)
                        .radius(radius::SM)
                        .center()
                        .fill(if s.sync_in_progress {
                            t.border_strong
                        } else {
                            t.blue
                        })
                        .hover(if s.sync_in_progress {
                            t.border_strong
                        } else {
                            t.blue_hover
                        })
                        .cursor(if s.sync_in_progress {
                            Cursor::Default
                        } else {
                            Cursor::Pointer
                        })
                        .on_press(|st: &mut AppState| {
                            if !st.sync_in_progress {
                                st.run_sync_now();
                            }
                        })
                        .child(
                            text(if s.sync_in_progress {
                                s.locale.t("同步中…", "Syncing…")
                            } else {
                                s.locale.t("↻ 立即同步", "↻ Sync Now")
                            })
                            .font(ui_ty::MICRO)
                            .color(t.ink_inverse),
                        ),
                ),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    el().key("sync-export-backup")
                        .h(28.0)
                        .px(10.0)
                        .radius(radius::SM)
                        .center()
                        .fill(t.surface_subtle)
                        .border(1.0, t.border)
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| match st.export_local_backup() {
                            Ok(path) => {
                                let msg = match st.locale {
                                    Locale::ZhCn => {
                                        format!("已导出本地备份：{}", path.display())
                                    }
                                    Locale::EnUs => {
                                        format!("Local backup exported: {}", path.display())
                                    }
                                };
                                st.status_toast = Some(msg.clone());
                                st.sync_status = Some(msg);
                            }
                            Err(e) => {
                                st.sync_status = Some(match st.locale {
                                    Locale::ZhCn => format!("导出备份失败：{e}"),
                                    Locale::EnUs => format!("Backup export failed: {e}"),
                                });
                            }
                        })
                        .child(
                            text(s.locale.t("导出本地备份", "Export Local Backup"))
                                .font(ui_ty::MICRO)
                                .color(t.ink),
                        ),
                )
                .child(el().grow(1.0))
                .child(
                    text("Runotion v0.1.0")
                        .font(ui_ty::MICRO)
                        .color(t.ink_muted),
                ),
        );

    if let Some(msg) = &s.sync_status {
        sync_sec = sync_sec.child(
            el().w_full()
                .px(10.0)
                .py(6.0)
                .radius(radius::SM)
                .fill(t.surface_subtle)
                .child(text(msg.as_str()).font(ui_ty::MICRO).color(t.ink_secondary).wrap()),
        );
    }

    let mut import_sec = col()
        .w_full()
        .gap(10.0)
        .child(
            text(s.locale.t(
                "Markdown / Notion 导出导入",
                "Markdown / Notion Import",
            ))
            .font(ui_ty::SIDEBAR_ACTIVE)
                .color(t.ink),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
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
                            text_input(&s.import_path_edit, ui_ty::CAPTION)
                                .key("import-path-input")
                                .label(s.locale.t("导入路径", "Import Path"))
                                .placeholder(
                                    s.locale.t(
                                        "本地 .md / .csv 文件或 Notion 导出文件夹路径",
                                        "Local .md / .csv file or Notion export folder path",
                                    ),
                                    t.ink_placeholder,
                                )
                                .color(t.ink)
                                .w_full()
                                .on_edit(|st: &mut AppState| &mut st.import_path_edit)
                                .on_submit(|st: &mut AppState, _tx| st.run_import_from_path()),
                        ),
                )
                .child(
                    el().key("import-path-btn")
                        .h(30.0)
                        .px(12.0)
                        .radius(radius::MD)
                        .center()
                        .fill(t.surface_subtle)
                        .border(1.0, t.border)
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.run_import_from_path())
                        .child(
                            text(s.locale.t("导入路径", "Import Path"))
                                .font(ui_ty::MICRO)
                                .color(t.ink),
                        ),
                ),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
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
                            text_input(&s.import_md_edit, ui_ty::CAPTION)
                                .key("import-md-input")
                                .label(s.locale.t("粘贴 Markdown", "Paste Markdown"))
                                .placeholder(
                                    s.locale.t(
                                        "或直接粘贴 Markdown 片段（支持标题/待办/代码）",
                                        "Or paste Markdown (headings, todos, code)",
                                    ),
                                    t.ink_placeholder,
                                )
                                .color(t.ink)
                                .w_full()
                                .on_edit(|st: &mut AppState| &mut st.import_md_edit),
                        ),
                )
                .child(
                    el().key("import-md-btn")
                        .h(30.0)
                        .px(12.0)
                        .radius(radius::MD)
                        .center()
                        .fill(t.ai_soft)
                        .hover(t.ai_badge_bg)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.run_import_from_markdown())
                        .child(
                            text(s.locale.t("导入正文", "Import Text"))
                                .font(ui_ty::MICRO)
                                .color(t.ai_accent),
                        ),
                ),
        );

    if let Some(msg) = &s.import_status {
        import_sec = import_sec.child(
            el().w_full()
                .px(10.0)
                .py(6.0)
                .radius(radius::SM)
                .fill(t.surface_subtle)
                .child(text(msg.as_str()).font(ui_ty::MICRO).color(t.ink_secondary).wrap()),
        );
    }

    let modal = col()
        .key("import-sync-modal")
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
                .child(text("⇄").font(ui_ty::WORKSPACE).color(t.blue))
                .child(
                    text(s.locale.t("多端同步与数据导入", "Sync & Import"))
                        .font(ui_ty::WORKSPACE)
                        .color(t.ink)
                        .grow(1.0),
                )
                .child(
                    el().key("import-sync-close")
                        .size(24.0, 24.0)
                        .radius(radius::SM)
                        .center()
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.import_sync_open = false)
                        .child(ic(&icons::CLOSE, sz::DESK_ITEM, t.ink_muted)),
                ),
        )
        .child(
            col()
                .w_full()
                .px(16.0)
                .py(14.0)
                .gap(16.0)
                .child(sync_sec)
                .child(el().w_full().h(1.0).fill(t.divider))
                .child(import_sec),
        );

    col()
        .key("import-sync-backdrop")
        .w_full()
        .h_full()
        .pt(56.0)
        .px(16.0)
        .center_y()
        .fill(t.backdrop)
        .on_press(|st: &mut AppState| st.import_sync_open = false)
        .child(
            el().w_full()
                .max_w(540.0)
                .on_press(|_: &mut AppState| {})
                .child(modal),
        )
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

/// 自定义侧边栏设置弹窗（控制各栏目显隐、「最近」条数与侧栏宽度，自动持久化）
pub fn sidebar_customize_overlay(s: &AppState, t: &NotionTheme) -> El {
    let prefs = &s.sidebar_prefs;

    let limit_row = row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            text(s.locale.t("「最近」显示条数", "Recent Items to Show"))
                .font(ui_ty::BTN)
                .color(t.ink)
                .grow(1.0),
        )
        .child(seg_pill(
            "sb-rec-lim-3",
            s.locale.t("3 条", "3 items"),
            prefs.recent_limit == 3,
            t,
            |st| st.update_sidebar_prefs(|p| p.recent_limit = 3),
        ))
        .child(seg_pill(
            "sb-rec-lim-5",
            s.locale.t("5 条", "5 items"),
            prefs.recent_limit == 5,
            t,
            |st| st.update_sidebar_prefs(|p| p.recent_limit = 5),
        ))
        .child(seg_pill(
            "sb-rec-lim-8",
            s.locale.t("8 条", "8 items"),
            prefs.recent_limit == 8,
            t,
            |st| st.update_sidebar_prefs(|p| p.recent_limit = 8),
        ));

    let width_row = row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            text(s.locale.t("侧边栏宽度", "Sidebar Width"))
                .font(ui_ty::BTN)
                .color(t.ink)
                .grow(1.0),
        )
        .child(seg_pill(
            "sb-w-compact",
            s.locale.t("紧凑", "Compact"),
            (prefs.width - 216.0).abs() < 4.0,
            t,
            |st| st.update_sidebar_prefs(|p| p.width = 216.0),
        ))
        .child(seg_pill(
            "sb-w-std",
            s.locale.t("标准", "Standard"),
            (prefs.width - 242.0).abs() < 4.0,
            t,
            |st| st.update_sidebar_prefs(|p| p.width = 242.0),
        ))
        .child(seg_pill(
            "sb-w-wide",
            s.locale.t("宽敞", "Wide"),
            (prefs.width - 280.0).abs() < 4.0,
            t,
            |st| st.update_sidebar_prefs(|p| p.width = 280.0),
        ));

    // 自定义板块管理（`+ 添加板块` + 已有板块列表管理）
    let mut sections_box = col()
        .w_full()
        .gap(6.0)
        .child(
            text(s.locale.t("自定义板块", "Custom Sections"))
                .font(ui_ty::SIDEBAR_SECTION)
                .color(t.ink_muted),
        )
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(
                    el().grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .px(10.0)
                        .py(6.0)
                        .radius(radius::MD)
                        .fill(t.surface_subtle)
                        .border(1.0, t.border)
                        .child(
                            text_input(&s.new_section_name, ui_ty::CAPTION)
                                .key("sbc-new-section-input")
                                .label(s.locale.t("新板块名称", "New Section Name"))
                                .placeholder(
                                    s.locale.t(
                                        "输入板块名称，例如：工作项目 / 常用工具",
                                        "Enter section name, e.g. Projects / Tools",
                                    ),
                                    t.ink_placeholder,
                                )
                                .color(t.ink)
                                .w_full()
                                .on_edit(|st: &mut AppState| &mut st.new_section_name)
                                .on_submit(|st: &mut AppState, _tx| st.add_sidebar_section()),
                        ),
                )
                .child(
                    el().key("sbc-add-section-btn")
                        .h(28.0)
                        .px(10.0)
                        .radius(radius::SM)
                        .center()
                        .fill(t.ai_accent)
                        .hover(t.ai_accent_hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.add_sidebar_section())
                        .child(
                            text(s.locale.t("+ 添加板块", "+ Add Section"))
                                .font(ui_ty::MICRO)
                                .color(t.ai_on_accent),
                        ),
                ),
        );

    for sec in &prefs.custom_sections {
        let sid_del = sec.id.clone();
        let sid_pin = sec.id.clone();
        let cur_in_sec = s
            .active_page_id
            .as_ref()
            .is_some_and(|pid| sec.page_ids.iter().any(|x| x == pid.as_str()));
        sections_box = sections_box.child(
            row()
                .key(format!("sbc-sec-item-{}", sec.id))
                .w_full()
                .h(30.0)
                .px(8.0)
                .gap(6.0)
                .center_y()
                .radius(radius::SM)
                .fill(t.surface_subtle)
                .child(
                    text(match s.locale {
                        Locale::ZhCn => format!("{}（{} 页）", sec.title, sec.page_ids.len()),
                        Locale::EnUs => format!("{} ({} pages)", sec.title, sec.page_ids.len()),
                    })
                        .font(ui_ty::CAPTION)
                        .color(t.ink)
                        .truncate()
                        .grow(1.0)
                        .shrink(),
                )
                .child(
                    el().key(format!("sbc-sec-toggle-cur-{}", sec.id))
                        .h(22.0)
                        .px(7.0)
                        .radius(radius::XS)
                        .center()
                        .fill(if cur_in_sec { t.ai_accent } else { t.surface })
                        .border(1.0, t.border)
                        .cursor(Cursor::Pointer)
                        .on_press(move |st: &mut AppState| {
                            if let Some(pid) = st.active_page_id.clone() {
                                st.toggle_page_in_section(&sid_pin, &pid);
                            }
                        })
                        .child(
                            text(if cur_in_sec {
                                s.locale.t("已收录", "Added")
                            } else {
                                s.locale.t("+ 收录当前页", "+ Add Current Page")
                            })
                                .font(ui_ty::MICRO)
                                .color(if cur_in_sec {
                                    t.ai_on_accent
                                } else {
                                    t.ink_secondary
                                }),
                        ),
                )
                .child(
                    el().key(format!("sbc-sec-del-{}", sec.id))
                        .size(20.0, 20.0)
                        .radius(radius::XS)
                        .center()
                        .hover(t.danger_soft)
                        .cursor(Cursor::Pointer)
                        .help(s.locale.t("删除板块", "Delete Section"))
                        .on_press(move |st: &mut AppState| st.delete_sidebar_section(&sid_del))
                        .child(ic(&icons::CLOSE, sz::DESK_SM, t.ink_muted)),
                ),
        );
    }

    let modal = col()
        .key("sidebar-custom-modal")
        .w_full()
        .max_w(440.0)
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
                .child(crate::view::sidebar_toggle_icon(t.ink_secondary))
                .child(
                    text(s.locale.t("自定义侧边栏", "Customize Sidebar"))
                        .font(ui_ty::WORKSPACE)
                        .color(t.ink)
                        .grow(1.0),
                )
                .child(
                    el().key("sb-custom-close")
                        .size(24.0, 24.0)
                        .radius(radius::SM)
                        .center()
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.sidebar_custom_open = false)
                        .child(ic(&icons::CLOSE, sz::DESK_ITEM, t.ink_muted)),
                ),
        )
        .child(
            col()
                .w_full()
                .px(16.0)
                .py(12.0)
                .gap(8.0)
                .child(toggle_row(
                    "sbc-quick",
                    s.locale
                        .t("显示快捷导航（搜索 / AI / 主页）", "Show Quick Nav (Search / AI / Home)"),
                    prefs.show_quick_nav,
                    t,
                    |st| {
                        st.update_sidebar_prefs(|p| p.show_quick_nav = !p.show_quick_nav);
                    },
                ))
                .child(toggle_row(
                    "sbc-recent",
                    s.locale.t("显示「最近」栏目", "Show Recent Section"),
                    prefs.show_recent,
                    t,
                    |st| {
                        st.update_sidebar_prefs(|p| p.show_recent = !p.show_recent);
                    },
                ))
                .child(toggle_row(
                    "sbc-fav",
                    s.locale.t("显示「收藏」栏目", "Show Favorites Section"),
                    prefs.show_favorites,
                    t,
                    |st| {
                        st.update_sidebar_prefs(|p| p.show_favorites = !p.show_favorites);
                    },
                ))
                .child(toggle_row(
                    "sbc-priv",
                    s.locale.t("显示「私人空间」目录", "Show Private Pages"),
                    prefs.show_private,
                    t,
                    |st| {
                        st.update_sidebar_prefs(|p| p.show_private = !p.show_private);
                    },
                ))
                .child(el().w_full().h(1.0).my(4.0).fill(t.divider))
                .child(limit_row)
                .child(width_row)
                .child(el().w_full().h(1.0).my(4.0).fill(t.divider))
                .child(sections_box),
        );

    col()
        .key("sidebar-custom-backdrop")
        .w_full()
        .h_full()
        .pt(64.0)
        .px(16.0)
        .center_y()
        .fill(t.backdrop)
        .on_press(|st: &mut AppState| st.sidebar_custom_open = false)
        .child(
            el().w_full()
                .max_w(440.0)
                .on_press(|_: &mut AppState| {})
                .child(modal),
        )
}

/// AI 模型选择与思考强度精简弹窗（由输入口模型按钮唤起，与顶栏齿轮 API 设置解耦）
pub fn ai_model_picker_overlay(s: &AppState, t: &NotionTheme) -> El {
    let cur_model = s.ai.route.model.as_str();
    let cur_effort = s.ai.route.reasoning_effort;

    let mut model_list = col().w_full().gap(4.0);
    for opt in AppState::quick_model_options() {
        let active = cur_model == opt.model;
        let opt_id = opt.id;
        let desc = match (s.locale, opt.id) {
            (Locale::ZhCn, _) => opt.desc,
            (Locale::EnUs, "local-llm") => "Local LLM · Ollama / vLLM · Offline & free",
            (Locale::EnUs, "openai-4o-mini") => "OpenAI · Fast & lightweight",
            (Locale::EnUs, "openai-o3-mini") => "OpenAI · Deep reasoning",
            (Locale::EnUs, "anthropic-sonnet") => "Anthropic · Writing & long-form",
            (Locale::EnUs, "deepseek-reasoner") => "DeepSeek · Logical reasoning",
            (Locale::EnUs, _) => opt.desc,
        };
        model_list = model_list.child(
            row()
                .key(format!("amp-m-{}", opt.id))
                .w_full()
                .px(10.0)
                .py(8.0)
                .gap(8.0)
                .center_y()
                .radius(radius::MD)
                .fill(if active {
                    t.ai_soft
                } else {
                    rune::Color::TRANSPARENT
                })
                .border(1.0, if active { t.ai_border } else { rune::Color::TRANSPARENT })
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(move |st: &mut AppState| st.select_quick_ai_model(opt_id))
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(2.0)
                        .child(text(opt.name).font(ui_ty::SIDEBAR_ACTIVE).color(t.ink))
                        .child(text(desc).font(ui_ty::MICRO).color(t.ink_muted).truncate()),
                )
                .child(
                    text(if active { "✓" } else { "" })
                        .font(ui_ty::BTN)
                        .color(t.ai_accent),
                ),
        );
    }

    let effort_bar = row()
        .w_full()
        .gap(6.0)
        .child(effort_pill(
            "amp-ef-off",
            ReasoningEffort::Off,
            cur_effort,
            t,
            s.locale,
        ))
        .child(effort_pill(
            "amp-ef-low",
            ReasoningEffort::Low,
            cur_effort,
            t,
            s.locale,
        ))
        .child(effort_pill(
            "amp-ef-med",
            ReasoningEffort::Medium,
            cur_effort,
            t,
            s.locale,
        ))
        .child(effort_pill(
            "amp-ef-high",
            ReasoningEffort::High,
            cur_effort,
            t,
            s.locale,
        ));

    let modal = col()
        .key("ai-model-picker-modal")
        .w_full()
        .max_w(380.0)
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
                .child(ic(&icons::SPARKLE, 18.0, t.ai_accent))
                .child(
                    text(s.locale.t("模型与思考强度", "Model & Reasoning"))
                        .font(ui_ty::WORKSPACE)
                        .color(t.ink)
                        .grow(1.0),
                )
                .child(
                    el().key("amp-close")
                        .size(24.0, 24.0)
                        .radius(radius::SM)
                        .center()
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.ai_model_picker_open = false)
                        .child(ic(&icons::CLOSE, sz::DESK_ITEM, t.ink_muted)),
                ),
        )
        .child(
            col()
                .w_full()
                .px(14.0)
                .py(12.0)
                .gap(12.0)
                .child(
                    col()
                        .w_full()
                        .gap(6.0)
                        .child(
                            text(s.locale.t("选择模型", "Select Model"))
                                .font(ui_ty::MICRO)
                                .color(t.ink_muted),
                        )
                        .child(model_list),
                )
                .child(el().w_full().h(1.0).fill(t.divider))
                .child(
                    col()
                        .w_full()
                        .gap(6.0)
                        .child(
                            row()
                                .w_full()
                                .center_y()
                                .child(
                                    text(s.locale.t("思考强度", "Reasoning"))
                                        .font(ui_ty::MICRO)
                                        .color(t.ink_muted)
                                        .grow(1.0),
                                )
                                .child(
                                    text(effort_label(cur_effort, s.locale))
                                        .font(ui_ty::MICRO)
                                        .color(t.ink_secondary),
                                ),
                        )
                        .child(effort_bar),
                ),
        );

    col()
        .key("ai-model-picker-backdrop")
        .w_full()
        .h_full()
        .pt(88.0)
        .px(16.0)
        .center_y()
        .fill(t.backdrop)
        .on_press(|st: &mut AppState| st.ai_model_picker_open = false)
        .child(
            el().w_full()
                .max_w(380.0)
                .on_press(|_: &mut AppState| {})
                .child(modal),
        )
}

fn effort_pill(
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

fn seg_pill(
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

/// 统一收敛「设置」中心弹窗（桌面双栏 / iOS 移动端顶部横向 Tab 自适应，清爽收纳：常规 / 侧边栏 / AI 引擎 / 同步与备份）
pub fn settings_hub_overlay(
    s: &AppState,
    t: &NotionTheme,
    m: &LayoutMetrics,
    system_dark: bool,
) -> El {
    let is_mob = m.is_mobile();
    let cur = s.settings_tab;

    let tab_btn = |key: &'static str, tab: SettingsTab, label: &str| {
        let active = cur == tab;
        el().key(key)
            .h(30.0)
            .px(10.0)
            .radius(radius::MD)
            .center_y()
            .fill(if active {
                t.active
            } else {
                rune::Color::TRANSPARENT
            })
            .hover(t.hover)
            .cursor(Cursor::Pointer)
            .on_press(move |st: &mut AppState| st.open_settings(tab))
            .child(
                text(label)
                    .font(if active {
                        ui_ty::SIDEBAR_ACTIVE
                    } else {
                        ui_ty::SIDEBAR_ITEM
                    })
                    .color(if active { t.ink } else { t.ink_secondary }),
            )
    };

    let content: El = match cur {
        SettingsTab::General => settings_general_body(s, t, system_dark),
        SettingsTab::Sidebar => settings_sidebar_body(s, t),
        SettingsTab::Ai => settings_ai_body(s, t),
        SettingsTab::Sync => settings_sync_body(s, t),
    };

    let scroll_content = col()
        .key("settings-hub-scroll")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .min_h(0.0)
        .w_full()
        .px(if is_mob { 14.0 } else { 20.0 })
        .py(16.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(content);

    let body = if is_mob {
        col()
            .w_full()
            .grow(1.0)
            .shrink()
            .min_h(0.0)
            .child(
                row()
                    .w_full()
                    .px(10.0)
                    .py(8.0)
                    .gap(4.0)
                    .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
                    .child(tab_btn(
                        "st-tab-general",
                        SettingsTab::General,
                        s.locale.t("常规", "General"),
                    ))
                    .child(tab_btn(
                        "st-tab-sidebar",
                        SettingsTab::Sidebar,
                        s.locale.t("侧边栏", "Sidebar"),
                    ))
                    .child(tab_btn(
                        "st-tab-ai",
                        SettingsTab::Ai,
                        s.locale.t("AI", "AI"),
                    ))
                    .child(tab_btn(
                        "st-tab-sync",
                        SettingsTab::Sync,
                        s.locale.t("同步", "Sync"),
                    )),
            )
            .child(scroll_content)
    } else {
        row()
            .w_full()
            .grow(1.0)
            .shrink()
            .min_h(0.0)
            .child(
                col()
                    .w(156.0)
                    .h_full()
                    .px(8.0)
                    .py(12.0)
                    .gap(3.0)
                    .fill(t.sidebar)
                    .border_sides([0.0, 1.0, 0.0, 0.0], t.border)
                    .child(tab_btn(
                        "st-tab-general",
                        SettingsTab::General,
                        s.locale.t("常规与语言", "General"),
                    ))
                    .child(tab_btn(
                        "st-tab-sidebar",
                        SettingsTab::Sidebar,
                        s.locale.t("侧边栏与板块", "Sidebar"),
                    ))
                    .child(tab_btn(
                        "st-tab-ai",
                        SettingsTab::Ai,
                        s.locale.t("AI 接口", "AI API"),
                    ))
                    .child(tab_btn(
                        "st-tab-sync",
                        SettingsTab::Sync,
                        s.locale.t("同步与备份", "Sync & Backup"),
                    )),
            )
            .child(scroll_content)
    };

    let modal_w = if is_mob {
        (m.width - 20.0).max(300.0)
    } else {
        660.0
    };
    let modal_h = if is_mob {
        (m.height - m.safe_top - m.safe_bottom - 48.0).clamp(360.0, 620.0)
    } else {
        520.0
    };

    let modal = col()
        .key("settings-hub-modal")
        .w(modal_w)
        .h(modal_h)
        .radius(radius::XL)
        .fill(t.surface)
        .border(1.0, t.border_strong)
        .box_shadow(t.popover_shadow())
        .clip_soft(0.0)
        .child(
            row()
                .w_full()
                .h(44.0)
                .px(16.0)
                .gap(8.0)
                .center_y()
                .border_sides([0.0, 0.0, 1.0, 0.0], t.border)
                .child(ic(&icons::SETTINGS, 18.0, t.ink_secondary))
                .child(
                    text(s.locale.t("设置", "Settings"))
                        .font(ui_ty::WORKSPACE)
                        .color(t.ink)
                        .grow(1.0),
                )
                .child(
                    el().key("settings-hub-close")
                        .size(26.0, 26.0)
                        .radius(radius::SM)
                        .center()
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.settings_open = false)
                        .child(ic(&icons::CLOSE, sz::DESK_ITEM, t.ink_muted)),
                ),
        )
        .child(body);

    col()
        .key("settings-hub-backdrop")
        .w_full()
        .h_full()
        .pt(if is_mob { m.safe_top + 20.0 } else { 64.0 })
        .px(10.0)
        .center_y()
        .fill(t.backdrop)
        .on_press(|st: &mut AppState| st.settings_open = false)
        .child(
            el().w(modal_w)
                .on_press(|_: &mut AppState| {})
                .child(modal),
        )
}

fn settings_general_body(s: &AppState, t: &NotionTheme, _system_dark: bool) -> El {
    col()
        .w_full()
        .gap(16.0)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text(s.locale.t("外观", "Appearance"))
                        .font(ui_ty::BTN)
                        .color(t.ink)
                        .grow(1.0),
                )
                .child(seg_pill(
                    "st-theme-light",
                    s.locale.t("浅色", "Light"),
                    s.theme_mode == ThemeMode::Light,
                    t,
                    |st| st.theme_mode = ThemeMode::Light,
                ))
                .child(seg_pill(
                    "st-theme-dark",
                    s.locale.t("深炭", "Dark"),
                    s.theme_mode == ThemeMode::Dark,
                    t,
                    |st| st.theme_mode = ThemeMode::Dark,
                ))
                .child(seg_pill(
                    "st-theme-sys",
                    s.locale.t("系统", "System"),
                    s.theme_mode == ThemeMode::System,
                    t,
                    |st| st.theme_mode = ThemeMode::System,
                )),
        )
        .child(el().w_full().h(1.0).fill(t.divider))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text(s.locale.t("语言", "Language"))
                        .font(ui_ty::BTN)
                        .color(t.ink)
                        .grow(1.0),
                )
                .child(seg_pill(
                    "st-lang-zh",
                    "中文",
                    s.locale == Locale::ZhCn,
                    t,
                    |st| st.set_locale(Locale::ZhCn),
                ))
                .child(seg_pill(
                    "st-lang-en",
                    "English",
                    s.locale == Locale::EnUs,
                    t,
                    |st| st.set_locale(Locale::EnUs),
                )),
        )
        .child(el().w_full().h(1.0).fill(t.divider))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text(s.locale.t("本地 MCP 端口", "Local MCP"))
                        .font(ui_ty::BTN)
                        .color(t.ink)
                        .grow(1.0),
                )
                .child(if let Some(ep) = &s.mcp_endpoint {
                    let ep_copy = ep.clone();
                    el().key("st-mcp-copy")
                        .h(26.0)
                        .px(8.0)
                        .radius(radius::SM)
                        .center()
                        .fill(t.surface_subtle)
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .help(s.locale.t("点击复制 MCP 端点地址", "Copy MCP endpoint"))
                        .on_press(move |st: &mut AppState, tx: &mut Tx| {
                            tx.copy(ep_copy.clone());
                            st.status_toast = Some(
                                st.locale
                                    .t("已复制 MCP 地址", "MCP endpoint copied")
                                    .to_string(),
                            );
                        })
                        .child(text(ep.as_str()).font(ui_ty::MICRO).color(t.ink_secondary))
                } else {
                    text(s.locale.t("未启用", "Inactive"))
                        .font(ui_ty::MICRO)
                        .color(t.ink_muted)
                }),
        )
        .child(el().w_full().h(1.0).fill(t.divider))
        .child(
            row()
                .w_full()
                .center_y()
                .child(
                    text(s.locale.t("版本", "Version"))
                        .font(ui_ty::BTN)
                        .color(t.ink)
                        .grow(1.0),
                )
                .child(text("Runotion v0.1.0").font(ui_ty::MICRO).color(t.ink_muted)),
        )
}

fn settings_sidebar_body(s: &AppState, t: &NotionTheme) -> El {
    let prefs = &s.sidebar_prefs;

    let limit_row = row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            text(s.locale.t("「最近」条数", "Recent Limit"))
                .font(ui_ty::BTN)
                .color(t.ink)
                .grow(1.0),
        )
        .child(seg_pill(
            "sb-rec-lim-3",
            "3",
            prefs.recent_limit == 3,
            t,
            |st| st.update_sidebar_prefs(|p| p.recent_limit = 3),
        ))
        .child(seg_pill(
            "sb-rec-lim-5",
            "5",
            prefs.recent_limit == 5,
            t,
            |st| st.update_sidebar_prefs(|p| p.recent_limit = 5),
        ))
        .child(seg_pill(
            "sb-rec-lim-8",
            "8",
            prefs.recent_limit == 8,
            t,
            |st| st.update_sidebar_prefs(|p| p.recent_limit = 8),
        ));

    let width_row = row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            text(s.locale.t("侧栏宽度", "Sidebar Width"))
                .font(ui_ty::BTN)
                .color(t.ink)
                .grow(1.0),
        )
        .child(seg_pill(
            "sb-w-compact",
            s.locale.t("紧凑", "Compact"),
            (prefs.width - 216.0).abs() < 4.0,
            t,
            |st| st.update_sidebar_prefs(|p| p.width = 216.0),
        ))
        .child(seg_pill(
            "sb-w-std",
            s.locale.t("标准", "Standard"),
            (prefs.width - 242.0).abs() < 4.0,
            t,
            |st| st.update_sidebar_prefs(|p| p.width = 242.0),
        ))
        .child(seg_pill(
            "sb-w-wide",
            s.locale.t("宽敞", "Wide"),
            (prefs.width - 280.0).abs() < 4.0,
            t,
            |st| st.update_sidebar_prefs(|p| p.width = 280.0),
        ));

    let mut sections_box = col()
        .w_full()
        .gap(6.0)
        .child(
            text(s.locale.t("自定义板块", "Custom Sections"))
                .font(ui_ty::SIDEBAR_SECTION)
                .color(t.ink_muted),
        )
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(
                    el().grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .px(10.0)
                        .py(6.0)
                        .radius(radius::MD)
                        .fill(t.surface_subtle)
                        .border(1.0, t.border)
                        .child(
                            text_input(&s.new_section_name, ui_ty::CAPTION)
                                .key("sbc-new-section-input")
                                .label(s.locale.t("新板块名称", "New Section Name"))
                                .placeholder(
                                    s.locale.t("输入板块名称…", "Section name..."),
                                    t.ink_placeholder,
                                )
                                .color(t.ink)
                                .w_full()
                                .on_edit(|st: &mut AppState| &mut st.new_section_name)
                                .on_submit(|st: &mut AppState, _tx| st.add_sidebar_section()),
                        ),
                )
                .child(
                    el().key("sbc-add-section-btn")
                        .h(28.0)
                        .px(10.0)
                        .radius(radius::SM)
                        .center()
                        .fill(t.ai_accent)
                        .hover(t.ai_accent_hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.add_sidebar_section())
                        .child(
                            text(s.locale.t("+ 添加板块", "+ Add Section"))
                                .font(ui_ty::MICRO)
                                .color(t.ai_on_accent),
                        ),
                ),
        );

    for sec in &prefs.custom_sections {
        let sid_del = sec.id.clone();
        let sid_pin = sec.id.clone();
        let cur_in_sec = s
            .active_page_id
            .as_ref()
            .is_some_and(|pid| sec.page_ids.iter().any(|x| x == pid.as_str()));
        sections_box = sections_box.child(
            row()
                .key(format!("sbc-sec-item-{}", sec.id))
                .w_full()
                .h(30.0)
                .px(8.0)
                .gap(6.0)
                .center_y()
                .radius(radius::SM)
                .fill(t.surface_subtle)
                .child(
                    text(format!("{} ({})", sec.title, sec.page_ids.len()))
                        .font(ui_ty::CAPTION)
                        .color(t.ink)
                        .truncate()
                        .grow(1.0)
                        .shrink(),
                )
                .child(
                    el().key(format!("sbc-sec-toggle-cur-{}", sec.id))
                        .h(22.0)
                        .px(7.0)
                        .radius(radius::XS)
                        .center()
                        .fill(if cur_in_sec { t.ai_accent } else { t.surface })
                        .border(1.0, t.border)
                        .cursor(Cursor::Pointer)
                        .on_press(move |st: &mut AppState| {
                            if let Some(pid) = st.active_page_id.clone() {
                                st.toggle_page_in_section(&sid_pin, &pid);
                            }
                        })
                        .child(
                            text(if cur_in_sec {
                                s.locale.t("已收录", "Added")
                            } else {
                                s.locale.t("+ 收录当前页", "+ Pin Current")
                            })
                            .font(ui_ty::MICRO)
                            .color(if cur_in_sec {
                                t.ai_on_accent
                            } else {
                                t.ink_secondary
                            }),
                        ),
                )
                .child(
                    el().key(format!("sbc-sec-del-{}", sec.id))
                        .size(20.0, 20.0)
                        .radius(radius::XS)
                        .center()
                        .hover(t.danger_soft)
                        .cursor(Cursor::Pointer)
                        .on_press(move |st: &mut AppState| st.delete_sidebar_section(&sid_del))
                        .child(ic(&icons::CLOSE, sz::DESK_SM, t.ink_muted)),
                ),
        );
    }

    col()
        .w_full()
        .gap(8.0)
        .child(toggle_row(
            "sbc-quick",
            s.locale.t("快捷导航（搜索 / AI / 主页）", "Quick Nav"),
            prefs.show_quick_nav,
            t,
            |st| st.update_sidebar_prefs(|p| p.show_quick_nav = !p.show_quick_nav),
        ))
        .child(toggle_row(
            "sbc-recent",
            s.locale.t("「最近」栏目", "Recent"),
            prefs.show_recent,
            t,
            |st| st.update_sidebar_prefs(|p| p.show_recent = !p.show_recent),
        ))
        .child(toggle_row(
            "sbc-fav",
            s.locale.t("「收藏」栏目", "Favorites"),
            prefs.show_favorites,
            t,
            |st| st.update_sidebar_prefs(|p| p.show_favorites = !p.show_favorites),
        ))
        .child(toggle_row(
            "sbc-priv",
            s.locale.t("「私人空间」目录", "Private"),
            prefs.show_private,
            t,
            |st| st.update_sidebar_prefs(|p| p.show_private = !p.show_private),
        ))
        .child(el().w_full().h(1.0).my(4.0).fill(t.divider))
        .child(limit_row)
        .child(width_row)
        .child(el().w_full().h(1.0).my(4.0).fill(t.divider))
        .child(sections_box)
}

fn settings_ai_body(s: &AppState, t: &NotionTheme) -> El {
    let draft = &s.ai_settings;
    let is_openai = draft.provider == ProviderKind::OpenAiCompat;
    let mut body = col()
        .w_full()
        .gap(10.0)
        .child(
            row()
                .w_full()
                .gap(6.0)
                .child(seg_pill(
                    "ais-pre-local",
                    s.locale.t("本地模型", "Local LLM"),
                    false,
                    t,
                    |st| st.apply_ai_preset("local"),
                ))
                .child(seg_pill("ais-pre-openai", "OpenAI", false, t, |st| {
                    st.apply_ai_preset("openai");
                }))
                .child(seg_pill("ais-pre-anthropic", "Anthropic", false, t, |st| {
                    st.apply_ai_preset("anthropic");
                })),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(seg_pill(
                    "ais-prov-openai",
                    s.locale.t("OpenAI 兼容", "OpenAI Compat"),
                    is_openai,
                    t,
                    |st| st.ai_settings.provider = ProviderKind::OpenAiCompat,
                ))
                .child(seg_pill(
                    "ais-prov-anthropic",
                    "Anthropic",
                    !is_openai,
                    t,
                    |st| st.ai_settings.provider = ProviderKind::Anthropic,
                )),
        )
        .child(settings_field(
            "ais-url-input",
            "Base URL",
            "http://127.0.0.1:11434/v1",
            &draft.base_url,
            t,
            |st| &mut st.ai_settings.base_url,
        ))
        .child(settings_field(
            "ais-model-input",
            s.locale.t("模型 ID", "Model ID"),
            "qwen2.5:14b",
            &draft.model,
            t,
            |st| &mut st.ai_settings.model,
        ))
        .child(settings_field(
            "ais-key-input",
            s.locale.t("API Key（本地可留空）", "API Key (optional locally)"),
            "sk-...",
            &draft.api_key,
            t,
            |st| &mut st.ai_settings.api_key,
        ))
        .child(toggle_row(
            "ais-writes-toggle",
            s.locale.t("允许 AI 直接修改页面", "Allow AI to edit pages"),
            draft.allow_writes,
            t,
            |st| st.ai_settings.allow_writes = !st.ai_settings.allow_writes,
        ));

    if let Some(err) = &draft.error_msg {
        body = body.child(
            el().w_full()
                .px(10.0)
                .py(6.0)
                .radius(radius::SM)
                .fill(t.danger_soft)
                .child(text(err.as_str()).font(ui_ty::MICRO).color(t.danger).wrap()),
        );
    }

    body.child(
        row()
            .w_full()
            .pt(4.0)
            .child(el().grow(1.0))
            .child(
                el().key("ai-settings-save")
                    .h(30.0)
                    .px(14.0)
                    .radius(radius::MD)
                    .center()
                    .fill(t.ai_accent)
                    .hover(t.ai_accent_hover)
                    .cursor(Cursor::Pointer)
                    .on_press(|st: &mut AppState| {
                        st.save_ai_settings();
                        if st.ai_settings.error_msg.is_none() {
                            st.settings_open = false;
                        }
                    })
                    .child(
                        text(s.locale.t("保存并生效", "Save"))
                            .font(ui_ty::BTN)
                            .color(t.ai_on_accent),
                    ),
            ),
    )
}

fn settings_sync_body(s: &AppState, t: &NotionTheme) -> El {
    let mut sync_sec = col()
        .w_full()
        .gap(10.0)
        .child(settings_field(
            "sync-endpoint-input",
            s.locale.t("同步地址（家主机 / Tailscale）", "Sync Endpoint"),
            "http://100.x.y.z:8788",
            &s.sync_endpoint_edit,
            t,
            |st| &mut st.sync_endpoint_edit,
        ))
        .child(settings_field(
            "sync-token-input",
            s.locale.t("同步 Token（可选）", "Sync Token (Optional)"),
            "RUNOTION_SYNCD_TOKEN",
            &s.sync_token_edit,
            t,
            |st| &mut st.sync_token_edit,
        ))
        .child(toggle_row(
            "sync-auto-toggle",
            s.locale.t("自动同步", "Auto Sync"),
            s.auto_sync_enabled,
            t,
            |st| st.toggle_auto_sync(),
        ))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    el().key("sync-export-backup")
                        .h(28.0)
                        .px(10.0)
                        .radius(radius::SM)
                        .center()
                        .fill(t.surface_subtle)
                        .border(1.0, t.border)
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| {
                            let _ = st.export_local_backup();
                        })
                        .child(
                            text(s.locale.t("导出备份", "Export Backup"))
                                .font(ui_ty::MICRO)
                                .color(t.ink),
                        ),
                )
                .child(el().grow(1.0))
                .child(
                    el().key("sync-save-btn")
                        .h(28.0)
                        .px(10.0)
                        .radius(radius::SM)
                        .center()
                        .fill(t.surface_subtle)
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.save_sync_config())
                        .child(text(s.locale.t("保存", "Save")).font(ui_ty::MICRO).color(t.ink)),
                )
                .child(
                    el().key("sync-now-btn")
                        .h(28.0)
                        .px(12.0)
                        .radius(radius::SM)
                        .center()
                        .fill(if s.sync_in_progress {
                            t.surface_subtle
                        } else {
                            t.ai_accent
                        })
                        .hover(if s.sync_in_progress {
                            t.surface_subtle
                        } else {
                            t.ai_accent_hover
                        })
                        .cursor(if s.sync_in_progress {
                            Cursor::Default
                        } else {
                            Cursor::Pointer
                        })
                        .on_press(|st: &mut AppState| {
                            if !st.sync_in_progress {
                                st.run_sync_now();
                            }
                        })
                        .child(
                            text(if s.sync_in_progress {
                                s.locale.t("同步中…", "Syncing...")
                            } else {
                                s.locale.t("↻ 立即同步", "↻ Sync Now")
                            })
                            .font(ui_ty::MICRO)
                            .color(if s.sync_in_progress {
                                t.ink_muted
                            } else {
                                t.ai_on_accent
                            }),
                        ),
                ),
        );

    if let Some(msg) = &s.sync_status {
        sync_sec = sync_sec.child(
            el().w_full()
                .px(10.0)
                .py(6.0)
                .radius(radius::SM)
                .fill(t.surface_subtle)
                .child(text(msg.as_str()).font(ui_ty::MICRO).color(t.ink_secondary).wrap()),
        );
    }

    let mut import_sec = col()
        .w_full()
        .gap(8.0)
        .child(
            text(s.locale.t("导入 Markdown / Notion CSV", "Import Markdown / CSV"))
                .font(ui_ty::SIDEBAR_SECTION)
                .color(t.ink_muted),
        )
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(
                    el().grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .px(10.0)
                        .py(6.0)
                        .radius(radius::MD)
                        .fill(t.surface_subtle)
                        .border(1.0, t.border)
                        .child(
                            text_input(&s.import_path_edit, ui_ty::CAPTION)
                                .key("import-path-input")
                                .label(s.locale.t("导入路径", "Import Path"))
                                .placeholder(
                                    s.locale.t("本地 .md / .csv 或文件夹路径", ".md / .csv or folder path"),
                                    t.ink_placeholder,
                                )
                                .color(t.ink)
                                .w_full()
                                .on_edit(|st: &mut AppState| &mut st.import_path_edit)
                                .on_submit(|st: &mut AppState, _tx| st.run_import_from_path()),
                        ),
                )
                .child(
                    el().key("import-path-btn")
                        .h(28.0)
                        .px(10.0)
                        .radius(radius::SM)
                        .center()
                        .fill(t.surface_subtle)
                        .border(1.0, t.border)
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState| st.run_import_from_path())
                        .child(text(s.locale.t("导入", "Import")).font(ui_ty::MICRO).color(t.ink)),
                ),
        );

    if let Some(msg) = &s.import_status {
        import_sec = import_sec.child(
            el().w_full()
                .px(10.0)
                .py(6.0)
                .radius(radius::SM)
                .fill(t.surface_subtle)
                .child(text(msg.as_str()).font(ui_ty::MICRO).color(t.ink_secondary).wrap()),
        );
    }

    col()
        .w_full()
        .gap(14.0)
        .child(sync_sec)
        .child(el().w_full().h(1.0).fill(t.divider))
        .child(import_sec)
}
