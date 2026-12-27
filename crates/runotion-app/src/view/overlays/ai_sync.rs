//! AI 模型设置、快捷模型切换、以及导入与同步浮层

use super::{
    effort_label, effort_pill, keychain_status_badge, preset_card, secret_field,
    secret_placeholder, settings_field, toggle_row,
};
use crate::i18n::Locale;
use crate::state::keychain;
use crate::state::AppState;
use crate::theme::{NotionTheme, radius, ui_ty};
use crate::view::icons::{self, ic, sz};
use crate::viewport::LayoutMetrics;
use rune::{Cursor, El, FileDialogOptions, ScrollSpec, Tx, col, el, row, text, text_input};
use runotion_agent::{ProviderKind, ReasoningEffort};

/// AI 模型与代理设置浮层（预设切换、端点/模型/密钥编辑、Agentic 写库开关）
pub fn ai_settings_overlay(s: &AppState, t: &NotionTheme, m: &LayoutMetrics) -> El {
    let draft = &s.ai_settings;
    let is_local = draft.provider == ProviderKind::OpenAiCompat
        && keychain::is_local_endpoint(&draft.base_url.text);
    let is_anthropic = draft.provider == ProviderKind::Anthropic;
    let draft_endpoint = keychain::endpoint_for(draft.provider, &draft.base_url.text);
    let saved_key = if draft_endpoint == keychain::route_key_endpoint(&s.ai.route) {
        s.ai.route.api_key.as_deref().filter(|k| !k.is_empty())
    } else {
        None
    };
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
        .child(secret_field(
            "ai-set-key",
            s.locale.t("API Key（本地模型可留空）", "API Key (optional locally)"),
            secret_placeholder(s.locale, saved_key, "sk-..."),
            &draft.api_key,
            s.ai_key_revealed,
            t,
            s.locale,
            |st| &mut st.ai_settings.api_key,
            |st: &mut AppState| st.ai_key_revealed = !st.ai_key_revealed,
        ))
        .child(keychain_status_badge(s, t))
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

    let avail_h = (m.height - m.safe_top - m.bottom_clearance() - 32.0).max(0.0);
    let modal_max_h = avail_h.min(680.0);
    let body_max_h = (modal_max_h - 104.0).max(48.0);
    let modal = col()
        .key("ai-settings-modal")
        .w_full()
        .max_w(468.0)
        .max_h(modal_max_h)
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
        .child(
            col()
                .key("ai-settings-body-scroll")
                .w_full()
                .max_h(body_max_h)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(body),
        )
        .child(footer);

    col()
        .key("ai-settings-backdrop")
        .w_full()
        .h_full()
        .pt(if m.is_mobile() {
            m.safe_top + 16.0
        } else {
            68.0
        })
        .pb(m.bottom_clearance())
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


/// Phase 4：Markdown / Notion 导入 + Tailscale 多端同步设置浮层
pub fn import_sync_overlay(s: &AppState, t: &NotionTheme, m: &LayoutMetrics) -> El {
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
        .child(secret_field(
            "sync-token-input",
            s.locale
                .t("共享同步 Token（可选）", "Shared Sync Token (optional)"),
            secret_placeholder(
                s.locale,
                Some(s.sync_config.token.as_str()),
                s.locale
                    .t("与 RUNOTION_SYNCD_TOKEN 一致", "Same as RUNOTION_SYNCD_TOKEN"),
            ),
            &s.sync_token_edit,
            s.sync_token_revealed,
            t,
            s.locale,
            |st| &mut st.sync_token_edit,
            |st: &mut AppState| st.sync_token_revealed = !st.sync_token_revealed,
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
                        .on_press(|st: &mut AppState| st.export_local_backup_with_feedback())
                        .child(
                            text(s.locale.t("导出本地备份", "Export Local Backup"))
                                .font(ui_ty::MICRO)
                                .color(t.ink),
                        ),
                )
                .child(
                    el().key("sync-export-markdown")
                        .h(28.0)
                        .px(10.0)
                        .radius(radius::SM)
                        .center()
                        .fill(t.surface_subtle)
                        .border(1.0, t.border)
                        .hover(t.hover)
                        .cursor(Cursor::Pointer)
                        .on_press(|st: &mut AppState, tx: &mut Tx| {
                            let opts = FileDialogOptions {
                                title: st
                                    .locale
                                    .t(
                                        "选择 Markdown 全库导出目录",
                                        "Choose Markdown Export Folder",
                                    )
                                    .to_string(),
                                ..Default::default()
                            };
                            tx.open_folder(opts, |st: &mut AppState, res, _| {
                                st.handle_export_markdown_dialog_result(res);
                            });
                        })
                        .child(
                            text(s.locale.t("导出 Markdown 文件夹", "Export Markdown Folder"))
                                .font(ui_ty::MICRO)
                                .color(t.ink),
                        ),
                )
                .child(el().grow(1.0))
                .child(
                    text(concat!("Runotion v", env!("CARGO_PKG_VERSION")))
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

    let avail_h = (m.height - m.safe_top - m.bottom_clearance() - 32.0).max(0.0);
    let modal_max_h = avail_h.min(680.0);
    let body_max_h = (modal_max_h - 46.0).max(60.0);
    let modal = col()
        .key("import-sync-modal")
        .w_full()
        .max_w(540.0)
        .max_h(modal_max_h)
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
                .key("import-sync-body-scroll")
                .w_full()
                .max_h(body_max_h)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(
                    col()
                        .w_full()
                        .px(16.0)
                        .py(14.0)
                        .gap(16.0)
                        .child(sync_sec)
                        .child(el().w_full().h(1.0).fill(t.divider))
                        .child(import_sec),
                ),
        );

    col()
        .key("import-sync-backdrop")
        .w_full()
        .h_full()
        .pt(if m.is_mobile() {
            m.safe_top + 16.0
        } else {
            56.0
        })
        .pb(m.bottom_clearance())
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


