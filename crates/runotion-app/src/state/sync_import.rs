//! Phase 4：模板实例化、Markdown/CSV 导入、多端增量同步与本地 JSON 备份

use super::{AppState, PREF_AUTO_SYNC, PREF_LOCALE, PREF_SYNC_CONFIG};
use crate::i18n::Locale;
use rune::TextEdit;
use runotion_core::{
    Store, import_markdown_text, import_path, instantiate_template, now_ms,
};
use runotion_sync::{SyncConfig, SyncSummary, sync_once_with_media};
use std::path::{Path, PathBuf};
use std::sync::Arc;

impl AppState {
    pub fn apply_template(&mut self, template_id: &str) {
        self.flush_edits_to_store();
        match instantiate_template(self.store.as_ref(), template_id, None) {
            Ok(page) => {
                self.templates_open = false;
                self.reload_sidebar();
                self.select_page(&page.id);
                self.status_toast = Some(format!("已从模板创建「{}」", page.title));
            }
            Err(e) => {
                self.status_toast = Some(format!("模板创建失败：{e}"));
            }
        }
    }

    pub fn open_import_sync(&mut self) {
        self.sync_endpoint_edit = TextEdit::new(&self.sync_config.endpoint);
        self.sync_token_edit = TextEdit::new(&self.sync_config.token);
        self.sync_pending_count = self
            .store
            .list_pending_sync_ops(500)
            .map_or(0, |v| v.len());
        self.import_sync_open = true;
    }

    pub fn run_import_from_path(&mut self) {
        let raw = self.import_path_edit.text.trim().to_string();
        if raw.is_empty() {
            self.import_status = Some("请输入本地 .md / .csv 文件或 Notion 导出文件夹路径".into());
            return;
        }
        match import_path(self.store.as_ref(), Path::new(&raw), None) {
            Ok(rep) => {
                self.reload_sidebar();
                if let Some(first) = rep.root_page_ids.first() {
                    self.select_page(first);
                }
                let msg = format!(
                    "导入完成：{} 页面，{} 数据库，{} 块，{} 行",
                    rep.pages_created, rep.databases_created, rep.blocks_created, rep.rows_created
                );
                self.import_status = Some(msg.clone());
                self.status_toast = Some(msg);
            }
            Err(e) => {
                self.import_status = Some(format!("导入失败：{e}"));
            }
        }
    }

    pub fn run_import_from_markdown(&mut self) {
        let md = self.import_md_edit.text.clone();
        if md.trim().is_empty() {
            self.import_status = Some("请先粘贴 Markdown 内容".into());
            return;
        }
        match import_markdown_text(self.store.as_ref(), "", &md, None) {
            Ok((page, blocks)) => {
                self.import_md_edit = TextEdit::new("");
                self.reload_sidebar();
                self.select_page(&page.id);
                let msg = format!("已导入「{}」（{blocks} 个块）", page.title);
                self.import_status = Some(msg.clone());
                self.status_toast = Some(msg);
            }
            Err(e) => {
                self.import_status = Some(format!("Markdown 导入失败：{e}"));
            }
        }
    }

    pub fn save_sync_config(&mut self) {
        self.sync_config.endpoint = self
            .sync_endpoint_edit
            .text
            .trim()
            .trim_end_matches('/')
            .to_string();
        self.sync_config.token = self.sync_token_edit.text.trim().to_string();
        if let Ok(json) = serde_json::to_string(&self.sync_config) {
            let _ = self.store.set_pref(PREF_SYNC_CONFIG, &json);
        }
        self.sync_status = Some("同步配置已保存".to_string());
    }

    pub fn run_sync_now(&mut self) {
        self.flush_edits_to_store();
        self.flush_peek_edits();
        self.save_sync_config();
        if let Some(dispatch) = self.ai.ui_dispatcher() {
            // 桌面 / 移动真机：后台线程执行同步，完成后经 AppHandle 回灌 UI 线程
            self.sync_in_progress = true;
            self.sync_status = Some(
                self.locale
                    .t("正在同步…", "Syncing…")
                    .to_string(),
            );
            let store = Arc::clone(&self.store);
            let mut cfg = self.sync_config.clone();
            let media_dir = crate::resolve_standard_data_dir().join("media");
            let spawned = rune::task::spawn("runotion-sync", move || {
                let result = sync_once_with_media(store.as_ref(), &mut cfg, Some(&media_dir))
                    .map_err(|e| e.to_string());
                dispatch(Box::new(move |s: &mut AppState| {
                    s.apply_sync_result(cfg, result);
                }));
            });
            if let Err(e) = spawned {
                let cfg = self.sync_config.clone();
                self.apply_sync_result(cfg, Err(format!("无法启动同步线程：{e}")));
            }
        } else {
            // 无头测试 / 截图场景：同步执行并走同一归约链路
            let media_dir = crate::resolve_standard_data_dir().join("media");
            let result =
                sync_once_with_media(self.store.as_ref(), &mut self.sync_config, Some(&media_dir))
                    .map_err(|e| e.to_string());
            let cfg = self.sync_config.clone();
            self.apply_sync_result(cfg, result);
        }
    }

    /// 同步结果统一归约（UI 线程）：持久化游标、刷新状态与提示
    pub fn apply_sync_result(&mut self, config: SyncConfig, result: Result<SyncSummary, String>) {
        self.sync_in_progress = false;
        match result {
            Ok(summary) => {
                self.sync_config = config;
                if let Ok(json) = serde_json::to_string(&self.sync_config) {
                    let _ = self.store.set_pref(PREF_SYNC_CONFIG, &json);
                }
                self.sync_pending_count = self
                    .store
                    .list_pending_sync_ops(500)
                    .map_or(0, |v| v.len());
                self.refresh_from_store();
                self.preload_active_page_images();
                self.last_sync_ms = Some(now_ms());
                let media_suffix = if summary.media_uploaded + summary.media_downloaded > 0 {
                    match self.locale {
                        Locale::ZhCn => format!(
                            "，图片 ↑{} ↓{}",
                            summary.media_uploaded, summary.media_downloaded
                        ),
                        Locale::EnUs => format!(
                            ", media ↑{} ↓{}",
                            summary.media_uploaded, summary.media_downloaded
                        ),
                    }
                } else {
                    String::new()
                };
                let msg = match self.locale {
                    Locale::ZhCn => format!(
                        "同步完成：推送 {} 条，拉取 {} 条（应用 {} 条）{media_suffix}",
                        summary.pushed, summary.pulled, summary.applied
                    ),
                    Locale::EnUs => format!(
                        "Sync complete: pushed {}, pulled {} (applied {}){media_suffix}",
                        summary.pushed, summary.pulled, summary.applied
                    ),
                };
                self.sync_status = Some(msg.clone());
                self.status_toast = Some(msg);
            }
            Err(e) => {
                self.sync_status = Some(match self.locale {
                    Locale::ZhCn => format!("同步失败：{e}"),
                    Locale::EnUs => format!("Sync failed: {e}"),
                });
            }
        }
    }

    pub fn toggle_locale(&mut self) {
        let next = self.locale.toggle();
        self.set_locale(next);
    }

    pub fn set_locale(&mut self, locale: Locale) {
        self.locale = locale;
        let _ = self.store.set_pref(PREF_LOCALE, locale.code());
    }

    pub fn toggle_auto_sync(&mut self) {
        self.auto_sync_enabled = !self.auto_sync_enabled;
        let value = if self.auto_sync_enabled { "1" } else { "0" };
        let _ = self.store.set_pref(PREF_AUTO_SYNC, value);
    }

    /// 导出完整可读 JSON 工作区备份（包含全部页面与正文块），跨平台无锁冲突
    pub fn export_local_backup(&mut self) -> Result<PathBuf, String> {
        self.flush_edits_to_store();
        self.flush_peek_edits();
        let backup_dir = crate::resolve_standard_data_dir().join("backups");
        std::fs::create_dir_all(&backup_dir)
            .map_err(|e| format!("无法创建备份目录：{e}"))?;
        let pages = self
            .store
            .list_all_active_pages()
            .map_err(|e| format!("读取页面失败：{e}"))?;
        let mut exported_pages = Vec::with_capacity(pages.len());
        for page in &pages {
            let blocks = self
                .store
                .list_blocks(&page.id)
                .map_err(|e| format!("读取正文块失败：{e}"))?;
            exported_pages.push(serde_json::json!({
                "page": page,
                "blocks": blocks,
            }));
        }
        let payload = serde_json::json!({
            "format": "runotion-backup-v1",
            "exported_at_ms": now_ms(),
            "page_count": exported_pages.len(),
            "pages": exported_pages,
        });
        let json = serde_json::to_string_pretty(&payload)
            .map_err(|e| format!("备份序列化失败：{e}"))?;
        let path = backup_dir.join(format!("runotion-backup-{}.json", now_ms()));
        std::fs::write(&path, json).map_err(|e| format!("写入备份文件失败：{e}"))?;
        Ok(path)
    }

    // ==================== 侧边栏自定义、页面 `•••` 操作菜单、附件与模型选择器 ====================

}
