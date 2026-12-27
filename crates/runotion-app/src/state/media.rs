//! 图片块本地媒体存储、GPU 像素解码缓存与插入/拖拽导入逻辑

use super::AppState;
use crate::i18n::Locale;
use rune::{ImageLimits, Pixels, TextEdit, raster_rgba_contain};
use runotion_core::{BlockKind, Id, PageCover, RichText, Store, TxSource};
use std::path::{Path, PathBuf};

const MAX_IMAGE_FILE_BYTES: u64 = 24 * 1024 * 1024;
const MAX_IMAGE_DECODE_SIDE: u32 = 1600;

#[derive(Clone)]
pub enum CachedImage {
    Loaded {
        pixels: Pixels,
        width: u32,
        height: u32,
    },
    Failed(String),
}

/// 判断路径扩展名是否为支持的位图图片格式（Rune 内置纯 Rust 解码）
pub fn is_supported_image_path(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "gif"
    )
}

/// 解析图片块的 `url` 字段为本地磁盘路径（支持绝对路径或相对 `<data_dir>` 的 `media/...` 路径）
pub fn resolve_image_path(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("data:")
    {
        return None;
    }
    let p = Path::new(trimmed);
    if p.is_file() {
        return Some(p.to_path_buf());
    }
    let joined = crate::resolve_standard_data_dir().join(p);
    if joined.is_file() {
        return Some(joined);
    }
    None
}

/// 使用 Rune 内置纯 Rust 图像解码器读取并按长边上限缩放为 RGBA GPU 像素
pub fn decode_image_to_pixels(path: &Path) -> Result<(Pixels, u32, u32), String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("无法读取图片信息：{e}"))?;
    if meta.len() > MAX_IMAGE_FILE_BYTES {
        return Err("图片体积超过 24 MB 上限".to_string());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("无法读取图片文件：{e}"))?;
    let (w, h, rgba) = raster_rgba_contain(
        &bytes,
        MAX_IMAGE_DECODE_SIDE,
        MAX_IMAGE_DECODE_SIDE,
        ImageLimits::default(),
    )
    .map_err(|e| format!("图片解码失败：{e}"))?;
    if w == 0 || h == 0 {
        return Err("图片尺寸无效".to_string());
    }
    Ok((Pixels::from_rgba(w, h, rgba), w, h))
}

/// 根据 `PageCover::File { file_id }` 在 `<data_dir>/media/` 中查找对应的封面相对路径 `media/<file_id>.<ext>`
pub fn find_cover_file_rel(file_id: &Id) -> Option<String> {
    let media_dir = crate::resolve_standard_data_dir().join("media");
    let prefix = format!("{file_id}.");
    let rd = std::fs::read_dir(&media_dir).ok()?;
    for entry in rd.flatten() {
        if let Some(name) = entry.file_name().to_str()
            && name.starts_with(&prefix)
            && entry.path().is_file()
        {
            return Some(format!("media/{name}"));
        }
    }
    None
}

impl AppState {
    /// 将任意本地文件复制到 `<data_dir>/media/<file_id>.<ext>`（用于 `BlockKind::File` 附件块）
    pub fn import_file_to_media_dir(&self, source_path: &Path) -> Result<(Id, String, String), String> {
        if !source_path.is_file() {
            return Err(format!("文件不存在：{}", source_path.display()));
        }
        let meta = std::fs::metadata(source_path).map_err(|e| format!("无法读取文件信息：{e}"))?;
        if meta.len() > MAX_IMAGE_FILE_BYTES {
            return Err("文件体积超过 24 MB 上限".to_string());
        }
        let data_dir = crate::resolve_standard_data_dir();
        let media_dir = data_dir.join("media");
        std::fs::create_dir_all(&media_dir).map_err(|e| format!("创建媒体目录失败：{e}"))?;

        let file_id = Id::new();
        let ext = source_path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .filter(|e| !e.is_empty() && e.chars().all(|c| c.is_ascii_alphanumeric()))
            .unwrap_or_else(|| "bin".to_string());
        let rel = format!("media/{file_id}.{ext}");
        let dst = data_dir.join(&rel);
        std::fs::copy(source_path, &dst).map_err(|e| format!("复制附件失败：{e}"))?;
        let orig_name = source_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("attachment")
            .to_string();
        Ok((file_id, rel, orig_name))
    }

    /// 设置自定义本地图片作为当前页面封面（`PageCover::File`）
    pub fn set_active_cover_image(&mut self, source_path: &Path) {
        match self.import_image_to_media_dir(source_path) {
            Ok((file_id, rel, _)) => {
                self.ensure_image_loaded(&rel);
                self.set_active_cover(Some(PageCover::File {
                    file_id,
                    position_y: 0.5,
                }));
                self.status_toast = Some(
                    self.locale
                        .t("已更新自定义图片封面", "Updated custom cover image")
                        .to_string(),
                );
            }
            Err(e) => {
                self.status_toast = Some(match self.locale {
                    Locale::ZhCn => format!("设置封面图失败：{e}"),
                    Locale::EnUs => format!("Failed to set cover image: {e}"),
                });
            }
        }
    }

    /// 为已有文件附件块绑定或更换本地文件
    pub fn set_block_file_from_path(&mut self, block_id: &Id, source_path: &Path) {
        let Some(page_id) = self.active_page_id.clone() else {
            return;
        };
        match self.import_file_to_media_dir(source_path) {
            Ok((file_id, rel, orig_name)) => {
                let before = self.active_blocks.clone();
                if let Some(b) = self.active_blocks.iter_mut().find(|b| &b.id == block_id) {
                    b.kind = BlockKind::File {
                        file_id: Some(file_id),
                        name: orig_name.clone(),
                    };
                    b.content = RichText::from_plain(&rel);
                    let updated = b.clone();
                    let _ = self.store.upsert_block(&updated);
                }
                self.active_blocks = self.store.list_blocks(&page_id).unwrap_or_default();
                self.push_blocks_tx("附加文件", &before, &self.active_blocks, TxSource::User);
                self.promote_ephemeral_if_edited();
                self.status_toast = Some(match self.locale {
                    Locale::ZhCn => format!("已附加文件：{orig_name}"),
                    Locale::EnUs => format!("Attached file: {orig_name}"),
                });
            }
            Err(e) => {
                self.status_toast = Some(match self.locale {
                    Locale::ZhCn => format!("附加文件失败：{e}"),
                    Locale::EnUs => format!("Failed to attach file: {e}"),
                });
            }
        }
    }

    /// 在指定块之后直接插入一个本地文件附件块
    pub fn insert_file_block_from_path(&mut self, after_id: Option<&Id>, source_path: &Path) {
        let Some(page_id) = self.active_page_id.clone() else {
            return;
        };
        if let Ok((file_id, rel, orig_name)) = self.import_file_to_media_dir(source_path) {
            let before = self.active_blocks.clone();
            if let Ok(blk) = self.store.create_block(
                &page_id,
                None,
                after_id,
                BlockKind::File {
                    file_id: Some(file_id),
                    name: orig_name,
                },
                RichText::from_plain(&rel),
            ) {
                self.block_edits.insert(blk.id, TextEdit::new(""));
                self.active_blocks = self.store.list_blocks(&page_id).unwrap_or_default();
                self.push_blocks_tx("插入文件附件", &before, &self.active_blocks, TxSource::User);
                self.promote_ephemeral_if_edited();
            }
        }
    }

    /// 使用系统默认应用打开文件附件块对应的本地文件
    pub fn open_file_block(&mut self, block_id: &Id) {
        let Some(b) = self.active_blocks.iter().find(|b| &b.id == block_id) else {
            return;
        };
        let rel = b.content.plain_text();
        let Some(path) = resolve_image_path(&rel) else {
            self.status_toast = Some(
                self.locale
                    .t("找不到本地附件文件", "Local attachment file not found")
                    .to_string(),
            );
            return;
        };
        #[cfg(target_os = "macos")]
        let _ = std::process::Command::new("open").arg(&path).spawn();
        #[cfg(target_os = "linux")]
        let _ = std::process::Command::new("xdg-open").arg(&path).spawn();
        #[cfg(target_os = "windows")]
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", ""])
            .arg(&path)
            .spawn();
        self.status_toast = Some(match self.locale {
            Locale::ZhCn => format!("已打开附件：{}", path.display()),
            Locale::EnUs => format!("Opened attachment: {}", path.display()),
        });
    }
    /// 将本地图片复制到 `<data_dir>/media/<id>.<ext>` 并预解码进内存缓存
    pub fn import_image_to_media_dir(
        &mut self,
        source_path: &Path,
    ) -> Result<(Id, String, String), String> {
        if !source_path.is_file() {
            return Err(format!("图片文件不存在：{}", source_path.display()));
        }
        if !is_supported_image_path(source_path) {
            return Err("仅支持 PNG / JPG / WebP / GIF 格式图片".to_string());
        }
        let (pixels, w, h) = decode_image_to_pixels(source_path)?;

        let data_dir = crate::resolve_standard_data_dir();
        let media_dir = data_dir.join("media");
        std::fs::create_dir_all(&media_dir).map_err(|e| format!("创建媒体目录失败：{e}"))?;

        let file_id = Id::new();
        let ext = source_path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_else(|| "png".to_string());
        let rel = format!("media/{file_id}.{ext}");
        let dst = data_dir.join(&rel);
        std::fs::copy(source_path, &dst).map_err(|e| format!("复制图片到媒体库失败：{e}"))?;

        let caption = source_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();

        self.image_cache.insert(
            rel.clone(),
            CachedImage::Loaded {
                pixels,
                width: w,
                height: h,
            },
        );
        Ok((file_id, rel, caption))
    }

    /// 预解码当前活动页面中所有图片块，保证渲染阶段 O(1) 零阻塞命中缓存
    pub fn preload_active_page_images(&mut self) {
        let urls: Vec<String> = self
            .active_blocks
            .iter()
            .filter_map(|b| match &b.kind {
                BlockKind::Image { url: Some(u), .. } if !u.trim().is_empty() => Some(u.clone()),
                _ => None,
            })
            .collect();
        for url in urls {
            self.ensure_image_loaded(&url);
        }
        if let Some(PageCover::File { file_id, .. }) =
            self.active_page().and_then(|p| p.cover.clone())
            && let Some(rel) = find_cover_file_rel(&file_id)
        {
            self.ensure_image_loaded(&rel);
        }
    }

    pub fn ensure_image_loaded(&mut self, url: &str) {
        if self.image_cache.contains_key(url) {
            return;
        }
        let cached = match resolve_image_path(url) {
            Some(path) => match decode_image_to_pixels(&path) {
                Ok((pixels, width, height)) => CachedImage::Loaded {
                    pixels,
                    width,
                    height,
                },
                Err(e) => CachedImage::Failed(e),
            },
            None => CachedImage::Failed(
                self.locale
                    .t("找不到本地图片文件或暂不支持远程直链预览", "Image file not found locally")
                    .to_string(),
            ),
        };
        self.image_cache.insert(url.to_string(), cached);
    }

    /// 为已有图片块绑定或更换本地图片
    pub fn set_block_image_from_path(&mut self, block_id: &Id, source_path: &Path) {
        let Some(page_id) = self.active_page_id.clone() else {
            return;
        };
        match self.import_image_to_media_dir(source_path) {
            Ok((file_id, rel, default_caption)) => {
                let before = self.active_blocks.clone();
                if let Some(b) = self.active_blocks.iter_mut().find(|b| &b.id == block_id) {
                    let prev_cap = match &b.kind {
                        BlockKind::Image { caption, .. } if !caption.trim().is_empty() => {
                            caption.clone()
                        }
                        _ => default_caption,
                    };
                    let width_pct = match &b.kind {
                        BlockKind::Image { width_pct, .. } if *width_pct >= 25 => *width_pct,
                        _ => 100,
                    };
                    b.kind = BlockKind::Image {
                        file_id: Some(file_id),
                        url: Some(rel),
                        caption: prev_cap.clone(),
                        width_pct,
                    };
                    let updated = b.clone();
                    let _ = self.store.upsert_block(&updated);
                    let mut cap_edit = TextEdit::new(&prev_cap);
                    cap_edit.set_single_line(true);
                    self.block_edits.insert(block_id.clone(), cap_edit);
                    self.image_path_edits.remove(block_id);
                }
                self.active_blocks = self.store.list_blocks(&page_id).unwrap_or_default();
                self.push_blocks_tx("插入图片", &before, &self.active_blocks, TxSource::User);
                self.promote_ephemeral_if_edited();
                self.status_toast = Some(
                    self.locale
                        .t("图片已插入并存入本地媒体库", "Image inserted into local media library")
                        .to_string(),
                );
            }
            Err(e) => {
                self.status_toast = Some(match self.locale {
                    Locale::ZhCn => format!("插入图片失败：{e}"),
                    Locale::EnUs => format!("Failed to insert image: {e}"),
                });
            }
        }
    }

    /// 从图片块路径输入框提交加载本地图片
    pub fn submit_block_image_path_input(&mut self, block_id: &Id) {
        let raw = self
            .image_path_edits
            .get(block_id)
            .map(|e| e.text.trim().trim_matches('"').trim_matches('\'').to_string())
            .unwrap_or_default();
        if raw.is_empty() {
            return;
        }
        let path = PathBuf::from(&raw);
        self.set_block_image_from_path(block_id, &path);
    }

    /// 在指定块之后直接插入一张已选定的本地图片块
    pub fn insert_image_block_from_path(&mut self, after_id: Option<&Id>, source_path: &Path) {
        let Some(page_id) = self.active_page_id.clone() else {
            return;
        };
        match self.import_image_to_media_dir(source_path) {
            Ok((file_id, rel, caption)) => {
                let before = self.active_blocks.clone();
                if let Ok(blk) = self.store.create_block(
                    &page_id,
                    None,
                    after_id,
                    BlockKind::Image {
                        file_id: Some(file_id),
                        url: Some(rel),
                        caption: caption.clone(),
                        width_pct: 100,
                    },
                    RichText::empty(),
                ) {
                    let mut cap_edit = TextEdit::new(&caption);
                    cap_edit.set_single_line(true);
                    self.block_edits.insert(blk.id.clone(), cap_edit);
                    self.active_blocks = self.store.list_blocks(&page_id).unwrap_or_default();
                    self.push_blocks_tx("插入图片", &before, &self.active_blocks, TxSource::User);
                    self.promote_ephemeral_if_edited();
                }
            }
            Err(e) => {
                self.status_toast = Some(match self.locale {
                    Locale::ZhCn => format!("插入图片失败：{e}"),
                    Locale::EnUs => format!("Failed to insert image: {e}"),
                });
            }
        }
    }

    /// 调整图片块显示宽度比例（50% / 75% / 100%）
    pub fn set_block_image_width(&mut self, block_id: &Id, width_pct: u8) {
        let clamped = width_pct.clamp(30, 100);
        if let Some(b) = self.active_blocks.iter_mut().find(|b| &b.id == block_id)
            && let BlockKind::Image {
                width_pct: ref mut w,
                ..
            } = b.kind
        {
            *w = clamped;
            let _ = self.store.upsert_block(b);
        }
    }

    /// 拖放外部文件进页面正文区域：图片自动插图片块，其他文件自动插文件附件块
    pub fn handle_dropped_files_on_page(&mut self, paths: &[PathBuf]) {
        let valid_files: Vec<&PathBuf> = paths.iter().filter(|p| p.is_file()).collect();
        if valid_files.is_empty() {
            return;
        }
        let mut after_id = self
            .focused_block_id
            .clone()
            .or_else(|| self.active_blocks.last().map(|b| b.id.clone()));
        let mut inserted_imgs = 0usize;
        let mut inserted_files = 0usize;
        for p in valid_files {
            let prev_len = self.active_blocks.len();
            if is_supported_image_path(p) {
                self.insert_image_block_from_path(after_id.as_ref(), p);
                if self.active_blocks.len() > prev_len {
                    inserted_imgs += 1;
                    after_id = self.active_blocks.last().map(|b| b.id.clone());
                }
            } else {
                self.insert_file_block_from_path(after_id.as_ref(), p);
                if self.active_blocks.len() > prev_len {
                    inserted_files += 1;
                    after_id = self.active_blocks.last().map(|b| b.id.clone());
                }
            }
        }
        if inserted_imgs + inserted_files > 0 {
            self.status_toast = Some(match self.locale {
                Locale::ZhCn => format!(
                    "已拖入 {inserted_imgs} 张图片、{inserted_files} 个附件"
                ),
                Locale::EnUs => format!(
                    "Inserted {inserted_imgs} image(s) and {inserted_files} file(s)"
                ),
            });
        }
    }
}
