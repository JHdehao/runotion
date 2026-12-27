//! Markdown 全库文件夹导出（含本地图片资源与数据库 CSV）

use super::AppState;
use crate::i18n::Locale;
use runotion_core::export::sanitize_filename;
use runotion_core::{
    ExportReport, export_workspace_markdown, now_ms, render_page_markdown,
};
use std::path::{Path, PathBuf};

impl AppState {
    /// 将当前打开页面渲染为标准 Markdown 文本（供剪贴板复制与单页导出共用）
    pub fn active_page_markdown(&mut self) -> Result<String, String> {
        self.flush_edits_to_store();
        let page = self
            .active_page()
            .cloned()
            .ok_or_else(|| {
                self.locale
                    .t("当前未打开任何页面", "No active page to export")
                    .to_string()
            })?;
        render_page_markdown(self.store.as_ref(), &page).map_err(|e| e.to_string())
    }

    /// 将当前打开页面导出为单个 `.md` 文件（`dir` 为 `None` 时写入 `<data_dir>/exports/`）
    pub fn export_active_page_markdown(&mut self, dir: Option<&Path>) -> Result<PathBuf, String> {
        let md = self.active_page_markdown()?;
        let title = self
            .active_page()
            .map(|p| p.title.clone())
            .unwrap_or_default();
        let stem = sanitize_filename(if title.trim().is_empty() {
            "Untitled"
        } else {
            title.as_str()
        });
        let target_dir = match dir {
            Some(d) => d.to_path_buf(),
            None => crate::resolve_standard_data_dir().join("exports"),
        };
        std::fs::create_dir_all(&target_dir).map_err(|e| e.to_string())?;
        let out_path = target_dir.join(format!("{stem}.md"));
        std::fs::write(&out_path, md).map_err(|e| e.to_string())?;
        let msg = match self.locale {
            Locale::ZhCn => format!("已导出单页 Markdown：{}", out_path.display()),
            Locale::EnUs => format!("Exported page Markdown: {}", out_path.display()),
        };
        self.status_toast = Some(msg);
        Ok(out_path)
    }

    /// 将全工作区导出为嵌套 Markdown 文件夹（含 `INDEX.md`、`assets/` 与数据库 `.csv`）。
    /// `parent_dir` 为 `Some` 时在其下创建 `runotion-markdown-<ts>` 目录；`None` 时落默认数据目录 `exports/`。
    pub fn export_markdown_folder(
        &mut self,
        parent_dir: Option<&Path>,
    ) -> Result<ExportReport, String> {
        self.flush_edits_to_store();
        let data_root = crate::resolve_standard_data_dir();
        let base_dir = match parent_dir {
            Some(dir) => dir.to_path_buf(),
            None => data_root.join("exports"),
        };
        let out_dir = base_dir.join(format!("runotion-markdown-{}", now_ms()));
        let report = export_workspace_markdown(self.store.as_ref(), &out_dir, Some(&data_root))
            .map_err(|e| e.to_string())?;
        let msg = match self.locale {
            Locale::ZhCn => format!(
                "已导出 Markdown 文件夹：{}（{} 页 · {} 数据库 · {} 附件）",
                report.output_dir.display(),
                report.pages_exported,
                report.databases_exported,
                report.assets_copied
            ),
            Locale::EnUs => format!(
                "Exported Markdown folder: {} ({} pages · {} DBs · {} assets)",
                report.output_dir.display(),
                report.pages_exported,
                report.databases_exported,
                report.assets_copied
            ),
        };
        self.status_toast = Some(msg.clone());
        self.sync_status = Some(msg);
        Ok(report)
    }

    /// 触发系统文件夹选择回调后的导出入口（系统弹窗不可用时自动落默认目录）
    pub fn handle_export_markdown_dialog_result(
        &mut self,
        res: Result<Option<std::path::PathBuf>, rune::FileDialogError>,
    ) {
        match res {
            Ok(Some(dir)) => {
                if let Err(e) = self.export_markdown_folder(Some(&dir)) {
                    let msg = match self.locale {
                        Locale::ZhCn => format!("导出 Markdown 失败：{e}"),
                        Locale::EnUs => format!("Markdown export failed: {e}"),
                    };
                    self.status_toast = Some(msg.clone());
                    self.sync_status = Some(msg);
                }
            }
            Ok(None) => {}
            Err(_) => {
                if let Err(e) = self.export_markdown_folder(None) {
                    let msg = match self.locale {
                        Locale::ZhCn => format!("导出 Markdown 失败：{e}"),
                        Locale::EnUs => format!("Markdown export failed: {e}"),
                    };
                    self.status_toast = Some(msg.clone());
                    self.sync_status = Some(msg);
                }
            }
        }
    }
}
