//! 数据库行 Peek 预览抽屉（标题、属性与行内块的编辑缓冲及写回）

use super::{AppState, PeekMode, RowPeekState};
use rune::TextEdit;
use runotion_core::{
    BlockKind, DbViewConfig, Id, PropertyType, PropertyValue, RichText, Store, UpdatePagePatch,
    now_ms,
};
use std::collections::HashMap;

impl AppState {
    /// 打开数据库行 Peek 预览抽屉（桌面 Side/Center Peek，移动端 Bottom Sheet）
    pub fn open_row_peek(&mut self, database_id: &Id, row_id: &Id) {
        self.flush_peek_edits();
        let Ok(page) = self.store.get_page(row_id) else {
            return;
        };
        let props = self.store.list_db_properties(database_id).unwrap_or_default();
        // 打开 Peek 时一次性计算该行完整值（含公式/汇总列），渲染阶段不再重复全库查询
        let row_vals = self.query_row_peek_values(database_id, row_id);
        let mut prop_edits = HashMap::new();
        let mut prop_baselines = HashMap::new();
        for p in &props {
            let txt = row_vals
                .get(&p.id)
                .map(PropertyValue::display_text)
                .unwrap_or_default();
            prop_baselines.insert(p.id.clone(), txt.clone());
            prop_edits.insert(p.id.clone(), TextEdit::new(&txt));
        }

        let mut blocks = self.store.list_blocks(row_id).unwrap_or_default();
        if blocks.is_empty()
            && let Ok(b) = self.store.create_block(
                row_id,
                None,
                None,
                BlockKind::Paragraph,
                RichText::empty(),
            )
        {
            blocks.push(b);
        }
        let mut block_edits = HashMap::new();
        for b in &blocks {
            let mut e = TextEdit::new(b.content.plain_text());
            e.set_single_line(false);
            block_edits.insert(b.id.clone(), e);
        }

        self.row_peek = Some(RowPeekState {
            database_id: database_id.clone(),
            row_id: row_id.clone(),
            mode: self
                .row_peek
                .as_ref()
                .map(|p| p.mode)
                .unwrap_or(PeekMode::Side),
            title_edit: TextEdit::new(&page.title),
            title_baseline: page.title.clone(),
            prop_edits,
            prop_baselines,
            properties: props,
            row_values: row_vals,
            blocks,
            block_edits,
        });
    }

    /// 计算单行完整展示值（仅在打开 Peek 或单元格写入后调用，避免逐帧查询整库）
    pub(super) fn query_row_peek_values(&self, database_id: &Id, row_id: &Id) -> HashMap<Id, PropertyValue> {
        self.store
            .query_database(database_id, &DbViewConfig::default(), None)
            .ok()
            .and_then(|qr| qr.rows.into_iter().find(|r| r.page.id == *row_id))
            .map(|r| r.values)
            .unwrap_or_default()
    }

    /// 刷新当前打开的行 Peek 缓存值（仅在该行/库发生单元格写入后调用，避免逐帧全库查询）
    pub fn refresh_row_peek_values(&mut self) {
        let Some((db_id, row_id)) = self
            .row_peek
            .as_ref()
            .map(|p| (p.database_id.clone(), p.row_id.clone()))
        else {
            return;
        };
        let values = self.query_row_peek_values(&db_id, &row_id);
        if let Some(peek) = self.row_peek.as_mut() {
            for p in &peek.properties {
                let new_text = values
                    .get(&p.id)
                    .map(PropertyValue::display_text)
                    .unwrap_or_default();
                let baseline = peek.prop_baselines.get(&p.id).cloned();
                let untouched = baseline.as_deref()
                    == peek.prop_edits.get(&p.id).map(|e| e.text.as_str());
                if untouched && baseline.as_deref() != Some(new_text.as_str()) {
                    if let Some(edit) = peek.prop_edits.get_mut(&p.id) {
                        edit.text = new_text.clone();
                    }
                    peek.prop_baselines.insert(p.id.clone(), new_text);
                }
            }
            peek.row_values = values;
        }
    }

    pub fn flush_peek_edits(&mut self) {
        let Some(peek) = &mut self.row_peek else {
            return;
        };
        let db_id = peek.database_id.clone();
        let row_id = peek.row_id.clone();

        // 1. 同步行标题：仅在相对基线确有改动时写回，避免未触碰的旧标题覆盖外部更新
        let new_title = peek.title_edit.text.clone();
        if new_title != peek.title_baseline {
            match self.store.get_page(&row_id) {
                Ok(cur) if cur.title == new_title => {
                    peek.title_baseline = new_title;
                }
                Ok(_) => match self.store.update_page(
                    &row_id,
                    UpdatePagePatch {
                        title: Some(new_title.clone()),
                        ..Default::default()
                    },
                ) {
                    Ok(_) => peek.title_baseline = new_title,
                    Err(e) => {
                        self.status_toast = Some(match self.locale {
                            crate::i18n::Locale::ZhCn => format!("保存行标题失败：{e}"),
                            crate::i18n::Locale::EnUs => format!("Failed to save row title: {e}"),
                        });
                    }
                },
                Err(_) => {
                    // 读取失败时保留旧基线，下次 flush 重试
                }
            }
        }

        // 2. 同步文本/数字/日期/链接等属性输入框
        let props = self.store.list_db_properties(&db_id).unwrap_or_default();
        let current_values = self
            .store
            .list_db_rows(&db_id)
            .ok()
            .and_then(|rows| rows.into_iter().find(|r| r.page.id == row_id))
            .map(|r| r.values)
            .unwrap_or_default();
        let mut baseline_updates: Vec<(Id, String)> = Vec::new();
        for p in &props {
            if matches!(
                p.prop_type,
                PropertyType::Title
                    | PropertyType::Checkbox
                    | PropertyType::Status
                    | PropertyType::Select
                    | PropertyType::MultiSelect
                    | PropertyType::Relation
                    | PropertyType::Rollup
                    | PropertyType::Formula
                    | PropertyType::CreatedTime
                    | PropertyType::LastEditedTime
            ) {
                continue;
            }
            let Some(edit) = peek.prop_edits.get(&p.id) else {
                continue;
            };
            let raw = edit.text.trim();
            // 以打开/上次落盘时的基线判断用户是否真的改动本字段：未改动绝不覆盖外部新值
            let baseline_raw = peek.prop_baselines.get(&p.id).map_or("", |b| b.trim());
            if raw == baseline_raw {
                continue;
            }
            let current = current_values.get(&p.id);
            let Some(val) = parse_peek_property_input(p.prop_type, raw) else {
                // 数字格式非法时不覆盖原值（避免输入中的临时状态被静默清空）
                continue;
            };
            if current.is_none_or(|cur| cur != &val)
                && self.store.set_row_value(&row_id, &p.id, &val).is_err()
            {
                // 写入失败时不推进基线，保留脏值以便下次 flush 重试
                continue;
            }
            baseline_updates.push((p.id.clone(), raw.to_string()));
        }
        for (pid, raw) in baseline_updates {
            peek.prop_baselines.insert(pid, raw);
        }

        // 3. 同步行内块正文：仅在写入成功后更新内存块，失败则保留差异供下次重试
        for b in &mut peek.blocks {
            let Some(edit) = peek.block_edits.get(&b.id) else {
                continue;
            };
            if edit.text != b.content.plain_text() {
                let mut updated = b.clone();
                updated.content = RichText::from_plain(&edit.text);
                updated.updated_at = now_ms();
                if self.store.upsert_block(&updated).is_ok() {
                    *b = updated;
                }
            }
        }

        if self.active_page_id.as_ref() == Some(&db_id) {
            self.reload_active_database();
        }
        self.rebuild_inline_db_cache();
        self.refresh_row_peek_values();
    }

    pub fn close_row_peek(&mut self) {
        self.flush_peek_edits();
        self.row_peek = None;
    }

    pub fn delete_peek_row(&mut self) {
        let Some(peek) = self.row_peek.take() else {
            return;
        };
        let _ = self.store.trash_page(&peek.row_id);
        if self.active_page_id.as_ref() == Some(&peek.database_id) {
            self.reload_active_database();
        }
        self.rebuild_inline_db_cache();
        self.status_toast = Some("已删除该条目".to_string());
    }
}

/// 解析 Row Peek 属性输入框文本；数字格式非法返回 `None` 以保留原值，日期支持 `"起点 → 终点"` 区间
fn parse_peek_property_input(prop_type: PropertyType, raw: &str) -> Option<PropertyValue> {
    if raw.is_empty() {
        return Some(PropertyValue::Empty);
    }
    Some(match prop_type {
        PropertyType::Number => {
            let value = raw.parse::<f64>().ok().filter(|v| v.is_finite())?;
            PropertyValue::Number { value }
        }
        PropertyType::Date => match raw.split_once('→') {
            Some((start, end)) => {
                let end = end.trim();
                PropertyValue::Date {
                    start: start.trim().to_string(),
                    end: (!end.is_empty()).then(|| end.to_string()),
                }
            }
            None => PropertyValue::Date {
                start: raw.to_string(),
                end: None,
            },
        },
        PropertyType::Url => PropertyValue::Url {
            value: raw.to_string(),
        },
        PropertyType::Email => PropertyValue::Email {
            value: raw.to_string(),
        },
        PropertyType::Phone => PropertyValue::Phone {
            value: raw.to_string(),
        },
        PropertyType::Files => PropertyValue::Files {
            names: raw
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
        },
        _ => PropertyValue::Text {
            value: raw.to_string(),
        },
    })
}
