//! Phase 4：模板实例化、Markdown/CSV 导入、多端增量同步与本地 JSON 备份

use super::{AppState, PREF_AUTO_SYNC, PREF_LOCALE, PREF_SYNC_CONFIG, PREF_THEME_MODE};
use crate::i18n::Locale;
use rune::TextEdit;
use runotion_core::{
    SqliteStore, Store, import_markdown_text, import_path, instantiate_template, now_ms,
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
        self.sync_token_edit = TextEdit::new("");
        self.sync_token_revealed = false;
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
        // 导入并切换页面会重载编辑器，先落盘主编辑器与 Peek 的未提交输入
        self.flush_edits_to_store();
        self.flush_peek_edits();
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
        self.flush_edits_to_store();
        self.flush_peek_edits();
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
        let token_input = self.sync_token_edit.text.trim();
        // 输入框留空表示不修改已存 Token，避免意外清空或误覆盖
        if !token_input.is_empty() {
            self.sync_config.token = token_input.to_string();
        }
        self.sync_token_edit = TextEdit::new("");
        self.sync_token_revealed = false;
        if let Ok(json) = serde_json::to_string(&self.sync_config) {
            let _ = self.store.set_pref(PREF_SYNC_CONFIG, &json);
        }
        self.sync_status = Some(
            self.locale
                .t("同步配置已保存", "Sync config saved")
                .to_string(),
        );
    }

    pub fn run_sync_now(&mut self) {
        // 防止重入：同步进行中再次点击/调用会并发运行第二个同步任务并互相覆盖游标
        if self.sync_in_progress {
            self.sync_status = Some(
                self.locale
                    .t("同步已在进行中…", "Sync already in progress…")
                    .to_string(),
            );
            return;
        }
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
                // 捕获线程内 panic 并转成 Err，确保 apply_sync_result 一定被调用以清除 in_progress
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    sync_once_with_media(store.as_ref(), &mut cfg, Some(&media_dir))
                        .map_err(|e| e.to_string())
                }))
                .unwrap_or_else(|_| Err("同步线程异常中止".to_string()));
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

    /// 同步结果统一归约（UI 线程）：仅合并游标字段，持久化并刷新状态与提示
    pub fn apply_sync_result(&mut self, config: SyncConfig, result: Result<SyncSummary, String>) {
        self.sync_in_progress = false;
        // 同步期间用户可能已保存了新的 endpoint / token：只合并同步推进的游标字段，
        // 不整包覆盖 `self.sync_config`（成功与失败路径都保留已推进的游标）
        self.sync_config.last_pulled_hlc = config.last_pulled_hlc;
        self.sync_config.last_synced_at = config.last_synced_at;
        if let Ok(json) = serde_json::to_string(&self.sync_config) {
            let _ = self.store.set_pref(PREF_SYNC_CONFIG, &json);
        }
        match result {
            Ok(summary) => {
                self.sync_pending_count = self
                    .store
                    .list_pending_sync_ops(500)
                    .map_or(0, |v| v.len());
                // 后台同步期间用户可能继续编辑：刷新视图前先落盘主编辑器与 Peek 的未提交编辑
                self.flush_edits_to_store();
                self.flush_peek_edits();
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

    pub fn set_theme_mode(&mut self, mode: crate::theme::ThemeMode) {
        self.theme_mode = mode;
        let _ = self.store.set_pref(PREF_THEME_MODE, mode.code());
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
        Self::export_backup_snapshot(self.store.as_ref()).map(|(path, _)| path)
    }

    fn export_backup_snapshot(store: &SqliteStore) -> Result<(PathBuf, usize), String> {
        let backup_dir = crate::resolve_standard_data_dir().join("backups");
        std::fs::create_dir_all(&backup_dir)
            .map_err(|e| format!("无法创建备份目录：{e}"))?;
        let pages = store
            .list_all_active_pages()
            .map_err(|e| format!("读取页面失败：{e}"))?;
        let mut exported_pages = Vec::with_capacity(pages.len());
        for page in &pages {
            let blocks = store
                .list_blocks(&page.id)
                .map_err(|e| format!("读取正文块失败：{e}"))?;
            exported_pages.push(serde_json::json!({
                "page": page,
                "blocks": blocks,
            }));
        }
        let page_count = exported_pages.len();
        let payload = serde_json::json!({
            "format": "runotion-backup-v1",
            "exported_at_ms": now_ms(),
            "page_count": page_count,
            "pages": exported_pages,
        });
        let json = serde_json::to_string_pretty(&payload)
            .map_err(|e| format!("备份序列化失败：{e}"))?;
        static BACKUP_SEQ: std::sync::atomic::AtomicU64 =
            std::sync::atomic::AtomicU64::new(0);
        let seq = BACKUP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let file_name = format!(
            "runotion-backup-{}-{}-{seq}.json",
            now_ms(),
            std::process::id()
        );
        let path = backup_dir.join(&file_name);
        let tmp_path = backup_dir.join(format!(".{file_name}.tmp"));
        // 先写临时文件并落盘，再原子重命名，避免中途崩溃/磁盘写满留下看似完整的截断备份
        let write_result = (|| -> Result<(), String> {
            use std::io::Write;
            let mut file = std::fs::File::create(&tmp_path)
                .map_err(|e| format!("创建备份临时文件失败：{e}"))?;
            file.write_all(json.as_bytes())
                .map_err(|e| format!("写入备份文件失败：{e}"))?;
            let _ = file.sync_all();
            std::fs::rename(&tmp_path, &path).map_err(|e| format!("写入备份文件失败：{e}"))
        })();
        if let Err(e) = write_result {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(e);
        }
        Ok((path, page_count))
    }

    /// 导出本地 JSON 备份：有 UI 调度器时转入后台线程，完成后回灌成功/失败提示
    pub fn export_local_backup_with_feedback(&mut self) {
        self.flush_edits_to_store();
        self.flush_peek_edits();
        if let Some(dispatch) = self.ai.ui_dispatcher() {
            let store = Arc::clone(&self.store);
            let spawned = rune::task::spawn("runotion-backup", move || {
                let result = Self::export_backup_snapshot(store.as_ref());
                dispatch(Box::new(move |s: &mut AppState| {
                    s.apply_export_backup_result(result);
                }));
            });
            if let Err(e) = spawned {
                self.apply_export_backup_result(Err(format!("无法启动备份线程：{e}")));
            }
        } else {
            let result = Self::export_backup_snapshot(self.store.as_ref());
            self.apply_export_backup_result(result);
        }
    }

    pub fn apply_export_backup_result(&mut self, result: Result<(PathBuf, usize), String>) {
        let (ok, msg) = match result {
            Ok((path, count)) => (
                true,
                match self.locale {
                    Locale::ZhCn => format!("已导出本地备份（{count} 页）：{}", path.display()),
                    Locale::EnUs => {
                        format!("Local backup exported ({count} pages): {}", path.display())
                    }
                },
            ),
            Err(e) => (
                false,
                match self.locale {
                    Locale::ZhCn => format!("导出备份失败：{e}"),
                    Locale::EnUs => format!("Backup export failed: {e}"),
                },
            ),
        };
        self.sync_status = Some(msg.clone());
        if ok {
            self.status_toast = Some(msg);
        }
    }

    // ==================== 侧边栏自定义、页面 `•••` 操作菜单、附件与模型选择器 ====================

}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn apply_sync_result_flushes_pending_edits_before_refresh() {
        let mut st = AppState::new_in_memory().unwrap();
        let pid = st.active_page_id.clone().unwrap();
        let bid = st.active_blocks[0].id.clone();
        st.title_edit = TextEdit::new("同步期间输入的新标题");
        if let Some(edit) = st.block_edits.get_mut(&bid) {
            *edit = TextEdit::new("同步期间输入的新正文");
        }

        st.apply_sync_result(SyncConfig::default(), Ok(SyncSummary::default()));

        assert_eq!(st.store.get_page(&pid).unwrap().title, "同步期间输入的新标题");
        let blocks = st.store.list_blocks(&pid).unwrap();
        assert_eq!(blocks[0].content.plain_text(), "同步期间输入的新正文");
        assert_eq!(st.title_edit.text, "同步期间输入的新标题");
        assert_eq!(
            st.active_blocks[0].content.plain_text(),
            "同步期间输入的新正文"
        );
    }
}
