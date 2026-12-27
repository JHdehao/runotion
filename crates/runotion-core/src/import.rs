//! Phase 4：Markdown 单文件/目录导入与 Notion CSV 数据库导出导入

use crate::database::{
    DbProperty, DbView, DbViewConfig, DbViewType, PropertyConfig, PropertyType, PropertyValue,
    parse_iso_ymd,
};
use crate::error::{CoreError, CoreResult};
use crate::id::{Id, now_ms};
use crate::model::{BlockKind, Page, PageKind, PageStyle, RichText};
use crate::repo::{CreatePageInput, Store};
use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportReport {
    pub pages_created: usize,
    pub databases_created: usize,
    pub blocks_created: usize,
    pub rows_created: usize,
    /// 超过最大递归深度而被跳过的子目录数量（避免静默丢数据无感知）
    pub skipped_entries: usize,
    pub root_page_ids: Vec<Id>,
}

/// 剥离 Notion 导出文件名尾部自带的 32 位十六进制 UUID（例如 `产品规划 3a4b...8d` → `产品规划`）
pub fn strip_notion_export_suffix(stem: &str) -> String {
    let trimmed = stem.trim();
    if let Some((prefix, suffix)) = trimmed.rsplit_once(' ')
        && suffix.len() == 32
        && suffix.chars().all(|c| c.is_ascii_hexdigit())
    {
        let clean = prefix.trim();
        if !clean.is_empty() {
            return clean.to_string();
        }
    }
    trimmed.to_string()
}

/// 将标准 Markdown 文本解析为 Runotion 块序列（支持标题、待办、列表、引用、围栏代码块、分割线）
pub fn parse_markdown_to_blocks(md: &str) -> Vec<(BlockKind, String)> {
    let md = md.strip_prefix('\u{feff}').unwrap_or(md);
    let mut blocks = Vec::new();
    let mut in_code = false;
    let mut code_lang = String::new();
    let mut code_lines: Vec<String> = Vec::new();

    for raw_line in md.lines() {
        let line = raw_line.trim_end_matches('\r');
        let trimmed = line.trim();

        if let Some(rest) = trimmed.strip_prefix("```") {
            if in_code {
                blocks.push((
                    BlockKind::Code {
                        language: if code_lang.is_empty() {
                            "text".to_string()
                        } else {
                            code_lang.clone()
                        },
                    },
                    code_lines.join("\n"),
                ));
                code_lines.clear();
                code_lang.clear();
                in_code = false;
            } else {
                in_code = true;
                code_lang = rest.trim().to_string();
            }
            continue;
        }
        if in_code {
            code_lines.push(line.to_string());
            continue;
        }
        if trimmed.is_empty() {
            continue;
        }
        if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            blocks.push((BlockKind::Divider, String::new()));
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("### ") {
            blocks.push((BlockKind::Heading { level: 3 }, rest.trim().to_string()));
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("## ") {
            blocks.push((BlockKind::Heading { level: 2 }, rest.trim().to_string()));
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("# ") {
            blocks.push((BlockKind::Heading { level: 1 }, rest.trim().to_string()));
            continue;
        }
        if let Some(rest) = trimmed
            .strip_prefix("- [x] ")
            .or_else(|| trimmed.strip_prefix("- [X] "))
            .or_else(|| trimmed.strip_prefix("* [x] "))
        {
            blocks.push((
                BlockKind::Todo { checked: true },
                rest.trim().to_string(),
            ));
            continue;
        }
        if let Some(rest) = trimmed
            .strip_prefix("- [ ] ")
            .or_else(|| trimmed.strip_prefix("* [ ] "))
        {
            blocks.push((
                BlockKind::Todo { checked: false },
                rest.trim().to_string(),
            ));
            continue;
        }
        if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            blocks.push((BlockKind::BulletedList, rest.trim().to_string()));
            continue;
        }
        if let Some((num, rest)) = trimmed.split_once(". ")
            && !num.is_empty()
            && num.chars().all(|c| c.is_ascii_digit())
        {
            blocks.push((BlockKind::NumberedList, rest.trim().to_string()));
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("> ") {
            blocks.push((BlockKind::Quote, rest.trim().to_string()));
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("![")
            && let Some((alt, after_alt)) = rest.split_once("](")
            && let Some(src) = after_alt.strip_suffix(')')
            && !src.trim().is_empty()
        {
            blocks.push((
                BlockKind::Image {
                    file_id: None,
                    url: Some(src.trim().to_string()),
                    caption: alt.trim().to_string(),
                    width_pct: 100,
                },
                String::new(),
            ));
            continue;
        }
        blocks.push((BlockKind::Paragraph, line.to_string()));
    }

    if in_code && !code_lines.is_empty() {
        blocks.push((
            BlockKind::Code {
                language: if code_lang.is_empty() {
                    "text".to_string()
                } else {
                    code_lang
                },
            },
            code_lines.join("\n"),
        ));
    }
    blocks
}

/// 从 Markdown 字符串导入为独立页面
pub fn import_markdown_text(
    store: &dyn Store,
    title: &str,
    markdown: &str,
    parent_id: Option<Id>,
) -> CoreResult<(Page, usize)> {
    let parsed = parse_markdown_to_blocks(markdown);
    let derived_title = if !title.trim().is_empty() {
        strip_notion_export_suffix(title)
    } else if let Some((BlockKind::Heading { level: 1 }, h1)) = parsed.first() {
        h1.clone()
    } else {
        "导入的文档".to_string()
    };

    let page = store.create_page(CreatePageInput {
        parent_id,
        kind: PageKind::Page,
        title: derived_title,
        icon: Some("📄".to_string()),
        cover: None,
        style: PageStyle::default(),
        after_id: None,
    })?;

    let payloads: Vec<(BlockKind, RichText)> = parsed
        .into_iter()
        .map(|(kind, text)| (kind, RichText::from_plain(text)))
        .collect();
    let count = store.create_blocks_append(&page.id, &payloads)?.len();
    Ok((page, count))
}

/// RFC 4180 CSV 解析（支持引号、双引号转义与字段内逗号）
pub fn parse_csv_rows(csv: &str) -> Vec<Vec<String>> {
    let csv = csv.strip_prefix('\u{feff}').unwrap_or(csv);
    let mut rows = Vec::new();
    let mut cur_row = Vec::new();
    let mut cur_cell = String::new();
    let mut in_quotes = false;
    let chars: Vec<char> = csv.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];
        if in_quotes {
            if ch == '"' {
                if chars.get(i + 1) == Some(&'"') {
                    cur_cell.push('"');
                    i += 2;
                    continue;
                }
                in_quotes = false;
            } else {
                cur_cell.push(ch);
            }
            i += 1;
            continue;
        }
        match ch {
            '"' => in_quotes = true,
            ',' => {
                cur_row.push(cur_cell.trim().to_string());
                cur_cell.clear();
            }
            '\n' => {
                cur_row.push(cur_cell.trim().to_string());
                cur_cell.clear();
                if cur_row.iter().any(|c| !c.is_empty()) {
                    rows.push(std::mem::take(&mut cur_row));
                } else {
                    cur_row.clear();
                }
            }
            '\r' => {}
            _ => cur_cell.push(ch),
        }
        i += 1;
    }
    if !cur_cell.is_empty() || !cur_row.is_empty() {
        cur_row.push(cur_cell.trim().to_string());
        if cur_row.iter().any(|c| !c.is_empty()) {
            rows.push(cur_row);
        }
    }
    rows
}

fn infer_column_type(samples: &[&str]) -> PropertyType {
    let non_empty: Vec<&str> = samples
        .iter()
        .copied()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if non_empty.is_empty() {
        return PropertyType::Text;
    }
    if non_empty.iter().all(|s| {
        matches!(
            s.to_ascii_lowercase().as_str(),
            "true" | "false" | "yes" | "no" | "✓" | "checked" | "unchecked"
        )
    }) {
        return PropertyType::Checkbox;
    }
    if non_empty.iter().all(|s| s.parse::<f64>().is_ok()) {
        return PropertyType::Number;
    }
    if non_empty.iter().all(|s| parse_iso_ymd(s).is_some()) {
        return PropertyType::Date;
    }
    if non_empty
        .iter()
        .all(|s| s.starts_with("http://") || s.starts_with("https://"))
    {
        return PropertyType::Url;
    }
    PropertyType::Text
}

fn parse_cell_value(pt: PropertyType, raw: &str) -> PropertyValue {
    let s = raw.trim();
    if s.is_empty() {
        return PropertyValue::Empty;
    }
    match pt {
        PropertyType::Checkbox => PropertyValue::Checkbox {
            value: matches!(
                s.to_ascii_lowercase().as_str(),
                "true" | "yes" | "1" | "✓" | "checked"
            ),
        },
        PropertyType::Number => s
            .parse::<f64>()
            .map(|value| PropertyValue::Number { value })
            .unwrap_or_else(|_| PropertyValue::Text {
                value: s.to_string(),
            }),
        PropertyType::Date => PropertyValue::Date {
            start: s.chars().take(10).collect(),
            end: None,
        },
        PropertyType::Url => PropertyValue::Url {
            value: s.to_string(),
        },
        _ => PropertyValue::Text {
            value: s.to_string(),
        },
    }
}

/// 将 Notion 导出的 CSV 导入为可浏览多视图数据库
pub fn import_csv_database(
    store: &dyn Store,
    title: &str,
    csv_text: &str,
    parent_id: Option<Id>,
) -> CoreResult<(Page, usize)> {
    let table = parse_csv_rows(csv_text);
    if table.is_empty() {
        return Err(CoreError::InvalidInput("empty csv".into()));
    }
    let headers = &table[0];
    let data_rows = &table[1..];

    let db = store.create_page(CreatePageInput {
        parent_id,
        kind: PageKind::Database,
        title: strip_notion_export_suffix(title),
        icon: Some("🗂️".to_string()),
        cover: None,
        style: PageStyle {
            full_width: true,
            ..Default::default()
        },
        after_id: None,
    })?;

    let mut props = Vec::new();
    for (col_idx, col_name) in headers.iter().enumerate() {
        let pt = if col_idx == 0 {
            PropertyType::Title
        } else {
            let samples: Vec<&str> = data_rows
                .iter()
                .filter_map(|r| r.get(col_idx).map(String::as_str))
                .collect();
            infer_column_type(&samples)
        };
        let prop = store.upsert_db_property(&DbProperty {
            id: Id::new(),
            database_id: db.id.clone(),
            name: if col_name.is_empty() {
                format!("列 {}", col_idx + 1)
            } else {
                col_name.clone()
            },
            prop_type: pt,
            config: PropertyConfig::default(),
            ai_autofill: None,
            position: format!("a{col_idx:03}"),
            updated_at: now_ms(),
            hlc: String::new(),
        })?;
        props.push(prop);
    }

    // 为导入的数据库建立默认 5 视图
    for (idx, (name, vt)) in [
        ("表格视图", DbViewType::Table),
        ("看板视图", DbViewType::Board),
        ("日历视图", DbViewType::Calendar),
        ("列表视图", DbViewType::List),
        ("画廊视图", DbViewType::Gallery),
    ]
    .into_iter()
    .enumerate()
    {
        store.upsert_db_view(&DbView {
            id: Id::new(),
            database_id: db.id.clone(),
            name: name.to_string(),
            view_type: vt,
            config: DbViewConfig::default(),
            position: format!("a{idx:03}"),
            updated_at: now_ms(),
            hlc: String::new(),
        })?;
    }

    let mut rows_payload: Vec<(String, Vec<(Id, PropertyValue)>)> =
        Vec::with_capacity(data_rows.len());
    for r in data_rows {
        let row_title = r
            .first()
            .map(String::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("未命名记录")
            .to_string();
        let mut vals = Vec::new();
        for (col_idx, prop) in props.iter().enumerate().skip(1) {
            if let Some(cell) = r.get(col_idx) {
                let v = parse_cell_value(prop.prop_type, cell);
                if !v.is_empty() {
                    vals.push((prop.id.clone(), v));
                }
            }
        }
        rows_payload.push((row_title, vals));
    }
    let row_count = store.create_db_rows(&db.id, &rows_payload)?;

    Ok((db, row_count))
}

/// 递归导入本地 Markdown / Notion 导出目录（保留子目录层级为页面树）
pub fn import_path(
    store: &dyn Store,
    path: &Path,
    parent_id: Option<Id>,
) -> CoreResult<ImportReport> {
    if !path.exists() {
        return Err(CoreError::InvalidInput(format!(
            "import path does not exist: {}",
            path.display()
        )));
    }
    let mut report = ImportReport::default();
    if path.is_file() {
        import_single_file(store, path, parent_id, &mut report)?;
        return Ok(report);
    }
    import_dir_recursive(store, path, parent_id, &mut report, 0)?;
    Ok(report)
}

fn import_single_file(
    store: &dyn Store,
    file: &Path,
    parent_id: Option<Id>,
    report: &mut ImportReport,
) -> CoreResult<()> {
    let ext = file
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let stem = file
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("导入文档");
    let supported = matches!(ext.as_str(), "md" | "markdown" | "txt" | "csv");
    if !supported {
        report.skipped_entries += 1;
        return Ok(());
    }
    let raw = match std::fs::read_to_string(file) {
        Ok(raw) => raw,
        Err(_) => {
            report.skipped_entries += 1;
            return Ok(());
        }
    };
    let raw = raw.strip_prefix('\u{feff}').unwrap_or(&raw);

    match ext.as_str() {
        "md" | "markdown" | "txt" => {
            let (page, blocks) = import_markdown_text(store, stem, raw, parent_id)?;
            report.pages_created += 1;
            report.blocks_created += blocks;
            report.root_page_ids.push(page.id);
        }
        "csv" => {
            let (db, rows) = import_csv_database(store, stem, raw, parent_id)?;
            report.databases_created += 1;
            report.rows_created += rows;
            report.root_page_ids.push(db.id);
        }
        _ => {}
    }
    Ok(())
}

const MAX_IMPORT_DEPTH: usize = 12;

fn import_dir_recursive(
    store: &dyn Store,
    dir: &Path,
    parent_id: Option<Id>,
    report: &mut ImportReport,
    depth: usize,
) -> CoreResult<()> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| CoreError::InvalidInput(format!("read_dir {}: {e}", dir.display())))?
        .filter_map(Result::ok)
        .collect();
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let p = entry.path();
        if p.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with('.'))
        {
            continue;
        }
        if p.is_file() {
            import_single_file(store, &p, parent_id.clone(), report)?;
        } else if p.is_dir() {
            if depth >= MAX_IMPORT_DEPTH {
                report.skipped_entries += 1;
                continue;
            }
            let folder_name = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("文件夹");
            let folder_page = store.create_page(CreatePageInput {
                parent_id: parent_id.clone(),
                kind: PageKind::Page,
                title: strip_notion_export_suffix(folder_name),
                icon: Some("📁".to_string()),
                cover: None,
                style: PageStyle::default(),
                after_id: None,
            })?;
            report.pages_created += 1;
            if depth == 0 {
                report.root_page_ids.push(folder_page.id.clone());
            }
            import_dir_recursive(store, &p, Some(folder_page.id), report, depth + 1)?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::repo::SqliteStore;

    #[test]
    fn strip_notion_uuid_suffix_works() {
        assert_eq!(
            strip_notion_export_suffix("产品路线图 3a4b5c6d7e8f9a0b1c2d3e4f5a6b7c8d"),
            "产品路线图"
        );
        assert_eq!(strip_notion_export_suffix("普通文档 2026"), "普通文档 2026");
    }

    #[test]
    fn markdown_and_csv_import_roundtrip() {
        let store = SqliteStore::open_in_memory("imp-test").unwrap();
        let md = "# 周报\n\n- [x] 完成数据库\n- [ ] 完成同步\n> 保持专注\n\n```rust\nfn main() {}\n```\n---";
        let (page, n) =
            import_markdown_text(&store, "我的周报 a1b2c3d4e5f60718293a4b5c6d7e8f90", md, None)
                .unwrap();
        assert_eq!(page.title, "我的周报");
        assert_eq!(n, 6);
        assert_eq!(store.list_blocks(&page.id).unwrap().len(), 6);

        let csv = "名称,工时,完成,日期\n\"任务 A, 重要\",4,true,2026-12-26\n任务 B,2.5,false,2026-12-28\n";
        let (db, rows) = import_csv_database(&store, "任务导出", csv, None).unwrap();
        assert_eq!(db.kind, PageKind::Database);
        assert_eq!(rows, 2);
        let props = store.list_db_properties(&db.id).unwrap();
        assert_eq!(props[1].prop_type, PropertyType::Number);
        assert_eq!(props[2].prop_type, PropertyType::Checkbox);
        assert_eq!(props[3].prop_type, PropertyType::Date);
    }

    #[test]
    fn bom_is_stripped_for_markdown_and_csv() {
        let store = SqliteStore::open_in_memory("imp-bom").unwrap();
        let (page, _) = import_markdown_text(&store, "", "\u{feff}# 标题\n正文", None).unwrap();
        assert_eq!(page.title, "标题");

        let (db, _) = import_csv_database(
            &store,
            "bom-csv",
            "\u{feff}名称,数值\nA,1\n",
            None,
        )
        .unwrap();
        let props = store.list_db_properties(&db.id).unwrap();
        assert_eq!(props[0].name, "名称");
        assert_eq!(props[1].prop_type, PropertyType::Number);
        let _ = db;
    }

    #[test]
    fn imported_columns_keep_order_beyond_ten_and_invalid_dates_are_text() {
        let store = SqliteStore::open_in_memory("imp-cols").unwrap();
        let headers: Vec<String> = (0..12).map(|i| format!("列{i}")).collect();
        let values: Vec<String> = (0..12).map(|i| i.to_string()).collect();
        let csv = format!("{}\n{}\n", headers.join(","), values.join(","));
        let (db, rows) = import_csv_database(&store, "多列", &csv, None).unwrap();
        assert_eq!(rows, 1);
        let props = store.list_db_properties(&db.id).unwrap();
        assert_eq!(props.len(), 12);
        let names: Vec<&str> = props.iter().map(|p| p.name.as_str()).collect();
        let expected: Vec<&str> = headers.iter().map(String::as_str).collect();
        assert_eq!(names, expected);

        let (bad_date_db, _) = import_csv_database(
            &store,
            "坏日期",
            "名称,日期\nA,2026-02-31\nB,2026-04-31\n",
            None,
        )
        .unwrap();
        let bad_props = store.list_db_properties(&bad_date_db.id).unwrap();
        assert_eq!(bad_props[1].prop_type, PropertyType::Text);
    }

    #[test]
    fn directory_import_skips_unsupported_and_non_utf8_files() {
        let store = SqliteStore::open_in_memory("imp-skip").unwrap();
        let root = std::env::temp_dir().join(format!("runotion-imp-skip-{}", Id::new()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("good.md"), "# ok\nbody").unwrap();
        std::fs::write(root.join("image.png"), [0x89, 0x50, 0x4e, 0x47, 0xff]).unwrap();
        std::fs::write(root.join("binary.md"), [0xff, 0xfe, 0xfd]).unwrap();
        let report = import_path(&store, &root, None).unwrap();
        assert_eq!(report.pages_created, 1);
        assert_eq!(report.skipped_entries, 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn depth_limit_reports_skipped_entries() {
        let store = SqliteStore::open_in_memory("imp-depth").unwrap();
        let root = std::env::temp_dir().join(format!("runotion-imp-depth-{}", Id::new()));
        let mut cur = root.clone();
        for i in 0..14 {
            cur = cur.join(format!("d{i}"));
        }
        std::fs::create_dir_all(&cur).unwrap();
        std::fs::write(cur.join("leaf.md"), "# leaf\ncontent").unwrap();
        let report = import_path(&store, &root, None).unwrap();
        assert!(report.skipped_entries >= 1);
        let _ = std::fs::remove_dir_all(&root);
    }
}
