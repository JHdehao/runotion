//! 数据库查询执行器：Rollup 聚合、Formula 求值、FilterGroup 过滤、SortRule 排序与看板分组

use super::formula::{FormulaAst, eval_formula_ast, parse_formula};
use super::{
    ComputedRow, DatabaseQueryResult, DbProperty, DbRow, DbViewConfig, FilterCombinator, FilterGroup,
    FilterOp, FilterRule, PropertyType, PropertyValue, RollupAgg, RowGroup, SortDirection,
    compare_values,
};
use crate::id::Id;
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};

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
    let (eval_order, formula_plans) = plan_formulas(properties);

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
                let val = compute_rollup(prop, properties, &values, related_rows_by_id);
                values.insert(prop.id.clone(), val);
            }
        }

        // 3. Formula AST 求值（按依赖拓扑序；AST 已按属性预解析，跨行复用）
        for &idx in &eval_order {
            let prop = &properties[idx];
            match &formula_plans[&idx] {
                FormulaPlan::Clear => {
                    values.remove(&prop.id);
                }
                FormulaPlan::Error(msg) => {
                    values.insert(
                        prop.id.clone(),
                        PropertyValue::Text { value: msg.clone() },
                    );
                }
                FormulaPlan::Eval(ast) => {
                    let val = eval_formula_ast(ast, &prop_by_name, &values)
                        .unwrap_or_else(|e| PropertyValue::Text {
                            value: format!("#ERR: {e}"),
                        });
                    values.insert(prop.id.clone(), val);
                }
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
                // 空值始终沉底：不参与降序反转，仅反转非空值之间的顺序
                let ord = if va.is_empty() || vb.is_empty() {
                    compare_values(va, vb)
                } else {
                    let base = compare_values(va, vb);
                    match rule.direction {
                        SortDirection::Asc => base,
                        SortDirection::Desc => base.reverse(),
                    }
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

enum FormulaPlan {
    Clear,
    Eval(FormulaAst),
    Error(String),
}

/// 预解析所有 Formula 属性并做依赖拓扑排序；循环引用标记为 `#ERR` 而非静默读到旧值
fn plan_formulas(properties: &[DbProperty]) -> (Vec<usize>, HashMap<usize, FormulaPlan>) {
    let formula_indices: Vec<usize> = properties
        .iter()
        .enumerate()
        .filter(|(_, p)| p.prop_type == PropertyType::Formula)
        .map(|(idx, _)| idx)
        .collect();
    let name_to_idx: HashMap<&str, usize> = formula_indices
        .iter()
        .map(|&idx| (properties[idx].name.as_str(), idx))
        .collect();

    let mut plans: HashMap<usize, FormulaPlan> = HashMap::new();
    let mut deps: HashMap<usize, Vec<usize>> = HashMap::new();
    for &idx in &formula_indices {
        let prop = &properties[idx];
        let src = prop
            .config
            .formula_expr
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let Some(src) = src else {
            plans.insert(idx, FormulaPlan::Clear);
            deps.insert(idx, Vec::new());
            continue;
        };
        match parse_formula(src) {
            Ok(ast) => {
                let mut refs = HashSet::new();
                for name in ast.referenced_props() {
                    if let Some(&dep_idx) = name_to_idx.get(name.as_str()) {
                        refs.insert(dep_idx);
                    }
                }
                let mut dep_list: Vec<usize> = refs.into_iter().collect();
                dep_list.sort_unstable();
                deps.insert(idx, dep_list);
                plans.insert(idx, FormulaPlan::Eval(ast));
            }
            Err(e) => {
                deps.insert(idx, Vec::new());
                plans.insert(idx, FormulaPlan::Error(format!("#ERR: {e}")));
            }
        }
    }

    let mut eval_order = Vec::with_capacity(formula_indices.len());
    let mut resolved: HashSet<usize> = HashSet::new();
    let mut remaining = formula_indices;
    loop {
        if remaining.is_empty() {
            break;
        }
        let mut progress = false;
        let mut next_remaining = Vec::new();
        for idx in remaining {
            let ready = match plans.get(&idx) {
                Some(FormulaPlan::Clear | FormulaPlan::Error(_)) => true,
                _ => deps
                    .get(&idx)
                    .is_none_or(|ds| ds.iter().all(|d| resolved.contains(d))),
            };
            if ready {
                resolved.insert(idx);
                eval_order.push(idx);
                progress = true;
            } else {
                next_remaining.push(idx);
            }
        }
        if next_remaining.is_empty() {
            break;
        }
        if !progress {
            for idx in next_remaining {
                plans.insert(
                    idx,
                    FormulaPlan::Error("#ERR: formula cycle detected".to_string()),
                );
                eval_order.push(idx);
            }
            break;
        }
        remaining = next_remaining;
    }
    (eval_order, plans)
}

fn compute_rollup(
    prop: &DbProperty,
    properties: &[DbProperty],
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
    // `related_rows` 只带原始存储值；若目标列是 Formula/Rollup 等计算列，
    // 聚合会静默读到缺失或过期的值，必须显式拒绝。
    if properties.iter().any(|p| {
        &p.id == target_prop_id && matches!(p.prop_type, PropertyType::Formula | PropertyType::Rollup)
    }) {
        return PropertyValue::Text {
            value: "#ERR: rollup target cannot be a computed property".to_string(),
        };
    }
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

fn parse_rule_number(raw: &str) -> Option<f64> {
    raw.trim().parse::<f64>().ok()
}

fn parse_rule_bool(raw: &str) -> Option<bool> {
    match raw.trim().to_lowercase().as_str() {
        "true" | "yes" | "1" | "✓" | "checked" => Some(true),
        "false" | "no" | "0" | "unchecked" | "" => Some(false),
        _ => None,
    }
}

fn numeric_eq(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1.0)
}

fn filter_value_equals(val: &PropertyValue, raw_target: &str) -> bool {
    if matches!(val, PropertyValue::Checkbox { .. })
        && let Some(expected) = parse_rule_bool(raw_target)
    {
        return val.as_bool() == expected;
    }
    if let (Some(a), Some(b)) = (val.as_number(), parse_rule_number(raw_target)) {
        return numeric_eq(a, b);
    }
    val.display_text().to_lowercase() == raw_target.trim().to_lowercase()
}

fn filter_value_contains(val: &PropertyValue, raw_target: &str) -> bool {
    if matches!(val, PropertyValue::Number { .. })
        && let (Some(a), Some(b)) = (val.as_number(), parse_rule_number(raw_target))
    {
        return numeric_eq(a, b);
    }
    val.display_text()
        .to_lowercase()
        .contains(&raw_target.trim().to_lowercase())
}

fn matches_filter_rule(row: &ComputedRow, rule: &FilterRule) -> bool {
    let val = row
        .values
        .get(&rule.property_id)
        .unwrap_or(&PropertyValue::Empty);
    match rule.op {
        FilterOp::Equals => filter_value_equals(val, &rule.value),
        FilterOp::NotEquals => !filter_value_equals(val, &rule.value),
        FilterOp::Contains => filter_value_contains(val, &rule.value),
        FilterOp::NotContains => !filter_value_contains(val, &rule.value),
        FilterOp::IsEmpty => val.is_empty(),
        FilterOp::IsNotEmpty => !val.is_empty(),
        FilterOp::GreaterThan => match (val.as_number(), parse_rule_number(&rule.value)) {
            (Some(a), Some(b)) => a > b,
            _ => val.display_text() > rule.value,
        },
        FilterOp::LessThan => match (val.as_number(), parse_rule_number(&rule.value)) {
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
    // 仅当未显式指定分组属性时才自动回退到首个 Status/Select；
    // 显式指定但属性已被删除时保持单一「全部」分组，避免静默按错误维度分组。
    let target_prop = match group_prop_id {
        Some(id) => properties.iter().find(|p| &p.id == id),
        None => properties
            .iter()
            .find(|p| matches!(p.prop_type, PropertyType::Status | PropertyType::Select)),
    };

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

