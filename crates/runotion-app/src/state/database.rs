//! Phase 3：Notion 多视图数据库引擎与 Row Peek 侧边编辑状态

use super::{AppState, PeekMode, RowPeekState};
use crate::i18n::Locale;
use rune::TextEdit;
use runotion_core::{
    AiAutofillConfig, BlockKind, DbProperty, DbView, DbViewConfig, DbViewType, FilterGroup,
    FilterOp, FilterRule, Id, PropertyConfig, PropertyType, PropertyValue, RichText, SelectOption,
    SortDirection, SortRule, Store, UpdatePagePatch, now_ms, position,
};
use std::collections::HashMap;

/// 看板卡片跨列拖拽载荷
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DbCardDragPayload {
    pub database_id: Id,
    pub row_id: Id,
}

impl AppState {
    pub fn create_new_database(&mut self, parent_id: Option<Id>) {
        self.flush_edits_to_store();
        if let Some(pid) = &parent_id {
            self.expanded_pages.insert(pid.clone());
        }
        if let Ok(db) =
            self.store
                .create_default_database(parent_id, "新建数据库".to_string(), Some("🗂️".into()))
        {
            self.reload_sidebar();
            self.select_page(&db.id);
        }
    }

    pub fn active_db_view(&self) -> Option<&DbView> {
        let vid = self.active_db_view_id.as_ref()?;
        self.db_views
            .iter()
            .find(|v| &v.id == vid)
            .or_else(|| self.db_views.first())
    }

    pub fn reload_active_database(&mut self) {
        let Some(db_id) = self.active_page_id.clone() else {
            return;
        };
        let props = self.store.list_db_properties(&db_id).unwrap_or_default();
        self.db_views = self.store.list_db_views(&db_id).unwrap_or_default();
        if self.active_db_view_id.is_none()
            || !self
                .db_views
                .iter()
                .any(|v| Some(&v.id) == self.active_db_view_id.as_ref())
        {
            self.active_db_view_id = self.db_views.first().map(|v| v.id.clone());
        }

        let mut cfg = self
            .active_db_view()
            .map(|v| v.config.clone())
            .unwrap_or_default();

        if let Some(status_val) = &self.db_filter_status
            && let Some(sp) = props
                .iter()
                .find(|p| matches!(p.prop_type, PropertyType::Status | PropertyType::Select))
        {
            cfg.filter = FilterGroup {
                rules: vec![FilterRule {
                    property_id: sp.id.clone(),
                    op: FilterOp::Equals,
                    value: status_val.clone(),
                }],
                ..Default::default()
            };
        }
        if let Some(asc) = self.db_sort_asc {
            let target_prop = self
                .db_sort_prop_id
                .as_ref()
                .filter(|pid| props.iter().any(|p| &p.id == *pid))
                .cloned()
                .or_else(|| {
                    props
                        .iter()
                        .find(|p| p.prop_type == PropertyType::Title)
                        .map(|p| p.id.clone())
                });
            if let Some(pid) = target_prop {
                cfg.sorts = vec![SortRule {
                    property_id: pid,
                    direction: if asc {
                        SortDirection::Asc
                    } else {
                        SortDirection::Desc
                    },
                }];
            }
        }

        let q = self.db_search.text.trim().to_string();
        let search_arg = if q.is_empty() { None } else { Some(q.as_str()) };
        self.db_query = self.store.query_database(&db_id, &cfg, search_arg).ok();
    }

    pub fn select_db_view(&mut self, view_id: &Id) {
        self.active_db_view_id = Some(view_id.clone());
        self.sync_db_toolbar_from_active_view();
        self.reload_active_database();
    }

    /// 从当前视图持久化的 `DbViewConfig` 恢复筛选状态与排序方向
    pub fn sync_db_toolbar_from_active_view(&mut self) {
        let Some(cfg) = self.active_db_view().map(|v| v.config.clone()) else {
            self.db_filter_status = None;
            self.db_sort_asc = None;
            return;
        };
        self.db_filter_status = cfg
            .filter
            .rules
            .first()
            .map(|r| r.value.clone())
            .filter(|v| !v.is_empty());
        self.db_sort_asc = cfg.sorts.first().map(|s| s.direction == SortDirection::Asc);
        self.db_sort_prop_id = cfg.sorts.first().map(|s| s.property_id.clone());
    }

    /// 将当前筛选状态与排序规则写回当前 `DbView` 并持久化到 SQLite
    pub fn persist_active_db_view_config(&mut self) {
        let Some(db_id) = self.active_page_id.clone() else {
            return;
        };
        let Some(mut view) = self.active_db_view().cloned() else {
            return;
        };
        let props = self.store.list_db_properties(&db_id).unwrap_or_default();
        view.config.filter = if let Some(status_val) = &self.db_filter_status
            && let Some(sp) = props
                .iter()
                .find(|p| matches!(p.prop_type, PropertyType::Status | PropertyType::Select))
        {
            FilterGroup {
                rules: vec![FilterRule {
                    property_id: sp.id.clone(),
                    op: FilterOp::Equals,
                    value: status_val.clone(),
                }],
                ..Default::default()
            }
        } else {
            FilterGroup::default()
        };
        view.config.sorts = if let Some(asc) = self.db_sort_asc {
            let sort_pid = self
                .db_sort_prop_id
                .as_ref()
                .filter(|pid| props.iter().any(|p| &p.id == *pid))
                .cloned()
                .or_else(|| {
                    props
                        .iter()
                        .find(|p| p.prop_type == PropertyType::Title)
                        .map(|p| p.id.clone())
                });
            sort_pid
                .map(|property_id| {
                    vec![SortRule {
                        property_id,
                        direction: if asc {
                            SortDirection::Asc
                        } else {
                            SortDirection::Desc
                        },
                    }]
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        view.updated_at = now_ms();
        if let Ok(saved) = self.store.upsert_db_view(&view)
            && let Some(slot) = self.db_views.iter_mut().find(|v| v.id == saved.id)
        {
            *slot = saved;
        }
    }

    pub fn cycle_db_filter(&mut self) {
        let Some(q) = &self.db_query else {
            return;
        };
        let opts: Vec<String> = q
            .properties
            .iter()
            .find(|p| matches!(p.prop_type, PropertyType::Status | PropertyType::Select))
            .map(|p| p.config.options.iter().map(|o| o.name.clone()).collect())
            .unwrap_or_default();
        if opts.is_empty() {
            self.db_filter_status = None;
        } else {
            self.db_filter_status = match &self.db_filter_status {
                None => opts.first().cloned(),
                Some(cur) => {
                    let pos = opts.iter().position(|o| o == cur);
                    pos.and_then(|i| opts.get(i + 1).cloned())
                }
            };
        }
        self.persist_active_db_view_config();
        self.reload_active_database();
    }

    pub fn toggle_db_sort(&mut self) {
        self.db_sort_asc = match self.db_sort_asc {
            None => Some(true),
            Some(true) => Some(false),
            Some(false) => None,
        };
        if self.db_sort_asc.is_none() {
            self.db_sort_prop_id = None;
        }
        self.persist_active_db_view_config();
        self.reload_active_database();
    }

    /// 点击表格任意列表头按该列排序（升序 → 降序 → 清除）并持久化到当前视图
    pub fn toggle_db_sort_by_property(&mut self, prop_id: &Id) {
        if self.db_sort_prop_id.as_ref() == Some(prop_id) {
            self.db_sort_asc = match self.db_sort_asc {
                None => Some(true),
                Some(true) => Some(false),
                Some(false) => {
                    self.db_sort_prop_id = None;
                    None
                }
            };
        } else {
            self.db_sort_prop_id = Some(prop_id.clone());
            self.db_sort_asc = Some(true);
        }
        self.persist_active_db_view_config();
        self.reload_active_database();
    }

    /// 为当前数据库新增一个自定义视图并立即切换
    pub fn add_db_view(&mut self, view_type: DbViewType) {
        let Some(db_id) = self.active_page_id.clone() else {
            return;
        };
        let next_pos = self
            .db_views
            .last()
            .map(|v| position::after(&v.position))
            .unwrap_or_else(position::first);
        let idx = self.db_views.len() + 1;
        let name = match (view_type, self.locale) {
            (DbViewType::Table, Locale::ZhCn) => format!("表格 {idx}"),
            (DbViewType::Board, Locale::ZhCn) => format!("看板 {idx}"),
            (DbViewType::Calendar, Locale::ZhCn) => format!("日历 {idx}"),
            (DbViewType::List, Locale::ZhCn) => format!("列表 {idx}"),
            (DbViewType::Gallery, Locale::ZhCn) => format!("画廊 {idx}"),
            (DbViewType::Table, Locale::EnUs) => format!("Table {idx}"),
            (DbViewType::Board, Locale::EnUs) => format!("Board {idx}"),
            (DbViewType::Calendar, Locale::EnUs) => format!("Calendar {idx}"),
            (DbViewType::List, Locale::EnUs) => format!("List {idx}"),
            (DbViewType::Gallery, Locale::EnUs) => format!("Gallery {idx}"),
        };
        let view = DbView {
            id: Id::new(),
            database_id: db_id,
            name,
            view_type,
            config: DbViewConfig::default(),
            position: next_pos,
            updated_at: now_ms(),
            hlc: String::new(),
        };
        if let Ok(saved) = self.store.upsert_db_view(&view) {
            self.active_db_view_id = Some(saved.id);
            self.reload_active_database();
            self.sync_db_toolbar_from_active_view();
        }
    }

    /// 删除当前激活的数据库视图（至少保留 1 个视图防止空壳）
    pub fn delete_active_db_view(&mut self) {
        if self.db_views.len() <= 1 {
            return;
        }
        let Some(vid) = self.active_db_view_id.clone() else {
            return;
        };
        if self.store.delete_db_view(&vid).is_ok() {
            self.active_db_view_id = None;
            self.reload_active_database();
            self.sync_db_toolbar_from_active_view();
        }
    }

    /// 看板拖拽生命周期与跨列改状态
    pub fn begin_db_card_drag(&mut self, row_id: &Id) {
        self.dragging_db_card_id = Some(row_id.clone());
        self.db_board_hover_lane = None;
    }

    pub fn end_db_card_drag(&mut self) {
        self.dragging_db_card_id = None;
        self.db_board_hover_lane = None;
    }

    pub fn set_db_board_hover_lane(&mut self, group_key: &str) {
        self.db_board_hover_lane = Some(group_key.to_string());
    }

    pub fn clear_db_board_hover_lane(&mut self, group_key: &str) {
        if self.db_board_hover_lane.as_deref() == Some(group_key) {
            self.db_board_hover_lane = None;
        }
    }

    /// 当前看板视图生效的分组属性（优先 `group_by_property_id`，否则回退首个 Status/Select）
    pub fn active_board_group_property(&self) -> Option<DbProperty> {
        let qr = self.db_query.as_ref()?;
        let configured = self
            .active_db_view()
            .and_then(|v| v.config.group_by_property_id.as_ref());
        if let Some(gid) = configured
            && let Some(p) = qr.properties.iter().find(|p| &p.id == gid)
        {
            return Some(p.clone());
        }
        qr.properties
            .iter()
            .find(|p| matches!(p.prop_type, PropertyType::Status | PropertyType::Select))
            .cloned()
    }

    /// 看板视图循环切换分组属性（在所有 Status / Select 列间轮换并持久化到当前视图）
    pub fn cycle_db_board_group_property(&mut self) {
        let Some(db_id) = self.active_page_id.clone() else {
            return;
        };
        let props = self.store.list_db_properties(&db_id).unwrap_or_default();
        let groupables: Vec<&DbProperty> = props
            .iter()
            .filter(|p| matches!(p.prop_type, PropertyType::Status | PropertyType::Select))
            .collect();
        if groupables.is_empty() {
            return;
        }
        let Some(mut view) = self.active_db_view().cloned() else {
            return;
        };
        let cur_idx = view
            .config
            .group_by_property_id
            .as_ref()
            .and_then(|gid| groupables.iter().position(|p| &p.id == gid))
            .unwrap_or(0);
        let next_prop = groupables[(cur_idx + 1) % groupables.len()];
        view.config.group_by_property_id = Some(next_prop.id.clone());
        view.updated_at = now_ms();
        if let Ok(saved) = self.store.upsert_db_view(&view)
            && let Some(slot) = self.db_views.iter_mut().find(|v| v.id == saved.id)
        {
            *slot = saved;
        }
        self.reload_active_database();
        self.status_toast = Some(match self.locale {
            Locale::ZhCn => format!("看板已按「{}」分组", next_prop.name),
            Locale::EnUs => format!("Board grouped by \"{}\"", next_prop.name),
        });
    }

    pub fn move_db_card_to_group(&mut self, db_id: &Id, row_id: &Id, group_key: &str) -> bool {
        self.dragging_db_card_id = None;
        self.db_board_hover_lane = None;
        let props = self.store.list_db_properties(db_id).unwrap_or_default();
        let configured_gid = self
            .active_db_view()
            .and_then(|v| v.config.group_by_property_id.as_ref());
        let Some(sp) = configured_gid
            .and_then(|gid| props.iter().find(|p| &p.id == gid))
            .or_else(|| {
                props
                    .iter()
                    .find(|p| matches!(p.prop_type, PropertyType::Status | PropertyType::Select))
            })
        else {
            return false;
        };
        let is_ungrouped = group_key.is_empty() || group_key == "未分组" || group_key == "No Status";
        let next_val = if is_ungrouped {
            PropertyValue::Empty
        } else if sp.prop_type == PropertyType::Status {
            PropertyValue::Status {
                value: group_key.to_string(),
            }
        } else {
            PropertyValue::Select {
                value: group_key.to_string(),
            }
        };
        if self.store.set_row_value(row_id, &sp.id, &next_val).is_ok() {
            if self.active_page_id.as_ref() == Some(db_id) {
                self.reload_active_database();
            }
            self.status_toast = Some(match self.locale {
                Locale::ZhCn => format!("卡片已移至「{group_key}」"),
                Locale::EnUs => format!("Moved card to \"{group_key}\""),
            });
            return true;
        }
        false
    }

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
        if self.store.upsert_db_property(&prop).is_ok() {
            if self.active_page_id.as_ref() == Some(db_id) {
                self.reload_active_database();
            }
            self.status_toast = Some(match self.locale {
                Locale::ZhCn => format!("列「{}」类型已切换为 {:?}", prop.name, next_type),
                Locale::EnUs => format!("Column \"{}\" switched to {:?}", prop.name, next_type),
            });
        }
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
    }

    pub fn cycle_db_cell_option(&mut self, db_id: &Id, row_id: &Id, prop_id: &Id) {
        let props = self.store.list_db_properties(db_id).unwrap_or_default();
        let Some(prop) = props.iter().find(|p| &p.id == prop_id) else {
            return;
        };
        if prop.config.options.is_empty() {
            return;
        }
        let cur_text = self
            .store
            .list_db_rows(db_id)
            .ok()
            .and_then(|rows| rows.into_iter().find(|r| &r.page.id == row_id))
            .and_then(|r| r.values.get(prop_id).cloned())
            .map(|v| v.display_text())
            .unwrap_or_default();
        let idx = prop
            .config
            .options
            .iter()
            .position(|o| o.name == cur_text)
            .map(|i| (i + 1) % prop.config.options.len())
            .unwrap_or(0);
        let next_name = prop.config.options[idx].name.clone();
        let next_val = match prop.prop_type {
            PropertyType::Status => PropertyValue::Status { value: next_name },
            PropertyType::MultiSelect => PropertyValue::MultiSelect {
                values: vec![next_name],
            },
            _ => PropertyValue::Select { value: next_name },
        };
        let _ = self.store.set_row_value(row_id, prop_id, &next_val);
        if self.active_page_id.as_ref() == Some(db_id) {
            self.reload_active_database();
        }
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
    }

    /// 打开数据库行 Peek 预览抽屉（桌面 Side/Center Peek，移动端 Bottom Sheet）
    pub fn open_row_peek(&mut self, database_id: &Id, row_id: &Id) {
        self.flush_peek_edits();
        let Ok(page) = self.store.get_page(row_id) else {
            return;
        };
        let props = self.store.list_db_properties(database_id).unwrap_or_default();
        let row_vals = self
            .store
            .list_db_rows(database_id)
            .ok()
            .and_then(|rows| rows.into_iter().find(|r| &r.page.id == row_id))
            .map(|r| r.values)
            .unwrap_or_default();
        let mut prop_edits = HashMap::new();
        for p in &props {
            let txt = row_vals
                .get(&p.id)
                .map(PropertyValue::display_text)
                .unwrap_or_default();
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
            prop_edits,
            blocks,
            block_edits,
        });
    }

    pub fn flush_peek_edits(&mut self) {
        let Some(peek) = &mut self.row_peek else {
            return;
        };
        let db_id = peek.database_id.clone();
        let row_id = peek.row_id.clone();

        // 1. 同步行标题
        let new_title = peek.title_edit.text.clone();
        if let Ok(cur) = self.store.get_page(&row_id)
            && cur.title != new_title
        {
            let _ = self.store.update_page(
                &row_id,
                UpdatePagePatch {
                    title: Some(new_title),
                    ..Default::default()
                },
            );
        }

        // 2. 同步文本/数字/日期/链接等属性输入框
        let props = self.store.list_db_properties(&db_id).unwrap_or_default();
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
            let val = if raw.is_empty() {
                PropertyValue::Empty
            } else {
                match p.prop_type {
                    PropertyType::Number => raw
                        .parse::<f64>()
                        .map(|value| PropertyValue::Number { value })
                        .unwrap_or(PropertyValue::Empty),
                    PropertyType::Date => PropertyValue::Date {
                        start: raw.to_string(),
                        end: None,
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
                }
            };
            let _ = self.store.set_row_value(&row_id, &p.id, &val);
        }

        // 3. 同步行内块正文
        for b in &mut peek.blocks {
            if let Some(edit) = peek.block_edits.get(&b.id)
                && edit.text != b.content.plain_text()
            {
                b.content = RichText::from_plain(&edit.text);
                b.updated_at = now_ms();
                let _ = self.store.upsert_block(b);
            }
        }

        if self.active_page_id.as_ref() == Some(&db_id) {
            self.reload_active_database();
        }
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
        self.status_toast = Some("已删除该条目".to_string());
    }

    // ==================== Phase 4：模板库、导入与多端同步 ====================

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
