//! Markdown 渲染、页面树遍历与数据库表格/CSV 导出

use super::{ExportCtx, ExportReport, allocate_unique_stem, sanitize_filename};
use crate::database::{DbProperty, DbRow, PropertyType};
use crate::error::{CoreError, CoreResult};
use crate::id::Id;
use crate::model::{Block, BlockKind, Page, PageKind};
use crate::repo::Store;
use std::collections::{HashMap, HashSet};
use std::path::Path;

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

impl ExportCtx<'_> {
    fn render_database_table(&self, database_id: &Id) -> CoreResult<(String, String)> {
        let props = self.store.list_db_properties(database_id)?;
        let rows = self.store.list_db_rows(database_id)?;
        Ok((
            format_database_markdown(&props, &rows),
            format_database_csv(&props, &rows),
        ))
    }

    fn render_blocks(&mut self, blocks: &[Block], depth_from_root: usize) -> CoreResult<String> {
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
                        if let Some(asset_name) = self.copy_local_asset(raw_url)? {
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
                    if let Some(asset_name) = self.copy_local_asset(&text)? {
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
                    if let Some(rel_md) = self.page_rel_paths.get(target_page_id) {
                        out.push_str(&format!(
                            "{indent}- 📄 [{title}]({asset_prefix}{rel_md})\n"
                        ));
                    } else {
                        let stem = sanitize_filename(title);
                        out.push_str(&format!("{indent}- 📄 [{title}](./{stem}.md)\n"));
                    }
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

    /// 预先为全部待导出页面分配唯一文件名与相对路径（记录 id → md 路径，
    /// 供 SubPage 链接解析并避免覆盖根目录保留的 `INDEX.md` / `assets/`）
    fn plan_tree(&mut self, parent_id: Option<&Id>, rel_dir: &str, depth: usize) {
        if depth > 12 {
            return;
        }
        let siblings = self
            .children_by_parent
            .get(&parent_id.cloned())
            .cloned()
            .unwrap_or_default();
        let mut used_stems = HashSet::new();
        if depth == 0 {
            used_stems.insert("index".to_string());
            used_stems.insert("assets".to_string());
        }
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
            let rel_md = if rel_dir.is_empty() {
                format!("{stem}.md")
            } else {
                format!("{rel_dir}/{stem}.md")
            };
            self.planned_stems.insert(page.id.clone(), stem.clone());
            self.page_rel_paths.insert(page.id.clone(), rel_md);
            let has_non_row_children = self
                .children_by_parent
                .get(&Some(page.id.clone()))
                .is_some_and(|kids| kids.iter().any(|k| k.kind != PageKind::Row));
            if has_non_row_children {
                let child_rel = if rel_dir.is_empty() {
                    stem
                } else {
                    format!("{rel_dir}/{stem}")
                };
                self.plan_tree(Some(&page.id), &child_rel, depth + 1);
            }
        }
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

        for page in siblings {
            if page.kind == PageKind::Row {
                continue;
            }
            let title = if page.title.trim().is_empty() {
                "Untitled"
            } else {
                page.title.trim()
            };
            let stem = self
                .planned_stems
                .get(&page.id)
                .cloned()
                .unwrap_or_else(|| sanitize_filename(title));
            let rel_md = self.page_rel_paths.get(&page.id).cloned().unwrap_or_else(|| {
                if rel_dir.is_empty() {
                    format!("{stem}.md")
                } else {
                    format!("{rel_dir}/{stem}.md")
                }
            });
            let md_path = dir.join(format!("{stem}.md"));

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
    // 纯渲染：不触碰任何文件系统路径（资源保留原始 URL）
    let mut ctx = ExportCtx {
        store,
        output_root: Path::new(""),
        asset_source_root: None,
        assets_copied: 0,
        copied_asset_map: HashMap::new(),
        used_asset_names: HashSet::new(),
        page_by_id,
        children_by_parent: HashMap::new(),
        page_rel_paths: HashMap::new(),
        planned_stems: HashMap::new(),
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
        page_rel_paths: HashMap::new(),
        planned_stems: HashMap::new(),
        index_lines: Vec::new(),
    };
    ctx.plan_tree(None, "", 0);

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
