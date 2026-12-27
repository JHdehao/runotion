//! 数据库视图、筛选/排序持久化、视图管理与看板列拖拽操作

use super::{AppState, is_ungrouped_group_key};
use crate::i18n::Locale;
use runotion_core::{
    BlockKind, DbProperty, DbView, DbViewConfig, DbViewType, FilterOp, FilterRule, Id, PropertyType,
    PropertyValue, SortDirection, SortRule, Store, now_ms, position,
};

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

    /// 读取指定数据库首个保存视图的配置，供内嵌数据库块复用（而不是丢弃为 default）
    pub fn database_view_config(&self, database_id: &Id) -> DbViewConfig {
        self.store
            .list_db_views(database_id)
            .ok()
            .and_then(|views| views.into_iter().next())
            .map(|v| v.config)
            .unwrap_or_default()
    }

    /// 重建当前页面内嵌数据库块查询缓存（按 database_id 索引，页面块或数据库写入后调用）
    pub fn rebuild_inline_db_cache(&mut self) {
        let ids: Vec<Id> = self
            .active_blocks
            .iter()
            .filter_map(|b| match &b.kind {
                BlockKind::InlineDatabase { database_id } => Some(database_id.clone()),
                _ => None,
            })
            .collect();
        self.inline_db_queries.clear();
        for id in ids {
            if self.inline_db_queries.contains_key(&id) {
                continue;
            }
            let cfg = self.database_view_config(&id);
            if let Ok(qr) = self.store.query_database(&id, &cfg, None) {
                self.inline_db_queries.insert(id, qr);
            }
        }
    }

    pub fn reload_active_database(&mut self) {
        let Some(db_id) = self.active_page_id.clone() else {
            return;
        };
        self.db_views = self.store.list_db_views(&db_id).unwrap_or_default();
        if self.active_db_view_id.is_none()
            || !self
                .db_views
                .iter()
                .any(|v| Some(&v.id) == self.active_db_view_id.as_ref())
        {
            self.active_db_view_id = self.db_views.first().map(|v| v.id.clone());
        }

        let cfg = self
            .active_db_view()
            .map(|v| v.config.clone())
            .unwrap_or_default();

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
            self.db_sort_prop_id = None;
            return;
        };
        let props = self
            .active_page_id
            .as_ref()
            .map(|id| self.store.list_db_properties(id).unwrap_or_default())
            .unwrap_or_default();
        let status_prop = props
            .iter()
            .find(|p| matches!(p.prop_type, PropertyType::Status | PropertyType::Select));
        self.db_filter_status = status_prop.and_then(|sp| {
            cfg.filter
                .rules
                .iter()
                .find(|r| r.property_id == sp.id && r.op == FilterOp::Equals)
                .map(|r| r.value.clone())
                .filter(|v| !v.is_empty())
        });
        self.db_sort_asc = cfg.sorts.first().map(|s| s.direction == SortDirection::Asc);
        self.db_sort_prop_id = cfg.sorts.first().map(|s| s.property_id.clone());
    }

    /// 将当前筛选与排序状态写回当前 `DbView` 并持久化到 SQLite（兼容入口，分别补丁两个字段）
    pub fn persist_active_db_view_config(&mut self) {
        self.persist_db_view_filter();
        self.persist_db_view_sorts(None);
    }

    pub(super) fn finish_save_db_view(&mut self, mut view: DbView) {
        view.updated_at = now_ms();
        if let Ok(saved) = self.store.upsert_db_view(&view)
            && let Some(slot) = self.db_views.iter_mut().find(|v| v.id == saved.id)
        {
            *slot = saved;
        }
    }

    /// 仅补丁筛选组中 Status/Select 工具栏所属的单条规则，保留其它属性与多规则条件
    pub(super) fn persist_db_view_filter(&mut self) {
        let Some(db_id) = self.active_page_id.clone() else {
            return;
        };
        let Some(mut view) = self.active_db_view().cloned() else {
            return;
        };
        let props = self.store.list_db_properties(&db_id).unwrap_or_default();
        let Some(sp) = props
            .iter()
            .find(|p| matches!(p.prop_type, PropertyType::Status | PropertyType::Select))
        else {
            return;
        };
        let old_config = view.config.clone();
        let mut rules = view.config.filter.rules;
        if let Some(status_val) = &self.db_filter_status {
            if let Some(rule) = rules
                .iter_mut()
                .find(|r| r.property_id == sp.id && r.op == FilterOp::Equals)
            {
                rule.value = status_val.clone();
            } else if !status_val.is_empty() {
                rules.insert(
                    0,
                    FilterRule {
                        property_id: sp.id.clone(),
                        op: FilterOp::Equals,
                        value: status_val.clone(),
                    },
                );
            }
        } else {
            rules.retain(|r| !(r.property_id == sp.id && r.op == FilterOp::Equals));
        }
        view.config.filter.rules = rules;
        if view.config == old_config {
            return;
        }
        self.finish_save_db_view(view);
    }

    /// 仅补丁目标属性的排序规则，保留其它属性的排序条目
    pub(super) fn persist_db_view_sorts(&mut self, explicit_target: Option<Id>) {
        let Some(db_id) = self.active_page_id.clone() else {
            return;
        };
        let Some(mut view) = self.active_db_view().cloned() else {
            return;
        };
        let props = self.store.list_db_properties(&db_id).unwrap_or_default();
        let target = explicit_target
            .or_else(|| self.db_sort_prop_id.clone())
            .filter(|pid| props.iter().any(|p| &p.id == pid))
            .or_else(|| {
                props
                    .iter()
                    .find(|p| p.prop_type == PropertyType::Title)
                    .map(|p| p.id.clone())
            });
        let old_config = view.config.clone();
        let mut sorts = view.config.sorts;
        match (self.db_sort_asc, target) {
            (Some(asc), Some(pid)) => {
                let direction = if asc {
                    SortDirection::Asc
                } else {
                    SortDirection::Desc
                };
                // 选中的排序属性提升为主排序规则，避免多规则顺序与工具栏状态不一致
                sorts.retain(|s| s.property_id != pid);
                sorts.insert(
                    0,
                    SortRule {
                        property_id: pid,
                        direction,
                    },
                );
            }
            (None, Some(pid)) => sorts.retain(|s| s.property_id != pid),
            _ => {}
        }
        view.config.sorts = sorts;
        if view.config != old_config {
            self.finish_save_db_view(view);
        }
        // 清除/切换后按实际生效的首条排序规则回填工具栏，避免内存态与查询态漂移
        self.sync_db_toolbar_from_active_view();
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
        self.persist_db_view_filter();
        self.reload_active_database();
    }

    pub fn toggle_db_sort(&mut self) {
        self.db_sort_asc = match self.db_sort_asc {
            None => Some(true),
            Some(true) => Some(false),
            Some(false) => None,
        };
        self.persist_db_view_sorts(None);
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
        self.persist_db_view_sorts(Some(prop_id.clone()));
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
        if let Some(gid) = configured {
            // 显式分组属性已失效时与 build_groups 的单一「全部」分组保持一致，绝不回退到无关属性
            return qr.properties.iter().find(|p| &p.id == gid).cloned();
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
        let sp = match configured_gid {
            Some(gid) => props.iter().find(|p| &p.id == gid),
            None => props
                .iter()
                .find(|p| matches!(p.prop_type, PropertyType::Status | PropertyType::Select)),
        };
        let Some(sp) = sp else {
            return false;
        };
        let is_ungrouped = is_ungrouped_group_key(group_key);
        let next_val = if is_ungrouped {
            PropertyValue::Empty
        } else {
            match sp.prop_type {
                PropertyType::Status => PropertyValue::Status {
                    value: group_key.to_string(),
                },
                PropertyType::Select => PropertyValue::Select {
                    value: group_key.to_string(),
                },
                PropertyType::Checkbox => match group_key {
                    "已完成" | "Checked" | "Done" | "true" => {
                        PropertyValue::Checkbox { value: true }
                    }
                    "未完成" | "Unchecked" | "Todo" | "false" => {
                        PropertyValue::Checkbox { value: false }
                    }
                    _ => return false,
                },
                PropertyType::Text => PropertyValue::Text {
                    value: group_key.to_string(),
                },
                PropertyType::Number => {
                    let Ok(value) = group_key.trim().parse::<f64>() else {
                        return false;
                    };
                    if !value.is_finite() {
                        return false;
                    }
                    PropertyValue::Number { value }
                }
                // 其它类型（日期/多选/公式等）分组键无法无损还原为目标值类型，拒绝写入避免污染单元格
                _ => return false,
            }
        };
        if self.store.set_row_value(row_id, &sp.id, &next_val).is_ok() {
            if self.active_page_id.as_ref() == Some(db_id) {
                self.reload_active_database();
            }
            self.rebuild_inline_db_cache();
            self.status_toast = Some(match self.locale {
                Locale::ZhCn => format!("卡片已移至「{group_key}」"),
                Locale::EnUs => format!("Moved card to \"{group_key}\""),
            });
            return true;
        }
        false
    }
}
