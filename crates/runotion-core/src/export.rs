//! 全工作区 Markdown 文件夹导出：保留页面树层级、复制本地图片资源、数据库同步导出 Markdown 表格与 CSV。

use crate::database::{DbProperty, DbRow, PropertyType};
use crate::error::{CoreError, CoreResult};
use crate::id::Id;
use crate::model::{Block, BlockKind, Page, PageKind};
use crate::repo::Store;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExportReport {
    pub pages_exported: usize,
    pub databases_exported: usize,
    pub assets_copied: usize,
    pub output_dir: PathBuf,
}

/// 将任意页面标题清洗为跨平台安全文件名（兼容 macOS / Linux / Windows）
pub fn sanitize_filename(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.trim().chars() {
        let forbidden = matches!(
            ch,
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0'
        ) || ch.is_control();
        if forbidden {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    let trimmed = out.trim().trim_matches('.').trim();
    if trimmed.is_empty() {
        return "Untitled".to_string();
    }
    let limited: String = trimmed.chars().take(80).collect();
    let final_clean = limited.trim().trim_matches('.');
    if final_clean.is_empty() {
        "Untitled".to_string()
    } else {
        final_clean.to_string()
    }
}

fn allocate_unique_stem(used: &mut HashSet<String>, base: &str) -> String {
    let lower = base.to_ascii_lowercase();
    if used.insert(lower) {
        return base.to_string();
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{base}-{n}");
        if used.insert(candidate.to_ascii_lowercase()) {
            return candidate;
        }
        n += 1;
    }
}

fn escape_md_cell(raw: &str) -> String {
    raw.replace('|', "\\|")
        .replace('\r', "")
        .replace('\n', "<br>")
}

fn escape_csv_cell(raw: &str) -> String {
    if raw.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", raw.replace('"', "\"\""))
    } else {
        raw.to_string()
    }
}

struct ExportCtx<'a> {
    store: &'a dyn Store,
    output_root: &'a Path,
    asset_source_root: Option<&'a Path>,
    assets_copied: usize,
    copied_asset_map: HashMap<PathBuf, String>,
    used_asset_names: HashSet<String>,
    page_by_id: HashMap<Id, Page>,
    children_by_parent: HashMap<Option<Id>, Vec<Page>>,
    index_lines: Vec<String>,
}

impl<'a> ExportCtx<'a> {
    fn copy_local_asset(&mut self, src_str: &str) -> Option<String> {
        let trimmed = src_str.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("http://")
            || trimmed.starts_with("https://")
            || trimmed.starts_with("data:")
        {
            return None;
        }
        let raw_path = Path::new(trimmed);
        let resolved = if raw_path.is_file() {
            raw_path.to_path_buf()
        } else {
            let root = self.asset_source_root?;
            let joined = root.join(raw_path);
            if joined.is_file() {
                joined
            } else {
                return None;
            }
        };

        if let Some(existing) = self.copied_asset_map.get(&resolved) {
            return Some(existing.clone());
        }

        let assets_dir = self.output_root.join("assets");
        std::fs::create_dir_all(&assets_dir).ok()?;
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
        std::fs::copy(&resolved, &dst).ok()?;
        self.assets_copied += 1;
        self.copied_asset_map.insert(resolved, filename.clone());
        Some(filename)
    }

    fn render_database_table(&self, database_id: &Id) -> CoreResult<(String, String)> {
        let props = self.store.list_db_properties(database_id)?;
        let rows = self.store.list_db_rows(database_id)?;
        Ok((
            format_database_markdown(&props, &rows),
            format_database_csv(&props, &rows),
        ))
    }

    fn render_blocks(
        &mut self,
        blocks: &[Block],
        depth_from_root: usize,
    ) -> CoreResult<String> {
        let mut by_parent: HashMap<Option<Id>, Vec<&Block>> = HashMap::new();
        for b in blocks {
            by_parent
                .entry(b.parent_block_id.clone())
                .or_default()
                .push(b);
        }
        for siblings in by_parent.values_mut() {
            siblings.sort_by(|a, b| a.position.cmp(&b.position).then_with(|| a.id.cmp(&b.id)));
        }

        let asset_prefix = "../".repeat(depth_from_root);
        let mut out = String::new();
        self.visit_blocks(None, 0, &by_parent, &asset_prefix, &mut out)?;
        Ok(out)
    }

    fn visit_blocks(
        &mut self,
        parent: Option<&Id>,
        indent_level: usize,
        by_parent: &HashMap<Option<Id>, Vec<&Block>>,
        asset_prefix: &str,
        out: &mut String,
    ) -> CoreResult<()> {
        let key = parent.cloned();
        let Some(siblings) = by_parent.get(&key) else {
            return Ok(());
        };
        let indent = "  ".repeat(indent_level);
        let mut numbered = 0usize;

        for block in siblings {
            let text = block.content.plain_text();
            if matches!(block.kind, BlockKind::NumberedList) {
                numbered += 1;
            } else {
                numbered = 0;
            }

            match &block.kind {
                BlockKind::Paragraph => {
                    if !text.trim().is_empty() {
                        out.push_str(&format!("{indent}{text}\n\n"));
                    }
                }
                BlockKind::Heading { level } => {
                    let hashes = match level {
                        1 => "#",
                        2 => "##",
                        _ => "###",
                    };
                    out.push_str(&format!("{hashes} {text}\n\n"));
                }
                BlockKind::BulletedList => {
                    out.push_str(&format!("{indent}- {text}\n"));
                }
                BlockKind::NumberedList => {
                    out.push_str(&format!("{indent}{numbered}. {text}\n"));
                }
                BlockKind::Todo { checked } => {
                    let mark = if *checked { "x" } else { " " };
                    out.push_str(&format!("{indent}- [{mark}] {text}\n"));
                }
                BlockKind::Toggle { .. } => {
                    out.push_str(&format!("{indent}- **{text}**\n"));
                }
                BlockKind::Quote => {
                    for line in text.lines() {
                        out.push_str(&format!("{indent}> {line}\n"));
                    }
                    out.push('\n');
                }
                BlockKind::Callout { icon, .. } => {
                    let prefix = if icon.is_empty() { "💡" } else { icon.as_str() };
                    out.push_str(&format!("{indent}> {prefix} {text}\n\n"));
                }
                BlockKind::Divider => {
                    out.push_str(&format!("{indent}---\n\n"));
                }
                BlockKind::Code { language } => {
                    out.push_str(&format!("```{language}\n{text}\n```\n\n"));
                }
                BlockKind::Image { url, caption, .. } => {
                    let alt = if !caption.trim().is_empty() {
                        caption.trim()
                    } else if !text.trim().is_empty() {
                        text.trim()
                    } else {
                        "image"
                    };
                    if let Some(raw_url) = url.as_deref().filter(|u| !u.trim().is_empty()) {
                        if let Some(asset_name) = self.copy_local_asset(raw_url) {
                            out.push_str(&format!(
                                "{indent}![{alt}]({asset_prefix}assets/{asset_name})\n\n"
                            ));
                        } else {
                            out.push_str(&format!("{indent}![{alt}]({raw_url})\n\n"));
                        }
                    }
                }
                BlockKind::File { name, .. } => {
                    let display = if name.trim().is_empty() {
                        "attachment"
                    } else {
                        name.trim()
                    };
                    if let Some(asset_name) = self.copy_local_asset(&text) {
                        out.push_str(&format!(
                            "{indent}- 📎 [{display}]({asset_prefix}assets/{asset_name})\n\n"
                        ));
                    } else {
                        out.push_str(&format!("{indent}- 📎 {display}\n\n"));
                    }
                }
                BlockKind::SimpleTable {
                    has_header_row,
                    rows,
                } => {
                    if !rows.is_empty() {
                        let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
                        if cols > 0 {
                            for (r_idx, r) in rows.iter().enumerate() {
                                out.push('|');
                                for c in 0..cols {
                                    let cell = r.get(c).map(String::as_str).unwrap_or("");
                                    out.push(' ');
                                    out.push_str(&escape_md_cell(cell));
                                    out.push_str(" |");
                                }
                                out.push('\n');
                                if r_idx == 0 && *has_header_row {
                                    out.push('|');
                                    for _ in 0..cols {
                                        out.push_str(" --- |");
                                    }
                                    out.push('\n');
                                }
                            }
                            out.push('\n');
                        }
                    }
                }
                BlockKind::Math { expression } => {
                    let expr = if expression.is_empty() {
                        text.as_str()
                    } else {
                        expression.as_str()
                    };
                    out.push_str(&format!("$$\n{expr}\n$$\n\n"));
                }
                BlockKind::Mermaid { source } => {
                    let src = if source.is_empty() {
                        text.as_str()
                    } else {
                        source.as_str()
                    };
                    out.push_str(&format!("```mermaid\n{src}\n```\n\n"));
                }
                BlockKind::TableOfContents => {
                    out.push_str(&format!("{indent}<!-- Table of Contents -->\n\n"));
                }
                BlockKind::SubPage { target_page_id } => {
                    let title = self
                        .page_by_id
                        .get(target_page_id)
                        .map(|p| p.title.as_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or("Subpage");
                    let stem = sanitize_filename(title);
                    out.push_str(&format!("{indent}- 📄 [{title}](./{stem}.md)\n"));
                }
                BlockKind::InlineDatabase { database_id } => {
                    if let Ok((md_table, _)) = self.render_database_table(database_id)
                        && !md_table.is_empty()
                    {
                        out.push_str(&md_table);
                        out.push('\n');
                    }
                }
                BlockKind::ColumnList | BlockKind::Column { .. } => {}
            }

            if by_parent.contains_key(&Some(block.id.clone())) {
                self.visit_blocks(
                    Some(&block.id),
                    indent_level + 1,
                    by_parent,
                    asset_prefix,
                    out,
                )?;
            }
        }
        Ok(())
    }

    fn export_tree(
        &mut self,
        parent_id: Option<&Id>,
        dir: &Path,
        rel_dir: &str,
        depth: usize,
        report: &mut ExportReport,
    ) -> CoreResult<()> {
        if depth > 12 {
            return Ok(());
        }
        let siblings = self
            .children_by_parent
            .get(&parent_id.cloned())
            .cloned()
            .unwrap_or_default();
        if siblings.is_empty() {
            return Ok(());
        }

        std::fs::create_dir_all(dir)
            .map_err(|e| CoreError::InvalidInput(format!("create_dir {}: {e}", dir.display())))?;

        let mut used_stems = HashSet::new();
        for page in siblings {
            if page.kind == PageKind::Row {
                continue;
            }
            let title = if page.title.trim().is_empty() {
                "Untitled"
            } else {
                page.title.trim()
            };
            let base_stem = sanitize_filename(title);
            let stem = allocate_unique_stem(&mut used_stems, &base_stem);
            let md_path = dir.join(format!("{stem}.md"));
            let rel_md = if rel_dir.is_empty() {
                format!("{stem}.md")
            } else {
                format!("{rel_dir}/{stem}.md")
            };

            let mut md = String::new();
            let icon_prefix = page
                .icon
                .as_deref()
                .filter(|ic| !ic.is_empty())
                .map(|ic| format!("{ic} "))
                .unwrap_or_default();
            md.push_str(&format!("# {icon_prefix}{title}\n\n"));

            match page.kind {
                PageKind::Database => {
                    let (md_table, csv_raw) = self.render_database_table(&page.id)?;
                    if !md_table.is_empty() {
                        md.push_str(&md_table);
                        md.push('\n');
                    }
                    let csv_path = dir.join(format!("{stem}.csv"));
                    std::fs::write(&csv_path, csv_raw).map_err(|e| {
                        CoreError::InvalidInput(format!("write {}: {e}", csv_path.display()))
                    })?;
                    report.databases_exported += 1;
                }
                PageKind::Page | PageKind::Row => {
                    let blocks = self.store.list_blocks(&page.id)?;
                    let body = self.render_blocks(&blocks, depth)?;
                    md.push_str(&body);
                    report.pages_exported += 1;
                }
            }

            std::fs::write(&md_path, md)
                .map_err(|e| CoreError::InvalidInput(format!("write {}: {e}", md_path.display())))?;

            let idx_indent = "  ".repeat(depth);
            self.index_lines
                .push(format!("{idx_indent}- [{icon_prefix}{title}](./{rel_md})"));

            // 若存在非 Row 子页面，在同名子目录下递归导出
            let has_non_row_children = self
                .children_by_parent
                .get(&Some(page.id.clone()))
                .is_some_and(|kids| kids.iter().any(|k| k.kind != PageKind::Row));
            if has_non_row_children {
                let child_dir = dir.join(&stem);
                let child_rel = if rel_dir.is_empty() {
                    stem.clone()
                } else {
                    format!("{rel_dir}/{stem}")
                };
                self.export_tree(Some(&page.id), &child_dir, &child_rel, depth + 1, report)?;
            }
        }
        Ok(())
    }
}

fn format_database_markdown(props: &[DbProperty], rows: &[DbRow]) -> String {
    if props.is_empty() {
        return String::new();
    }
    let mut md = String::new();
    md.push('|');
    for p in props {
        md.push(' ');
        md.push_str(&escape_md_cell(&p.name));
        md.push_str(" |");
    }
    md.push('\n');
    md.push('|');
    for _ in props {
        md.push_str(" --- |");
    }
    md.push('\n');

    for r in rows {
        md.push('|');
        for p in props {
            let cell = if p.prop_type == PropertyType::Title {
                r.page.title.clone()
            } else {
                r.values
                    .get(&p.id)
                    .map(|v| v.display_text())
                    .unwrap_or_default()
            };
            md.push(' ');
            md.push_str(&escape_md_cell(&cell));
            md.push_str(" |");
        }
        md.push('\n');
    }
    md
}

pub fn format_database_csv(props: &[DbProperty], rows: &[DbRow]) -> String {
    if props.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    let header: Vec<String> = props.iter().map(|p| escape_csv_cell(&p.name)).collect();
    out.push_str(&header.join(","));
    out.push('\n');
    for r in rows {
        let cells: Vec<String> = props
            .iter()
            .map(|p| {
                let raw = if p.prop_type == PropertyType::Title {
                    r.page.title.clone()
                } else {
                    r.values
                        .get(&p.id)
                        .map(|v| v.display_text())
                        .unwrap_or_default()
                };
                escape_csv_cell(&raw)
            })
            .collect();
        out.push_str(&cells.join(","));
        out.push('\n');
    }
    out
}

/// 将单页渲染为标准 Markdown 字符串（用于单页导出或剪贴板复制）
pub fn render_page_markdown(store: &dyn Store, page: &Page) -> CoreResult<String> {
    let all_pages = store.list_all_active_pages()?;
    let page_by_id: HashMap<Id, Page> = all_pages
        .into_iter()
        .map(|p| (p.id.clone(), p))
        .collect();
    let tmp = std::env::temp_dir();
    let mut ctx = ExportCtx {
        store,
        output_root: &tmp,
        asset_source_root: None,
        assets_copied: 0,
        copied_asset_map: HashMap::new(),
        used_asset_names: HashSet::new(),
        page_by_id,
        children_by_parent: HashMap::new(),
        index_lines: Vec::new(),
    };
    let mut md = format!("# {}\n\n", page.title);
    if page.kind == PageKind::Database {
        let (table, _) = ctx.render_database_table(&page.id)?;
        md.push_str(&table);
    } else {
        let blocks = store.list_blocks(&page.id)?;
        md.push_str(&ctx.render_blocks(&blocks, 0)?);
    }
    Ok(md)
}

/// 将整个 Runotion 工作区导出为嵌套 Markdown 文件夹（含 `INDEX.md`、`assets/` 图片与数据库 `.csv`）
pub fn export_workspace_markdown(
    store: &dyn Store,
    output_dir: &Path,
    asset_source_root: Option<&Path>,
) -> CoreResult<ExportReport> {
    std::fs::create_dir_all(output_dir)
        .map_err(|e| CoreError::InvalidInput(format!("create_dir {}: {e}", output_dir.display())))?;

    let all_pages = store.list_all_active_pages()?;
    let active_ids: HashSet<Id> = all_pages.iter().map(|p| p.id.clone()).collect();
    let mut page_by_id = HashMap::with_capacity(all_pages.len());
    let mut children_by_parent: HashMap<Option<Id>, Vec<Page>> = HashMap::new();

    for p in all_pages {
        page_by_id.insert(p.id.clone(), p.clone());
        // 父页面已进回收站或不存在时，按根节点导出避免漏页
        let effective_parent = p
            .parent_id
            .as_ref()
            .filter(|pid| active_ids.contains(*pid))
            .cloned();
        children_by_parent
            .entry(effective_parent)
            .or_default()
            .push(p);
    }
    for list in children_by_parent.values_mut() {
        list.sort_by(|a, b| a.position.cmp(&b.position).then_with(|| a.id.cmp(&b.id)));
    }

    let mut report = ExportReport {
        output_dir: output_dir.to_path_buf(),
        ..ExportReport::default()
    };
    let mut ctx = ExportCtx {
        store,
        output_root: output_dir,
        asset_source_root,
        assets_copied: 0,
        copied_asset_map: HashMap::new(),
        used_asset_names: HashSet::new(),
        page_by_id,
        children_by_parent,
        index_lines: Vec::new(),
    };

    ctx.export_tree(None, output_dir, "", 0, &mut report)?;
    report.assets_copied = ctx.assets_copied;

    let mut index_md = String::from("# Runotion Workspace Export\n\n");
    index_md.push_str(&format!(
        "- Pages: {}\n- Databases: {}\n- Assets: {}\n\n## Contents\n\n",
        report.pages_exported, report.databases_exported, report.assets_copied
    ));
    for line in &ctx.index_lines {
        index_md.push_str(line);
        index_md.push('\n');
    }
    let index_path = output_dir.join("INDEX.md");
    std::fs::write(&index_path, index_md)
        .map_err(|e| CoreError::InvalidInput(format!("write {}: {e}", index_path.display())))?;

    Ok(report)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::import::import_path;
    use crate::model::{PageStyle, RichText};
    use crate::repo::{CreatePageInput, SqliteStore};

    #[test]
    fn sanitize_filename_handles_special_chars() {
        assert_eq!(sanitize_filename("  产品/规划: Q1? "), "产品_规划_ Q1_");
        assert_eq!(sanitize_filename("..."), "Untitled");
        assert_eq!(sanitize_filename(""), "Untitled");
    }

    #[test]
    fn export_workspace_markdown_tree_assets_and_databases() {
        let store = SqliteStore::open_in_memory("exp-test").unwrap();
        let tmp_root = std::env::temp_dir().join(format!("runotion-exp-test-{}", Id::new()));
        let media_dir = tmp_root.join("media");
        let out_dir = tmp_root.join("exported");
        std::fs::create_dir_all(&media_dir).unwrap();

        // 写入一个虚拟本地图片资产
        let sample_img = media_dir.join("arch.png");
        std::fs::write(&sample_img, b"PNG-MOCK-BYTES").unwrap();

        let root_page = store
            .create_page(CreatePageInput {
                parent_id: None,
                kind: PageKind::Page,
                title: "项目总览".into(),
                icon: Some("📘".into()),
                cover: None,
                style: PageStyle::default(),
                after_id: None,
            })
            .unwrap();
        let b1 = store
            .create_block(
                &root_page.id,
                None,
                None,
                BlockKind::Heading { level: 2 },
                RichText::from_plain("里程碑"),
            )
            .unwrap();
        let b2 = store
            .create_block(
                &root_page.id,
                None,
                Some(&b1.id),
                BlockKind::Todo { checked: true },
                RichText::from_plain("完成全库导出"),
            )
            .unwrap();
        let tog = store
            .create_block(
                &root_page.id,
                None,
                Some(&b2.id),
                BlockKind::Toggle { collapsed: true },
                RichText::from_plain("隐藏备注"),
            )
            .unwrap();
        let _child_b = store
            .create_block(
                &root_page.id,
                Some(tog.id.clone()),
                None,
                BlockKind::Paragraph,
                RichText::from_plain("折叠块内正文绝不丢失"),
            )
            .unwrap();
        let _img_b = store
            .create_block(
                &root_page.id,
                None,
                Some(&tog.id),
                BlockKind::Image {
                    file_id: None,
                    url: Some("media/arch.png".into()),
                    caption: "架构图".into(),
                    width_pct: 100,
                },
                RichText::empty(),
            )
            .unwrap();

        // 子页面 + 数据库
        let child_page = store
            .create_page(CreatePageInput {
                parent_id: Some(root_page.id.clone()),
                kind: PageKind::Page,
                title: "设计细节".into(),
                icon: None,
                cover: None,
                style: PageStyle::default(),
                after_id: None,
            })
            .unwrap();
        let _ = store
            .create_block(
                &child_page.id,
                None,
                None,
                BlockKind::Code {
                    language: "rust".into(),
                },
                RichText::from_plain("fn run() {}"),
            )
            .unwrap();
        let _db = store
            .create_default_database(None, "任务台账".into(), Some("🗂️".into()))
            .unwrap();

        let report =
            export_workspace_markdown(&store, &out_dir, Some(&tmp_root)).unwrap();
        assert_eq!(report.pages_exported, 2);
        assert_eq!(report.databases_exported, 1);
        assert_eq!(report.assets_copied, 1);

        let root_md = std::fs::read_to_string(out_dir.join("项目总览.md")).unwrap();
        assert!(root_md.contains("## 里程碑"));
        assert!(root_md.contains("- [x] 完成全库导出"));
        assert!(root_md.contains("折叠块内正文绝不丢失"));
        assert!(root_md.contains("![架构图](assets/arch.png)"));
        assert!(out_dir.join("assets/arch.png").is_file());
        assert!(out_dir.join("项目总览/设计细节.md").is_file());
        assert!(out_dir.join("任务台账.md").is_file());
        assert!(out_dir.join("任务台账.csv").is_file());
        assert!(out_dir.join("INDEX.md").is_file());

        // 回环验证：导出的文件夹可以直接通过 import_path 导回另一个空库
        let store2 = SqliteStore::open_in_memory("reimp-test").unwrap();
        let imp = import_path(&store2, &out_dir, None).unwrap();
        assert!(imp.pages_created >= 3);
        assert_eq!(imp.databases_created, 1);

        let _ = std::fs::remove_dir_all(&tmp_root);
    }
}
