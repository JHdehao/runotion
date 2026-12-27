//! 数据库列属性、行/单元格写入、日历快捷建行与 CSV 导出

use super::{AppState, is_ungrouped_group_key};
use crate::i18n::Locale;
use rune::TextEdit;
use runotion_core::{
    AiAutofillConfig, DbProperty, Id, PropertyConfig, PropertyType, PropertyValue, SelectOption,
    Store, now_ms, position,
};

impl AppState {
    /// 表格视图表头点击列类型图标：循环切换非 Title 列属性类型并持久化
    pub fn cycle_db_property_type(&mut self, db_id: &Id, prop_id: &Id) {
        let props = self.store.list_db_properties(db_id).unwrap_or_default();
        let Some(mut prop) = props.into_iter().find(|p| &p.id == prop_id) else {
            return;
        };
        if prop.prop_type == PropertyType::Title {
            return;
        }
        let next_type = match prop.prop_type {
            PropertyType::Text => PropertyType::Number,
            PropertyType::Number => PropertyType::Select,
            PropertyType::Select => PropertyType::Status,
            PropertyType::Status => PropertyType::Date,
            PropertyType::Date => PropertyType::Checkbox,
            PropertyType::Checkbox => PropertyType::Url,
            _ => PropertyType::Text,
        };
        let original_prop = prop.clone();
        prop.prop_type = next_type;
        if matches!(next_type, PropertyType::Select | PropertyType::Status)
            && prop.config.options.is_empty()
        {
            prop.config.options = vec![
                SelectOption {
                    id: Id::new().to_string(),
                    name: "待办".into(),
                    color: "gray".into(),
                },
                SelectOption {
                    id: Id::new().to_string(),
                    name: "进行中".into(),
                    color: "blue".into(),
                },
                SelectOption {
                    id: Id::new().to_string(),
                    name: "已完成".into(),
                    color: "green".into(),
                },
            ];
        }
        prop.updated_at = now_ms();
        // 先读取全部行：读失败时中止切换，避免 schema 已切新类型而单元格仍停留在旧 variant
        let rows = match self.store.list_db_rows(db_id) {
            Ok(rows) => rows,
            Err(e) => {
                self.status_toast = Some(match self.locale {
                    Locale::ZhCn => format!("切换列类型失败：读取行数据失败：{e}"),
                    Locale::EnUs => format!("Failed to switch column type: {e}"),
                });
                return;
            }
        };
        if let Err(e) = self.store.upsert_db_property(&prop) {
            self.status_toast = Some(match self.locale {
                Locale::ZhCn => format!("切换列类型失败：{e}"),
                Locale::EnUs => format!("Failed to switch column type: {e}"),
            });
            return;
        }
        // 旧类型属性值按新类型迁移/清空；任何一步失败即回滚已迁移单元格与属性类型
        let mut applied: Vec<(Id, PropertyValue)> = Vec::new();
        for row in rows {
            let Some(cur) = row.values.get(prop_id).cloned() else {
                continue;
            };
            let next = coerce_property_value(next_type, cur.clone());
            if next == cur {
                continue;
            }
            if let Err(e) = self.store.set_row_value(&row.page.id, prop_id, &next) {
                let mut rollback_err: Option<String> = None;
                for (rid, old) in applied.iter().rev() {
                    if let Err(re) = self.store.set_row_value(rid, prop_id, old)
                        && rollback_err.is_none()
                    {
                        rollback_err = Some(re.to_string());
                    }
                }
                if let Err(re) = self.store.upsert_db_property(&original_prop)
                    && rollback_err.is_none()
                {
                    rollback_err = Some(re.to_string());
                }
                if self.active_page_id.as_ref() == Some(db_id) {
                    self.reload_active_database();
                }
                self.rebuild_inline_db_cache();
                self.refresh_row_peek_values();
                let suffix = rollback_err
                    .map(|r| match self.locale {
                        Locale::ZhCn => format!("（回滚失败：{r}）"),
                        Locale::EnUs => format!(" (rollback failed: {r})"),
                    })
                    .unwrap_or_default();
                self.status_toast = Some(match self.locale {
                    Locale::ZhCn => {
                        format!("列类型切换失败，已保留原类型：{e}{suffix}")
                    }
                    Locale::EnUs => {
                        format!("Failed to switch column type, kept original: {e}{suffix}")
                    }
                });
                return;
            }
            applied.push((row.page.id.clone(), cur));
        }
        if self.active_page_id.as_ref() == Some(db_id) {
            self.reload_active_database();
        }
        self.rebuild_inline_db_cache();
        self.refresh_row_peek_values();
        self.status_toast = Some(match self.locale {
            Locale::ZhCn => format!(
                "列「{}」类型已切换为 {}",
                prop.name,
                property_type_label(next_type, self.locale)
            ),
            Locale::EnUs => format!(
                "Column \"{}\" switched to {}",
                prop.name,
                property_type_label(next_type, self.locale)
            ),
        });
    }

    pub fn step_db_calendar_month(&mut self, delta: i32) {
        let total = self.db_cal_year * 12 + (self.db_cal_month as i32 - 1) + delta;
        self.db_cal_year = total.div_euclid(12);
        self.db_cal_month = (total.rem_euclid(12) + 1) as u32;
    }

    /// 日历视图一键跳回今天所在年月（按 UTC+8 换算公历日期）
    pub fn jump_db_calendar_today(&mut self) {
        let (y, m, _) = ymd_from_unix_ms(now_ms() + 8 * 3_600_000);
        self.db_cal_year = y;
        self.db_cal_month = m;
    }

    /// 在日历指定日期格子直接新建条目并自动写入 Date 属性（若尚无 Date 列则自动补建）
    pub fn create_db_row_on_date(&mut self, db_id: &Id, year: i32, month: u32, day: u32) {
        let props = self.store.list_db_properties(db_id).unwrap_or_default();
        let date_prop_id = if let Some(dp) = props.iter().find(|p| p.prop_type == PropertyType::Date)
        {
            Some(dp.id.clone())
        } else {
            let pos = props
                .last()
                .map(|p| position::after(&p.position))
                .unwrap_or_else(position::first);
            self.store
                .upsert_db_property(&DbProperty {
                    id: Id::new(),
                    database_id: db_id.clone(),
                    name: self.locale.t("日期", "Date").to_string(),
                    prop_type: PropertyType::Date,
                    config: PropertyConfig::default(),
                    ai_autofill: None,
                    position: pos,
                    updated_at: now_ms(),
                    hlc: String::new(),
                })
                .ok()
                .map(|p| p.id)
        };
        let iso = format!("{year:04}-{month:02}-{day:02}");
        let mut init_vals = Vec::new();
        if let Some(dpid) = date_prop_id {
            init_vals.push((
                dpid,
                PropertyValue::Date {
                    start: iso.clone(),
                    end: None,
                },
            ));
        }
        let default_title = match self.locale {
            Locale::ZhCn => format!("日程 {iso}"),
            Locale::EnUs => format!("Event {iso}"),
        };
        if let Ok(row) = self.store.create_db_row(db_id, default_title, &init_vals) {
            if self.active_page_id.as_ref() == Some(db_id) {
                self.reload_active_database();
            }
            self.rebuild_inline_db_cache();
            self.open_row_peek(db_id, &row.page.id);
        }
    }

    /// 将当前打开的数据库导出为标准 RFC 4180 `.csv` 文件
    pub fn export_active_database_csv(
        &mut self,
        dir: Option<&std::path::Path>,
    ) -> Result<std::path::PathBuf, String> {
        let Some(db_id) = self.active_page_id.clone() else {
            return Err(self
                .locale
                .t("当前未打开数据库", "No active database")
                .to_string());
        };
        let page = self
            .active_page()
            .cloned()
            .ok_or_else(|| "database page not found".to_string())?;
        let props = self
            .store
            .list_db_properties(&db_id)
            .map_err(|e| e.to_string())?;
        let rows = self
            .store
            .list_db_rows(&db_id)
            .map_err(|e| e.to_string())?;
        let csv = runotion_core::export::format_database_csv(&props, &rows);
        let stem = runotion_core::export::sanitize_filename(if page.title.trim().is_empty() {
            "database"
        } else {
            page.title.as_str()
        });
        let target_dir = match dir {
            Some(d) => d.to_path_buf(),
            None => crate::resolve_standard_data_dir().join("exports"),
        };
        std::fs::create_dir_all(&target_dir).map_err(|e| e.to_string())?;
        let out_path = target_dir.join(format!("{stem}.csv"));
        std::fs::write(&out_path, csv).map_err(|e| e.to_string())?;
        let toast = match self.locale {
            Locale::ZhCn => format!("已导出数据库 CSV：{}", out_path.display()),
            Locale::EnUs => format!("Exported database CSV: {}", out_path.display()),
        };
        self.status_toast = Some(toast);
        Ok(out_path)
    }

    pub fn create_db_row_in_group(&mut self, db_id: &Id, group_value: Option<&str>) {
        let props = self.store.list_db_properties(db_id).unwrap_or_default();
        let configured_gid = self
            .active_db_view()
            .and_then(|v| v.config.group_by_property_id.as_ref());
        let mut init_vals = Vec::new();
        if let Some(gv) = group_value
            && !is_ungrouped_group_key(gv)
            && let Some(gp) = configured_gid
                .and_then(|gid| props.iter().find(|p| &p.id == gid))
                .or_else(|| {
                    props
                        .iter()
                        .find(|p| matches!(p.prop_type, PropertyType::Status | PropertyType::Select))
                })
        {
            let val = if gp.prop_type == PropertyType::Status {
                PropertyValue::Status {
                    value: gv.to_string(),
                }
            } else {
                PropertyValue::Select {
                    value: gv.to_string(),
                }
            };
            init_vals.push((gp.id.clone(), val));
        }
        if let Ok(row) = self
            .store
            .create_db_row(db_id, "新条目".to_string(), &init_vals)
        {
            if self.active_page_id.as_ref() == Some(db_id) {
                self.reload_active_database();
            }
            self.rebuild_inline_db_cache();
            self.open_row_peek(db_id, &row.page.id);
        }
    }

    pub fn toggle_db_cell_checkbox(&mut self, db_id: &Id, row_id: &Id, prop_id: &Id) {
        let cur = self
            .store
            .list_db_rows(db_id)
            .ok()
            .and_then(|rows| rows.into_iter().find(|r| &r.page.id == row_id))
            .and_then(|r| r.values.get(prop_id).cloned())
            .is_some_and(|v| v.as_bool());
        let _ = self
            .store
            .set_row_value(row_id, prop_id, &PropertyValue::Checkbox { value: !cur });
        if self.active_page_id.as_ref() == Some(db_id) {
            self.reload_active_database();
        }
        self.rebuild_inline_db_cache();
        self.refresh_row_peek_values();
    }

    pub fn cycle_db_cell_option(&mut self, db_id: &Id, row_id: &Id, prop_id: &Id) {
        let props = self.store.list_db_properties(db_id).unwrap_or_default();
        let Some(prop) = props.iter().find(|p| &p.id == prop_id) else {
            return;
        };
        if prop.config.options.is_empty() {
            return;
        }
        let current = self
            .store
            .list_db_rows(db_id)
            .ok()
            .and_then(|rows| rows.into_iter().find(|r| &r.page.id == row_id))
            .and_then(|r| r.values.get(prop_id).cloned());
        let next_val = if prop.prop_type == PropertyType::MultiSelect {
            // MultiSelect 在现有已选集合上切换单个选项，绝不丢弃其它已选值
            let mut values = match current {
                Some(PropertyValue::MultiSelect { values }) => values,
                _ => Vec::new(),
            };
            let last_idx = values
                .last()
                .and_then(|v| prop.config.options.iter().position(|o| &o.name == v));
            let opt_idx = last_idx
                .map(|i| (i + 1) % prop.config.options.len())
                .unwrap_or(0);
            let toggle_name = prop.config.options[opt_idx].name.clone();
            if let Some(pos) = values.iter().position(|x| x == &toggle_name) {
                values.remove(pos);
            } else {
                values.push(toggle_name);
            }
            PropertyValue::MultiSelect { values }
        } else {
            let cur_text = current.as_ref().map(PropertyValue::display_text).unwrap_or_default();
            let idx = prop
                .config
                .options
                .iter()
                .position(|o| o.name == cur_text)
                .map(|i| (i + 1) % prop.config.options.len())
                .unwrap_or(0);
            let next_name = prop.config.options[idx].name.clone();
            match prop.prop_type {
                PropertyType::Status => PropertyValue::Status { value: next_name },
                _ => PropertyValue::Select { value: next_name },
            }
        };
        let _ = self.store.set_row_value(row_id, prop_id, &next_val);
        if self.active_page_id.as_ref() == Some(db_id) {
            self.reload_active_database();
        }
        self.rebuild_inline_db_cache();
        self.refresh_row_peek_values();
    }

    pub fn set_db_cell_option(&mut self, db_id: &Id, row_id: &Id, prop_id: &Id, opt: &str) {
        let props = self.store.list_db_properties(db_id).unwrap_or_default();
        let Some(prop) = props.iter().find(|p| &p.id == prop_id) else {
            return;
        };
        let next_val = match prop.prop_type {
            PropertyType::Status => PropertyValue::Status {
                value: opt.to_string(),
            },
            PropertyType::MultiSelect => {
                let mut cur = match self
                    .store
                    .list_db_rows(db_id)
                    .ok()
                    .and_then(|rs| rs.into_iter().find(|r| &r.page.id == row_id))
                    .and_then(|r| r.values.get(prop_id).cloned())
                {
                    Some(PropertyValue::MultiSelect { values }) => values,
                    _ => Vec::new(),
                };
                if let Some(pos) = cur.iter().position(|x| x == opt) {
                    cur.remove(pos);
                } else {
                    cur.push(opt.to_string());
                }
                PropertyValue::MultiSelect { values: cur }
            }
            _ => PropertyValue::Select {
                value: opt.to_string(),
            },
        };
        let _ = self.store.set_row_value(row_id, prop_id, &next_val);
        if self.active_page_id.as_ref() == Some(db_id) {
            self.reload_active_database();
        }
        self.rebuild_inline_db_cache();
        self.refresh_row_peek_values();
    }

    pub fn add_db_property(&mut self, prop_type: PropertyType) {
        let Some(db_id) = self.active_page_id.clone() else {
            return;
        };
        let props = self.store.list_db_properties(&db_id).unwrap_or_default();
        let raw_name = self.db_new_prop_name.text.trim().to_string();
        let name = if raw_name.is_empty() {
            format!("{}{}", prop_type.display_label(), props.len() + 1)
        } else {
            raw_name
        };
        let pos = props
            .last()
            .map(|p| position::after(&p.position))
            .unwrap_or_else(position::first);
        let config = match prop_type {
            PropertyType::Select | PropertyType::MultiSelect => PropertyConfig {
                options: vec![
                    SelectOption::new("选项 A", "blue"),
                    SelectOption::new("选项 B", "purple"),
                    SelectOption::new("选项 C", "green"),
                ],
                ..Default::default()
            },
            PropertyType::Status => PropertyConfig {
                options: vec![
                    SelectOption::new("待办", "gray"),
                    SelectOption::new("进行中", "blue"),
                    SelectOption::new("已完成", "green"),
                ],
                ..Default::default()
            },
            PropertyType::Formula => PropertyConfig {
                formula_expr: Some(r#"concat("★ ", prop("名称"))"#.to_string()),
                ..Default::default()
            },
            _ => PropertyConfig::default(),
        };
        let ai_autofill = if prop_type == PropertyType::Text && name.contains("AI") {
            Some(AiAutofillConfig {
                prompt: "用一句话总结该记录的重点".to_string(),
                auto_on_new_row: false,
            })
        } else {
            None
        };
        let _ = self.store.upsert_db_property(&DbProperty {
            id: Id::new(),
            database_id: db_id,
            name,
            prop_type,
            config,
            ai_autofill,
            position: pos,
            updated_at: now_ms(),
            hlc: String::new(),
        });
        self.db_new_prop_name = TextEdit::new("");
        self.db_add_prop_open = false;
        self.reload_active_database();
        self.rebuild_inline_db_cache();
    }
}

/// 属性类型的本地化展示名
pub(crate) fn property_type_label(prop_type: PropertyType, locale: Locale) -> &'static str {
    match locale {
        Locale::ZhCn => prop_type.display_label(),
        Locale::EnUs => match prop_type {
            PropertyType::Title => "Title",
            PropertyType::Text => "Text",
            PropertyType::Number => "Number",
            PropertyType::Select => "Select",
            PropertyType::MultiSelect => "Multi-select",
            PropertyType::Status => "Status",
            PropertyType::Date => "Date",
            PropertyType::Checkbox => "Checkbox",
            PropertyType::Url => "URL",
            PropertyType::Email => "Email",
            PropertyType::Phone => "Phone",
            PropertyType::Files => "Files",
            PropertyType::Relation => "Relation",
            PropertyType::Rollup => "Rollup",
            PropertyType::Formula => "Formula",
            PropertyType::CreatedTime => "Created time",
            PropertyType::LastEditedTime => "Last edited time",
        },
    }
}

/// 列类型切换时把既有单元格值迁移/降级到新类型（无法表示时清空为 Empty）
fn coerce_property_value(next_type: PropertyType, current: PropertyValue) -> PropertyValue {
    if current.is_empty() {
        return PropertyValue::Empty;
    }
    let text = current.display_text().trim().to_string();
    let already_matches = matches!(
        (next_type, &current),
        (PropertyType::Text, PropertyValue::Text { .. })
            | (PropertyType::Number, PropertyValue::Number { .. })
            | (PropertyType::Select, PropertyValue::Select { .. })
            | (PropertyType::MultiSelect, PropertyValue::MultiSelect { .. })
            | (PropertyType::Status, PropertyValue::Status { .. })
            | (PropertyType::Date, PropertyValue::Date { .. })
            | (PropertyType::Checkbox, PropertyValue::Checkbox { .. })
            | (PropertyType::Url, PropertyValue::Url { .. })
            | (PropertyType::Email, PropertyValue::Email { .. })
            | (PropertyType::Phone, PropertyValue::Phone { .. })
            | (PropertyType::Files, PropertyValue::Files { .. })
    );
    if already_matches {
        return current;
    }
    if text.is_empty() {
        return PropertyValue::Empty;
    }
    match next_type {
        PropertyType::Number => current
            .as_number()
            .or_else(|| text.parse::<f64>().ok())
            .map(|value| PropertyValue::Number { value })
            .unwrap_or(PropertyValue::Empty),
        PropertyType::Checkbox => PropertyValue::Checkbox {
            value: current.as_bool(),
        },
        PropertyType::Status => PropertyValue::Status { value: text },
        PropertyType::Select => PropertyValue::Select { value: text },
        PropertyType::MultiSelect => PropertyValue::MultiSelect {
            values: match &current {
                PropertyValue::MultiSelect { values } => values.clone(),
                _ => text
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect(),
            },
        },
        PropertyType::Date => PropertyValue::Date {
            start: text,
            end: None,
        },
        PropertyType::Url => PropertyValue::Url { value: text },
        PropertyType::Email => PropertyValue::Email { value: text },
        PropertyType::Phone => PropertyValue::Phone { value: text },
        PropertyType::Files => PropertyValue::Files {
            names: text
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
        },
        _ => PropertyValue::Text { value: text },
    }
}

/// Howard Hinnant 纯整数公历换算（Unix 毫秒 → `(year, month, day)`，零外部日期依赖）
fn ymd_from_unix_ms(ms: i64) -> (i32, u32, u32) {
    let days = ms.div_euclid(86_400_000);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = (y + i64::from(m <= 2)) as i32;
    (year, m as u32, d as u32)
}
