//! Markdown 全库文件夹导出（含本地图片资源与数据库 CSV）

use super::AppState;
use crate::i18n::Locale;
use runotion_core::{ExportReport, export_workspace_markdown, now_ms};
use std::path::Path;

impl AppState {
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
