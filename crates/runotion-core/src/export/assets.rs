//! 本地附件解析与复制：严格限定在 `asset_source_root` 规范路径内，复制失败显式上报

use super::{ExportCtx, allocate_unique_stem, sanitize_filename};
use crate::error::{CoreError, CoreResult};
use std::path::{Path, PathBuf};

impl ExportCtx<'_> {
    /// 解析并校验本地资源路径：禁止绝对路径，规范化后必须仍位于 `asset_source_root` 之内
    fn resolve_local_asset(&self, raw_path: &Path) -> Option<PathBuf> {
        let root = self.asset_source_root?;
        if raw_path.is_absolute() {
            return None;
        }
        let canonical_root = root.canonicalize().ok()?;
        let joined = canonical_root.join(raw_path);
        let canonical = joined.canonicalize().ok()?;
        if !canonical.starts_with(&canonical_root) || !canonical.is_file() {
            return None;
        }
        Some(canonical)
    }

    pub(super) fn copy_local_asset(&mut self, src_str: &str) -> CoreResult<Option<String>> {
        let trimmed = src_str.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("http://")
            || trimmed.starts_with("https://")
            || trimmed.starts_with("data:")
        {
            return Ok(None);
        }
        let raw_path = Path::new(trimmed);
        let Some(resolved) = self.resolve_local_asset(raw_path) else {
            return Ok(None);
        };

        if let Some(existing) = self.copied_asset_map.get(&resolved) {
            return Ok(Some(existing.clone()));
        }

        let assets_dir = self.output_root.join("assets");
        std::fs::create_dir_all(&assets_dir).map_err(|e| {
            CoreError::InvalidInput(format!("create_dir {}: {e}", assets_dir.display()))
        })?;
        let ext = resolved
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .filter(|e| !e.is_empty() && e.chars().all(|c| c.is_ascii_alphanumeric()))
            .unwrap_or_else(|| "bin".to_string());
        let stem = sanitize_filename(
            resolved
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("image"),
        );
        let unique_stem = allocate_unique_stem(&mut self.used_asset_names, &stem);
        let filename = format!("{unique_stem}.{ext}");
        let dst = assets_dir.join(&filename);
        std::fs::copy(&resolved, &dst).map_err(|e| {
            CoreError::InvalidInput(format!(
                "copy {} -> {}: {e}",
                resolved.display(),
                dst.display()
            ))
        })?;
        self.assets_copied += 1;
        self.copied_asset_map.insert(resolved, filename.clone());
        Ok(Some(filename))
    }
}
