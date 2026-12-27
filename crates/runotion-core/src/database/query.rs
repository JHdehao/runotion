//! 数据库查询执行器：Rollup 聚合、Formula 求值、FilterGroup 过滤、SortRule 排序与看板分组

use super::formula::eval_formula;
use super::{
    ComputedRow, DatabaseQueryResult, DbProperty, DbRow, DbViewConfig, FilterCombinator, FilterGroup,
    FilterOp, FilterRule, PropertyType, PropertyValue, RollupAgg, RowGroup, SortDirection,
    compare_values,
};
use crate::id::Id;
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};

/// 执行内存级数据库查询：补全系统属性 → Rollup → Formula → Filter → Sort → Group
pub fn execute_database_query(
    properties: &[DbProperty],
    raw_rows: &[DbRow],
    related_rows_by_id: &HashMap<Id, DbRow>,
    config: &DbViewConfig,
    quick_search: Option<&str>,
) -> DatabaseQueryResult {
    let prop_by_name: HashMap<&str, &DbProperty> = properties
        .iter()
        .map(|p| (p.name.as_str(), p))
        .collect();

    let mut computed: Vec<ComputedRow> = Vec::with_capacity(raw_rows.len());

    for row in raw_rows {
        let mut values = row.values.clone();

        // 1. 系统内建属性（Title / CreatedTime / LastEditedTime）
        for prop in properties {
            match prop.prop_type {
                PropertyType::Title => {
                    values.insert(
                        prop.id.clone(),
                        PropertyValue::Text {
                            value: row.page.title.clone(),
                        },
                    );
                }
                PropertyType::CreatedTime => {
                    values.insert(
                        prop.id.clone(),
                        PropertyValue::Timestamp {
                            ms: row.page.created_at,
                        },
                    );
                }
                PropertyType::LastEditedTime => {
                    values.insert(
                        prop.id.clone(),
                        PropertyValue::Timestamp {
                            ms: row.page.updated_at,
                        },
                    );
                }
                _ => {}
            }
        }

        // 2. Rollup 聚合计算
        for prop in properties {
            if prop.prop_type == PropertyType::Rollup {
                let val = compute_rollup(prop, &values, related_rows_by_id);
                values.insert(prop.id.clone(), val);
            }
        }

        // 3. Formula AST 求值
        for prop in properties {
            if prop.prop_type == PropertyType::Formula
                && let Some(expr_src) = &prop.config.formula_expr
            {
                let val = eval_formula(expr_src, &prop_by_name, &values)
                    .unwrap_or_else(|e| PropertyValue::Text {
                        value: format!("#ERR: {e}"),
                    });
                values.insert(prop.id.clone(), val);
            }
        }

        computed.push(ComputedRow {
            page: row.page.clone(),
            values,
        });
    }

    // 4. Filter + 快速关键词检索
    let needle = quick_search
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);
    computed.retain(|row| {
        if !matches_filter_group(row, &config.filter) {
            return false;
        }
        if let Some(q) = &needle {
            if row.page.title.to_lowercase().contains(q) {
                return true;
            }
            return row
                .values
                .values()
                .any(|v| v.display_text().to_lowercase().contains(q));
        }
        true
    });

    // 5. 多级 Sort
    if !config.sorts.is_empty() {
        computed.sort_by(|a, b| {
            for rule in &config.sorts {
                let va = a
                    .values
                    .get(&rule.property_id)
                    .unwrap_or(&PropertyValue::Empty);
                let vb = b
                    .values
                    .get(&rule.property_id)
                    .unwrap_or(&PropertyValue::Empty);
                let ord = compare_values(va, vb);
                let ord = match rule.direction {
                    SortDirection::Asc => ord,
                    SortDirection::Desc => ord.reverse(),
                };
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            a.page
                .position
                .cmp(&b.page.position)
                .then_with(|| a.page.id.cmp(&b.page.id))
        });
    }

    // 6. Group 分组（Board 看板与分组列表共用）
    let groups = build_groups(properties, &computed, config.group_by_property_id.as_ref());

    DatabaseQueryResult {
        properties: properties.to_vec(),
        rows: computed,
        groups,
    }
}

fn compute_rollup(
    prop: &DbProperty,
    row_values: &HashMap<Id, PropertyValue>,
    related_rows: &HashMap<Id, DbRow>,
) -> PropertyValue {
    let Some(rel_prop_id) = &prop.config.rollup_relation_prop_id else {
        return PropertyValue::Empty;
    };
    let linked_ids = match row_values.get(rel_prop_id) {
        Some(PropertyValue::Relation { row_ids }) => row_ids.as_slice(),
        _ => &[],
    };
    let agg = prop.config.rollup_agg.unwrap_or(RollupAgg::Count);
    if agg == RollupAgg::Count {
        return PropertyValue::Number {
            value: linked_ids.len() as f64,
        };
    }
    let Some(target_prop_id) = &prop.config.rollup_target_prop_id else {
        return PropertyValue::Empty;
    };
    let target_vals: Vec<&PropertyValue> = linked_ids
        .iter()
        .filter_map(|rid| related_rows.get(rid))
        .filter_map(|r| r.values.get(target_prop_id))
        .collect();

    match agg {
        RollupAgg::Count => PropertyValue::Number {
            value: linked_ids.len() as f64,
        },
        RollupAgg::Sum => {
            let sum: f64 = target_vals.iter().filter_map(|v| v.as_number()).sum();
            PropertyValue::Number { value: sum }
        }
        RollupAgg::Avg => {
            let nums: Vec<f64> = target_vals.iter().filter_map(|v| v.as_number()).collect();
            if nums.is_empty() {
                PropertyValue::Number { value: 0.0 }
            } else {
                PropertyValue::Number {
                    value: nums.iter().sum::<f64>() / nums.len() as f64,
                }
            }
        }
        RollupAgg::Min => target_vals
            .iter()
            .filter_map(|v| v.as_number())
            .reduce(f64::min)
            .map(|value| PropertyValue::Number { value })
            .unwrap_or(PropertyValue::Empty),
        RollupAgg::Max => target_vals
            .iter()
            .filter_map(|v| v.as_number())
            .reduce(f64::max)
            .map(|value| PropertyValue::Number { value })
            .unwrap_or(PropertyValue::Empty),
        RollupAgg::PercentChecked => {
            if linked_ids.is_empty() {
                PropertyValue::Number { value: 0.0 }
            } else {
                let checked = target_vals.iter().filter(|v| v.as_bool()).count();
                PropertyValue::Number {
                    value: (checked as f64 / linked_ids.len() as f64) * 100.0,
                }
            }
        }
        RollupAgg::ShowOriginal => {
            let joined: Vec<String> = target_vals
                .iter()
                .map(|v| v.display_text())
                .filter(|s| !s.is_empty())
                .collect();
            PropertyValue::Text {
                value: joined.join(", "),
            }
        }
    }
}

fn matches_filter_group(row: &ComputedRow, group: &FilterGroup) -> bool {
    if group.rules.is_empty() {
        return true;
    }
    match group.combinator {
        FilterCombinator::And => group.rules.iter().all(|r| matches_filter_rule(row, r)),
        FilterCombinator::Or => group.rules.iter().any(|r| matches_filter_rule(row, r)),
    }
}

fn matches_filter_rule(row: &ComputedRow, rule: &FilterRule) -> bool {
    let val = row
        .values
        .get(&rule.property_id)
        .unwrap_or(&PropertyValue::Empty);
    let text_l = val.display_text().to_lowercase();
    let target_l = rule.value.trim().to_lowercase();
    match rule.op {
        FilterOp::Equals => text_l == target_l,
        FilterOp::NotEquals => text_l != target_l,
        FilterOp::Contains => text_l.contains(&target_l),
        FilterOp::NotContains => !text_l.contains(&target_l),
        FilterOp::IsEmpty => val.is_empty(),
        FilterOp::IsNotEmpty => !val.is_empty(),
        FilterOp::GreaterThan => match (val.as_number(), rule.value.trim().parse::<f64>().ok()) {
            (Some(a), Some(b)) => a > b,
            _ => val.display_text() > rule.value,
        },
        FilterOp::LessThan => match (val.as_number(), rule.value.trim().parse::<f64>().ok()) {
            (Some(a), Some(b)) => a < b,
            _ => val.display_text() < rule.value,
        },
        FilterOp::Checked => val.as_bool(),
        FilterOp::Unchecked => !val.as_bool(),
    }
}

fn build_groups(
    properties: &[DbProperty],
    rows: &[ComputedRow],
    group_prop_id: Option<&Id>,
) -> Vec<RowGroup> {
    let target_prop = group_prop_id
        .and_then(|id| properties.iter().find(|p| &p.id == id))
        .or_else(|| {
            properties
                .iter()
                .find(|p| matches!(p.prop_type, PropertyType::Status | PropertyType::Select))
        });

    let Some(prop) = target_prop else {
        return vec![RowGroup {
            key: "全部".to_string(),
            color: "gray".to_string(),
            rows: rows.to_vec(),
        }];
    };

    let mut groups: Vec<RowGroup> = Vec::new();
    let mut index_by_key: HashMap<String, usize> = HashMap::new();

    // 先按已定义选项顺序建立泳道（确保空泳道也在看板显示）
    for opt in &prop.config.options {
        let idx = groups.len();
        index_by_key.insert(opt.name.clone(), idx);
        groups.push(RowGroup {
            key: opt.name.clone(),
            color: opt.color.clone(),
            rows: Vec::new(),
        });
    }

    let mut ungrouped: BTreeMap<String, Vec<ComputedRow>> = BTreeMap::new();
    for row in rows {
        let key = match row.values.get(&prop.id) {
            Some(PropertyValue::Status { value }) | Some(PropertyValue::Select { value })
                if !value.trim().is_empty() =>
            {
                value.clone()
            }
            Some(PropertyValue::Checkbox { value }) => {
                if *value {
                    "已完成".to_string()
                } else {
                    "未完成".to_string()
                }
            }
            Some(v) if !v.is_empty() => v.display_text(),
            _ => "未分类".to_string(),
        };
        if let Some(&idx) = index_by_key.get(&key) {
            groups[idx].rows.push(row.clone());
        } else {
            ungrouped.entry(key).or_default().push(row.clone());
        }
    }

    for (key, list) in ungrouped {
        groups.push(RowGroup {
            key,
            color: "gray".to_string(),
            rows: list,
        });
    }

    groups
}

// ======================== Formula AST 解析与求值引擎 ========================

