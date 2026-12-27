//! 图片块本地媒体存储、GPU 像素解码缓存与插入/拖拽导入逻辑

use super::AppState;
use crate::i18n::Locale;
use rune::{ImageLimits, Pixels, TextEdit, raster_rgba_contain};
use runotion_core::{BlockKind, Id, PageCover, RichText, Store, TxSource, now_ms};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const MAX_IMAGE_FILE_BYTES: u64 = 24 * 1024 * 1024;
const MAX_IMAGE_DECODE_SIDE: u32 = 1600;
/// 解码像素缓存硬上限（每张最大约 10 MB），超出时淘汰非当前引用项
const MAX_IMAGE_CACHE_ENTRIES: usize = 24;

/// Windows 使用 explorer 直接打开本地附件，避免经由 cmd.exe 解析用户可控路径中的元字符
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
const WINDOWS_OPEN_PROGRAM: &str = "explorer";

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn windows_open_command_args(path: &Path) -> Vec<std::ffi::OsString> {
    vec![path.as_os_str().to_os_string()]
}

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
                let media_path = crate::resolve_standard_data_dir().join(&rel);
                let Some(idx) = self
                    .active_blocks
                    .iter()
                    .position(|b| &b.id == block_id)
                else {
                    let _ = std::fs::remove_file(&media_path);
                    self.status_toast = Some(match self.locale {
                        Locale::ZhCn => "附加文件失败：找不到目标块".to_string(),
                        Locale::EnUs => "Failed to attach file: target block not found".to_string(),
                    });
                    return;
                };
                let before = self.active_blocks.clone();
                let mut updated = self.active_blocks[idx].clone();
                updated.kind = BlockKind::File {
                    file_id: Some(file_id),
                    name: orig_name.clone(),
                };
                updated.content = RichText::from_plain(&rel);
                updated.updated_at = now_ms();
                match self.store.upsert_block(&updated) {
                    Ok(_) => {
                        if let Ok(blocks) = self.store.list_blocks(&page_id) {
                            self.active_blocks = blocks;
                        } else {
                            self.active_blocks[idx] = updated;
                        }
                        self.push_blocks_tx(
                            "附加文件",
                            &before,
                            &self.active_blocks,
                            TxSource::User,
                        );
                        self.promote_ephemeral_if_edited();
                        self.status_toast = Some(match self.locale {
                            Locale::ZhCn => format!("已附加文件：{orig_name}"),
                            Locale::EnUs => format!("Attached file: {orig_name}"),
                        });
                    }
                    Err(e) => {
                        let _ = std::fs::remove_file(&media_path);
                        self.active_blocks = before;
                        self.status_toast = Some(match self.locale {
                            Locale::ZhCn => format!("附加文件失败：{e}"),
                            Locale::EnUs => format!("Failed to attach file: {e}"),
                        });
                    }
                }
            }
            Err(e) => {
                self.status_toast = Some(match self.locale {
                    Locale::ZhCn => format!("附加文件失败：{e}"),
                    Locale::EnUs => format!("Failed to attach file: {e}"),
                });
            }
        }
    }

    /// 在指定块之后直接插入一个本地文件附件块，成功时返回新块 ID
    pub fn insert_file_block_from_path(&mut self, after_id: Option<&Id>, source_path: &Path) -> Option<Id> {
        let page_id = self.active_page_id.clone()?;
        let (file_id, rel, orig_name) = match self.import_file_to_media_dir(source_path) {
            Ok(v) => v,
            Err(e) => {
                self.status_toast = Some(match self.locale {
                    Locale::ZhCn => format!("附加文件失败：{e}"),
                    Locale::EnUs => format!("Failed to attach file: {e}"),
                });
                return None;
            }
        };
        let media_path = crate::resolve_standard_data_dir().join(&rel);
        let before = self.active_blocks.clone();
        let blk = match self.store.create_block(
            &page_id,
            None,
            after_id,
            BlockKind::File {
                file_id: Some(file_id),
                name: orig_name,
            },
            RichText::from_plain(&rel),
        ) {
            Ok(blk) => blk,
            Err(e) => {
                let _ = std::fs::remove_file(&media_path);
                self.status_toast = Some(match self.locale {
                    Locale::ZhCn => format!("插入附件失败：{e}"),
                    Locale::EnUs => format!("Failed to insert attachment: {e}"),
                });
                return None;
            }
        };
        let new_id = blk.id.clone();
        self.block_edits.insert(new_id.clone(), TextEdit::new(""));
        if let Ok(blocks) = self.store.list_blocks(&page_id) {
            self.active_blocks = blocks;
        } else {
            let mut blocks = before.clone();
            blocks.push(blk);
            self.active_blocks = blocks;
        }
        self.push_blocks_tx("插入文件附件", &before, &self.active_blocks, TxSource::User);
        self.promote_ephemeral_if_edited();
        Some(new_id)
    }

    /// 使用系统默认应用打开文件附件块对应的本地文件
    pub fn open_file_block(&mut self, block_id: &Id) {
        let Some(b) = self.active_blocks.iter().find(|b| &b.id == block_id) else {
            return;
        };
        if !matches!(b.kind, BlockKind::File { .. }) {
            self.status_toast = Some(
                self.locale
                    .t("该块不是文件附件", "This block is not a file attachment")
                    .to_string(),
            );
            return;
        }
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
        let open_result = std::process::Command::new("open")
            .arg(&path)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string());
        #[cfg(target_os = "linux")]
        let open_result = std::process::Command::new("xdg-open")
            .arg(&path)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string());
        #[cfg(target_os = "windows")]
        let open_result = std::process::Command::new(WINDOWS_OPEN_PROGRAM)
            .args(windows_open_command_args(&path))
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string());
        #[cfg(any(target_os = "ios", target_os = "android"))]
        let open_result: Result<(), String> = Err(self
            .locale
            .t(
                "当前平台不支持用外部应用打开附件",
                "Opening local attachments is not supported on this platform",
            )
            .to_string());
        match open_result {
            Ok(()) => {
                self.status_toast = Some(match self.locale {
                    Locale::ZhCn => format!("已打开附件：{}", path.display()),
                    Locale::EnUs => format!("Opened attachment: {}", path.display()),
                });
            }
            Err(e) => {
                self.status_toast = Some(match self.locale {
                    Locale::ZhCn => format!("无法打开附件：{e}"),
                    Locale::EnUs => format!("Failed to open attachment: {e}"),
                });
            }
        }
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
        self.enforce_image_cache_cap(Some(&rel));
        Ok((file_id, rel, caption))
    }

    /// 当前页面 / 侧栏预览 / 行 Peek 引用的图片缓存键集合
    fn referenced_image_keys(&self) -> HashSet<String> {
        let mut keys = HashSet::new();
        let collect_blocks = |blocks: &[runotion_core::Block], keys: &mut HashSet<String>| {
            for b in blocks {
                if let BlockKind::Image {
                    url: Some(url), ..
                } = &b.kind
                    && !url.trim().is_empty()
                {
                    keys.insert(url.clone());
                }
            }
        };
        collect_blocks(&self.active_blocks, &mut keys);
        if let Some(peek) = &self.page_peek {
            collect_blocks(&peek.blocks, &mut keys);
        }
        if let Some(peek) = &self.row_peek {
            collect_blocks(&peek.blocks, &mut keys);
        }
        if let Some(PageCover::File { file_id, .. }) =
            self.active_page().and_then(|p| p.cover.clone())
            && let Some(rel) = find_cover_file_rel(&file_id)
        {
            keys.insert(rel);
        }
        keys
    }

    /// 淘汰当前页面不再引用的缓存项，防止跨页面累积像素长期占满内存
    pub fn prune_image_cache(&mut self) {
        let referenced = self.referenced_image_keys();
        self.image_cache.retain(|k, _| referenced.contains(k));
        self.enforce_image_cache_cap(None);
    }

    /// 缓存条数硬上限：超出时确定性地淘汰未被引用的条目（优先失败项，再按键名排序），
    /// 绝不淘汰当前页面/预览仍引用的图片，否则渲染层只会永久停在 Loading 占位。
    fn enforce_image_cache_cap(&mut self, keep_key: Option<&str>) {
        if self.image_cache.len() <= MAX_IMAGE_CACHE_ENTRIES {
            return;
        }
        let referenced = self.referenced_image_keys();
        let excess = self.image_cache.len() - MAX_IMAGE_CACHE_ENTRIES;
        let mut candidates: Vec<(u8, String)> = self
            .image_cache
            .iter()
            .filter(|(k, _)| Some(k.as_str()) != keep_key && !referenced.contains(*k))
            .map(|(k, v)| {
                let rank = match v {
                    CachedImage::Failed(_) => 0,
                    _ => 1,
                };
                (rank, k.clone())
            })
            .collect();
        candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        for (_, victim) in candidates.into_iter().take(excess) {
            self.image_cache.remove(&victim);
        }
    }

    /// 预解码当前活动页面中所有图片块，保证渲染阶段 O(1) 零阻塞命中缓存
    pub fn preload_active_page_images(&mut self) {
        self.prune_image_cache();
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
        self.enforce_image_cache_cap(Some(url));
    }

    /// 为已有图片块绑定或更换本地图片
    pub fn set_block_image_from_path(&mut self, block_id: &Id, source_path: &Path) {
        let Some(page_id) = self.active_page_id.clone() else {
            return;
        };
        match self.import_image_to_media_dir(source_path) {
            Ok((file_id, rel, default_caption)) => {
                let Some(idx) = self
                    .active_blocks
                    .iter()
                    .position(|b| &b.id == block_id)
                else {
                    let _ = std::fs::remove_file(
                        crate::resolve_standard_data_dir().join(&rel),
                    );
                    self.image_cache.remove(&rel);
                    self.status_toast = Some(match self.locale {
                        Locale::ZhCn => "插入图片失败：找不到目标块".to_string(),
                        Locale::EnUs => "Failed to insert image: target block not found".to_string(),
                    });
                    return;
                };
                let before = self.active_blocks.clone();
                let mut updated = self.active_blocks[idx].clone();
                let prev_cap = match &updated.kind {
                    BlockKind::Image { caption, .. } if !caption.trim().is_empty() => {
                        caption.clone()
                    }
                    _ => default_caption,
                };
                let width_pct = match &updated.kind {
                    BlockKind::Image { width_pct, .. } if *width_pct >= 25 => *width_pct,
                    _ => 100,
                };
                updated.kind = BlockKind::Image {
                    file_id: Some(file_id),
                    url: Some(rel.clone()),
                    caption: prev_cap.clone(),
                    width_pct,
                };
                updated.updated_at = now_ms();
                match self.store.upsert_block(&updated) {
                    Ok(_) => {
                        if let Ok(blocks) = self.store.list_blocks(&page_id) {
                            self.active_blocks = blocks;
                        } else {
                            self.active_blocks[idx] = updated;
                        }
                        let mut cap_edit = TextEdit::new(&prev_cap);
                        cap_edit.set_single_line(true);
                        self.block_edits.insert(block_id.clone(), cap_edit);
                        self.image_path_edits.remove(block_id);
                        self.push_blocks_tx(
                            "插入图片",
                            &before,
                            &self.active_blocks,
                            TxSource::User,
                        );
                        self.promote_ephemeral_if_edited();
                        self.status_toast = Some(
                            self.locale
                                .t(
                                    "图片已插入并存入本地媒体库",
                                    "Image inserted into local media library",
                                )
                                .to_string(),
                        );
                    }
                    Err(e) => {
                        let _ = std::fs::remove_file(
                            crate::resolve_standard_data_dir().join(&rel),
                        );
                        self.image_cache.remove(&rel);
                        self.active_blocks = before;
                        self.status_toast = Some(match self.locale {
                            Locale::ZhCn => format!("插入图片失败：{e}"),
                            Locale::EnUs => format!("Failed to insert image: {e}"),
                        });
                    }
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

    /// 在指定块之后直接插入一张已选定的本地图片块，成功时返回新块 ID
    pub fn insert_image_block_from_path(&mut self, after_id: Option<&Id>, source_path: &Path) -> Option<Id> {
        let page_id = self.active_page_id.clone()?;
        match self.import_image_to_media_dir(source_path) {
            Ok((file_id, rel, caption)) => {
                let before = self.active_blocks.clone();
                let created = self.store.create_block(
                    &page_id,
                    None,
                    after_id,
                    BlockKind::Image {
                        file_id: Some(file_id),
                        url: Some(rel.clone()),
                        caption: caption.clone(),
                        width_pct: 100,
                    },
                    RichText::empty(),
                );
                let blk = match created {
                    Ok(blk) => blk,
                    Err(e) => {
                        let _ = std::fs::remove_file(
                            crate::resolve_standard_data_dir().join(&rel),
                        );
                        self.image_cache.remove(&rel);
                        self.status_toast = Some(match self.locale {
                            Locale::ZhCn => format!("插入图片失败：{e}"),
                            Locale::EnUs => format!("Failed to insert image: {e}"),
                        });
                        return None;
                    }
                };
                let new_id = blk.id.clone();
                let mut cap_edit = TextEdit::new(&caption);
                cap_edit.set_single_line(true);
                self.block_edits.insert(new_id.clone(), cap_edit);
                if let Ok(blocks) = self.store.list_blocks(&page_id) {
                    self.active_blocks = blocks;
                } else {
                    let mut blocks = before.clone();
                    blocks.push(blk);
                    self.active_blocks = blocks;
                }
                self.push_blocks_tx("插入图片", &before, &self.active_blocks, TxSource::User);
                self.promote_ephemeral_if_edited();
                Some(new_id)
            }
            Err(e) => {
                self.status_toast = Some(match self.locale {
                    Locale::ZhCn => format!("插入图片失败：{e}"),
                    Locale::EnUs => format!("Failed to insert image: {e}"),
                });
                None
            }
        }
    }

    /// 调整图片块显示宽度比例（50% / 75% / 100%）
    pub fn set_block_image_width(&mut self, block_id: &Id, width_pct: u8) {
        let clamped = width_pct.clamp(30, 100);
        let Some(idx) = self
            .active_blocks
            .iter()
            .position(|b| &b.id == block_id)
        else {
            return;
        };
        if !matches!(self.active_blocks[idx].kind, BlockKind::Image { .. }) {
            return;
        }
        let before = self.active_blocks.clone();
        let mut updated = self.active_blocks[idx].clone();
        if let BlockKind::Image {
            width_pct: ref mut w, ..
        } = updated.kind
        {
            if *w == clamped {
                return;
            }
            *w = clamped;
        }
        updated.updated_at = now_ms();
        match self.store.upsert_block(&updated) {
            Ok(_) => {
                self.active_blocks[idx] = updated;
                self.push_blocks_tx("调整图片宽度", &before, &self.active_blocks, TxSource::User);
                self.promote_ephemeral_if_edited();
            }
            Err(e) => {
                self.active_blocks = before;
                self.status_toast = Some(match self.locale {
                    Locale::ZhCn => format!("调整图片宽度失败：{e}"),
                    Locale::EnUs => format!("Failed to resize image: {e}"),
                });
            }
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
            let inserted = if is_supported_image_path(p) {
                self.insert_image_block_from_path(after_id.as_ref(), p)
                    .inspect(|_| inserted_imgs += 1)
            } else {
                self.insert_file_block_from_path(after_id.as_ref(), p)
                    .inspect(|_| inserted_files += 1)
            };
            if let Some(new_id) = inserted {
                after_id = Some(new_id);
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn windows_open_never_shells_through_cmd() {
        let path = Path::new(r"C:\Users\me\AppData\media\a&calc.exe");
        assert_eq!(WINDOWS_OPEN_PROGRAM, "explorer");
        let args = windows_open_command_args(path);
        assert_eq!(args, vec![path.as_os_str().to_os_string()]);
        assert!(args.iter().all(|a| a != "/C" && a != "start"));
    }
}
