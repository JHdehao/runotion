//! 全工作区 Markdown 文件夹导出：保留页面树层级、复制本地图片资源、数据库同步导出 Markdown 表格与 CSV。

mod assets;
mod markdown;

pub use markdown::{export_workspace_markdown, format_database_csv, render_page_markdown};

use crate::id::Id;
use crate::model::Page;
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

fn is_combining_mark(ch: char) -> bool {
    matches!(
        ch,
        '\u{0300}'..='\u{036F}'
            | '\u{1AB0}'..='\u{1AFF}'
            | '\u{1DC0}'..='\u{1DFF}'
            | '\u{20D0}'..='\u{20FF}'
            | '\u{FE20}'..='\u{FE2F}'
    )
}

/// 将常见拉丁重音字符折叠为 ASCII 基字母，使 NFC/NFD 与大小写变体映射到同一冲突键
fn fold_latin_char(ch: char) -> Option<char> {
    if is_combining_mark(ch) {
        return None;
    }
    let folded = match ch {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' | 'ǎ' => 'a',
        'ç' | 'ć' | 'č' | 'ĉ' | 'ċ' => 'c',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'ĭ' | 'į' | 'ǐ' => 'i',
        'ñ' | 'ń' | 'ň' | 'ņ' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' | 'ǒ' => 'o',
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' | 'ǔ' => 'u',
        'ý' | 'ÿ' | 'ŷ' => 'y',
        'ß' => 's',
        'ž' | 'ź' | 'ż' => 'z',
        'š' | 'ś' | 'ş' => 's',
        'ř' | 'ŕ' => 'r',
        'ť' | 'ţ' => 't',
        'ď' | 'đ' => 'd',
        'ľ' | 'ĺ' | 'ł' => 'l',
        _ => ch,
    };
    Some(folded)
}

fn filename_collision_key(raw: &str) -> String {
    raw.chars()
        .flat_map(char::to_lowercase)
        .filter_map(fold_latin_char)
        .collect()
}

fn allocate_unique_stem(used: &mut HashSet<String>, base: &str) -> String {
    if used.insert(filename_collision_key(base)) {
        return base.to_string();
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{base}-{n}");
        if used.insert(filename_collision_key(&candidate)) {
            return candidate;
        }
        n += 1;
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
    page_rel_paths: HashMap<Id, String>,
    planned_stems: HashMap<Id, String>,
    index_lines: Vec<String>,
}
