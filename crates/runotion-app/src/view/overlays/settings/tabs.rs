//! 设置中心 4 个分栏主体视图（常规 / 侧栏 / AI 引擎 / 同步与备份）

use super::super::{
    keychain_status_badge, secret_field, secret_placeholder, seg_pill, settings_field, toggle_row,
};
use crate::i18n::Locale;
use crate::state::keychain;
use crate::state::AppState;
use crate::theme::{NotionTheme, ThemeMode, radius, ui_ty};

use rune::{Cursor, El, FileDialogOptions, Tx, col, el, row, text, text_input};
use runotion_agent::ProviderKind;

pub(super) fn settings_general_body(s: &AppState, t: &NotionTheme, _system_dark: bool) -> El {
    col()
        .w_full()
        .gap(16.0)
        .child(
            col()
                .w_full()
                .gap(8.0)
                .child(
                    text(s.locale.t("外观与主题", "Appearance"))
                        .font(ui_ty::BTN)
                        .color(t.ink),
                )
                .child(
                    row()
                        .w_full()
                        .gap(6.0)
                        .center_y()
                        .child(seg_pill(
                            "st-theme-light",
                            s.locale.t("浅色", "Light"),
                            s.theme_mode == ThemeMode::Light,
                            t,
                            |st| st.set_theme_mode(ThemeMode::Light),
                        ))
                        .child(seg_pill(
                            "st-theme-dark",
                            s.locale.t("深炭", "Dark"),
                            s.theme_mode == ThemeMode::Dark,
                            t,
                            |st| st.set_theme_mode(ThemeMode::Dark),
                        ))
                        .child(seg_pill(
                            "st-theme-glass",
                            s.locale.t("极夜玻璃", "Glass Night"),
                            s.theme_mode == ThemeMode::GlassMidnight,
                            t,
                            |st| st.set_theme_mode(ThemeMode::GlassMidnight),
                        ))
                        .child(seg_pill(
                            "st-theme-sys",
                            s.locale.t("系统", "System"),
                            s.theme_mode == ThemeMode::System,
                            t,
                            |st| st.set_theme_mode(ThemeMode::System),
                        )),
                ),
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

pub(super) fn settings_sidebar_body(s: &AppState, t: &NotionTheme) -> El {
    super::sidebar_prefs_body(s, t)
}

pub(super) fn settings_ai_body(s: &AppState, t: &NotionTheme) -> El {
    let draft = &s.ai_settings;
    let is_openai = draft.provider == ProviderKind::OpenAiCompat;
    let draft_endpoint = keychain::endpoint_for(draft.provider, &draft.base_url.text);
    let saved_key = if draft_endpoint == keychain::route_key_endpoint(&s.ai.route) {
        s.ai.route.api_key.as_deref().filter(|k| !k.is_empty())
    } else {
        None
    };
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
        .child(secret_field(
            "ais-key-input",
            s.locale.t("API Key（本地可留空）", "API Key (optional locally)"),
            secret_placeholder(s.locale, saved_key, "sk-..."),
            &draft.api_key,
            s.ai_key_revealed,
            t,
            s.locale,
            |st| &mut st.ai_settings.api_key,
            |st: &mut AppState| st.ai_key_revealed = !st.ai_key_revealed,
        ))
        .child(keychain_status_badge(s, t))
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

pub(super) fn settings_sync_body(s: &AppState, t: &NotionTheme) -> El {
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
        .child(secret_field(
            "sync-token-input",
            s.locale.t("同步 Token（可选）", "Sync Token (Optional)"),
            secret_placeholder(
                s.locale,
                Some(s.sync_config.token.as_str()),
                "RUNOTION_SYNCD_TOKEN",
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
                        .on_press(|st: &mut AppState| st.export_local_backup_with_feedback())
                        .child(
                            text(s.locale.t("导出备份", "Export Backup"))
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
                            text(s.locale.t("导出 Markdown", "Export Markdown"))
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

pub(super) fn settings_trash_body(s: &AppState, t: &NotionTheme) -> El {
    let mut list = col().w_full().gap(6.0);
    if s.trash.is_empty() {
        list = list.child(
            el().w_full().py(32.0).center().child(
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
            list = list.child(
                row()
                    .key(format!("st-tr-{}", p.id))
                    .w_full()
                    .min_h(40.0)
                    .px(10.0)
                    .py(6.0)
                    .gap(8.0)
                    .center_y()
                    .radius(radius::MD)
                    .fill(t.surface_subtle)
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
                        el().key(format!("st-tr-res-{}", p.id))
                            .px(8.0)
                            .py(4.0)
                            .radius(radius::SM)
                            .fill(t.surface)
                            .border(1.0, t.border)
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
                                el().key(format!("st-tr-cancel-{}", p.id))
                                    .px(8.0)
                                    .py(4.0)
                                    .radius(radius::SM)
                                    .fill(t.surface)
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
                                el().key(format!("st-tr-confirm-{}", p.id))
                                    .px(8.0)
                                    .py(4.0)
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
                        el().key(format!("st-tr-del-{}", p.id))
                            .px(8.0)
                            .py(4.0)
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

    col()
        .w_full()
        .gap(10.0)
        .child(
            text(s.locale.t(
                "已移入回收站的页面可随时恢复；永久删除不可撤销。",
                "Restore trashed pages anytime; deleting forever cannot be undone.",
            ))
            .font(ui_ty::MICRO)
            .color(t.ink_muted)
            .wrap(),
        )
        .child(list)
}

