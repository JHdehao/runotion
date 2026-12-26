//! Phase 3：Notion 数据库引擎（17 种属性、Filter/Sort/Group、Relation/Rollup、Formula AST、AI Autofill）

use crate::error::{CoreError, CoreResult};
use crate::id::Id;
use crate::model::Page;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};

/// 17 种 Notion 标准数据库属性类型
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PropertyType {
    Title,
    Text,
    Number,
    Select,
    MultiSelect,
    Status,
    Date,
    Checkbox,
    Url,
    Email,
    Phone,
    Files,
    Relation,
    Rollup,
    Formula,
    CreatedTime,
    LastEditedTime,
}

impl PropertyType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Text => "text",
            Self::Number => "number",
            Self::Select => "select",
            Self::MultiSelect => "multi_select",
            Self::Status => "status",
            Self::Date => "date",
            Self::Checkbox => "checkbox",
            Self::Url => "url",
            Self::Email => "email",
            Self::Phone => "phone",
            Self::Files => "files",
            Self::Relation => "relation",
            Self::Rollup => "rollup",
            Self::Formula => "formula",
            Self::CreatedTime => "created_time",
            Self::LastEditedTime => "last_edited_time",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "title" => Some(Self::Title),
            "text" => Some(Self::Text),
            "number" => Some(Self::Number),
            "select" => Some(Self::Select),
            "multi_select" => Some(Self::MultiSelect),
            "status" => Some(Self::Status),
            "date" => Some(Self::Date),
            "checkbox" => Some(Self::Checkbox),
            "url" => Some(Self::Url),
            "email" => Some(Self::Email),
            "phone" => Some(Self::Phone),
            "files" => Some(Self::Files),
            "relation" => Some(Self::Relation),
            "rollup" => Some(Self::Rollup),
            "formula" => Some(Self::Formula),
            "created_time" => Some(Self::CreatedTime),
            "last_edited_time" => Some(Self::LastEditedTime),
            _ => None,
        }
    }

    pub fn icon(&self) -> &'static str {
        match self {
            Self::Title => "Aa",
            Self::Text => "≡",
            Self::Number => "#",
            Self::Select => "▾",
            Self::MultiSelect => "☰",
            Self::Status => "◉",
            Self::Date => "📅",
            Self::Checkbox => "☑",
            Self::Url => "🔗",
            Self::Email => "@",
            Self::Phone => "☎",
            Self::Files => "📎",
            Self::Relation => "↗",
            Self::Rollup => "Σ",
            Self::Formula => "fx",
            Self::CreatedTime => "◷",
            Self::LastEditedTime => "↻",
        }
    }

    pub fn display_label(&self) -> &'static str {
        match self {
            Self::Title => "标题",
            Self::Text => "文本",
            Self::Number => "数字",
            Self::Select => "单选",
            Self::MultiSelect => "多选",
            Self::Status => "状态",
            Self::Date => "日期",
            Self::Checkbox => "复选框",
            Self::Url => "网址",
            Self::Email => "邮箱",
            Self::Phone => "电话",
            Self::Files => "附件",
            Self::Relation => "关联",
            Self::Rollup => "汇总",
            Self::Formula => "公式",
            Self::CreatedTime => "创建时间",
            Self::LastEditedTime => "更新时间",
        }
    }

    pub fn is_computed(&self) -> bool {
        matches!(
            self,
            Self::Rollup | Self::Formula | Self::CreatedTime | Self::LastEditedTime
        )
    }

    pub const ALL: &'static [PropertyType] = &[
        Self::Title,
        Self::Text,
        Self::Number,
        Self::Select,
        Self::MultiSelect,
        Self::Status,
        Self::Date,
        Self::Checkbox,
        Self::Url,
        Self::Email,
        Self::Phone,
        Self::Files,
        Self::Relation,
        Self::Rollup,
        Self::Formula,
        Self::CreatedTime,
        Self::LastEditedTime,
    ];
}

/// Select / MultiSelect / Status 选项定义
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectOption {
    pub id: String,
    pub name: String,
    /// Notion 语义色 Token（gray/blue/green/yellow/orange/red/purple/pink/brown）
    pub color: String,
}

impl SelectOption {
    pub fn new(name: impl Into<String>, color: impl Into<String>) -> Self {
        let name = name.into();
        Self {
            id: name.clone(),
            name,
            color: color.into(),
        }
    }
}

/// Rollup 聚合函数
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RollupAgg {
    Count,
    Sum,
    Avg,
    Min,
    Max,
    PercentChecked,
    ShowOriginal,
}

/// 属性类型配置（存在 `db_properties.config_json`）
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PropertyConfig {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<SelectOption>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number_format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relation_database_id: Option<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rollup_relation_prop_id: Option<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rollup_target_prop_id: Option<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rollup_agg: Option<RollupAgg>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formula_expr: Option<String>,
}

/// AI Autofill 列配置（存在 `db_properties.ai_autofill_json`）
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiAutofillConfig {
    pub prompt: String,
    #[serde(default)]
    pub auto_on_new_row: bool,
}

/// 数据库属性列定义（对应 `db_properties` 表）
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DbProperty {
    pub id: Id,
    pub database_id: Id,
    pub name: String,
    pub prop_type: PropertyType,
    pub config: PropertyConfig,
    pub ai_autofill: Option<AiAutofillConfig>,
    pub position: String,
    pub updated_at: i64,
    pub hlc: String,
}

/// 17 种属性单元格运行时值
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PropertyValue {
    #[default]
    Empty,
    Text {
        value: String,
    },
    Number {
        value: f64,
    },
    Select {
        value: String,
    },
    MultiSelect {
        values: Vec<String>,
    },
    Status {
        value: String,
    },
    Date {
        /// ISO 日期 `YYYY-MM-DD`（可选时间）
        start: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end: Option<String>,
    },
    Checkbox {
        value: bool,
    },
    Url {
        value: String,
    },
    Email {
        value: String,
    },
    Phone {
        value: String,
    },
    Files {
        names: Vec<String>,
    },
    Relation {
        row_ids: Vec<Id>,
    },
    Timestamp {
        ms: i64,
    },
}

impl PropertyValue {
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Empty => true,
            Self::Text { value }
            | Self::Select { value }
            | Self::Status { value }
            | Self::Url { value }
            | Self::Email { value }
            | Self::Phone { value } => value.trim().is_empty(),
            Self::Date { start, .. } => start.trim().is_empty(),
            Self::MultiSelect { values } => values.is_empty(),
            Self::Files { names } => names.is_empty(),
            Self::Relation { row_ids } => row_ids.is_empty(),
            Self::Number { .. } | Self::Checkbox { .. } | Self::Timestamp { .. } => false,
        }
    }

    pub fn as_number(&self) -> Option<f64> {
        match self {
            Self::Number { value } => Some(*value),
            Self::Text { value } => value.trim().parse::<f64>().ok(),
            Self::Checkbox { value } => Some(if *value { 1.0 } else { 0.0 }),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> bool {
        match self {
            Self::Empty => false,
            Self::Checkbox { value } => *value,
            Self::Number { value } => *value != 0.0,
            _ => !self.is_empty(),
        }
    }

    /// 供表格/卡片/公式展示的人类可读格式化文本
    pub fn display_text(&self) -> String {
        match self {
            Self::Empty => String::new(),
            Self::Text { value }
            | Self::Select { value }
            | Self::Status { value }
            | Self::Url { value }
            | Self::Email { value }
            | Self::Phone { value } => value.clone(),
            Self::Number { value } => {
                if (value.fract()).abs() < 1e-9 {
                    format!("{:.0}", value)
                } else {
                    format!("{:.2}", value)
                }
            }
            Self::MultiSelect { values } => values.join(", "),
            Self::Date { start, end } => match end {
                Some(e) if !e.is_empty() => format!("{start} → {e}"),
                _ => start.clone(),
            },
            Self::Checkbox { value } => {
                if *value {
                    "✓".to_string()
                } else {
                    String::new()
                }
            }
            Self::Files { names } => names.join(", "),
            Self::Relation { row_ids } => {
                if row_ids.is_empty() {
                    String::new()
                } else {
                    format!("↗ {} 项", row_ids.len())
                }
            }
            Self::Timestamp { ms } => format_timestamp_date(*ms),
        }
    }
}

/// 将毫秒时间戳转换为 `YYYY-MM-DD`（纯整数 Howard Hinnant 算法，零外部日期依赖，全端 iOS 兼容）
pub fn format_timestamp_date(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// 解析 `YYYY-MM-DD` 为自 Unix 纪元起的天数
pub fn parse_iso_date_days(raw: &str) -> Option<i64> {
    let prefix = raw.trim().get(..10)?;
    let mut parts = prefix.split('-');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some(days_from_civil(y, m, d))
}

/// 解析 `YYYY-MM-DD` 为 `(year, month, day)`
pub fn parse_iso_ymd(raw: &str) -> Option<(i32, u32, u32)> {
    let prefix = raw.trim().get(..10)?;
    let mut parts = prefix.split('-');
    let y: i32 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some((y, m, d))
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    let y = y + if m <= 2 { 1 } else { 0 };
    (y, m, d)
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = y - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = m as u64;
    let d = d as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

/// 某年某月的总天数与 1 号的星期（0=周日 .. 6=周六）
pub fn month_calendar_grid(year: i32, month: u32) -> (u32, u32) {
    let first_days = days_from_civil(i64::from(year), month, 1);
    // 1970-01-01 是星期四 (4)
    let first_weekday = ((first_days + 4).rem_euclid(7)) as u32;
    let (ny, nm) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    let next_days = days_from_civil(i64::from(ny), nm, 1);
    let days_in_month = (next_days - first_days).max(28) as u32;
    (first_weekday, days_in_month)
}

/// 统一值比较（用于 Sort）
pub fn compare_values(a: &PropertyValue, b: &PropertyValue) -> Ordering {
    match (a.is_empty(), b.is_empty()) {
        (true, true) => return Ordering::Equal,
        (true, false) => return Ordering::Greater,
        (false, true) => return Ordering::Less,
        (false, false) => {}
    }
    match (a, b) {
        (PropertyValue::Number { value: x }, PropertyValue::Number { value: y }) => {
            x.partial_cmp(y).unwrap_or(Ordering::Equal)
        }
        (PropertyValue::Checkbox { value: x }, PropertyValue::Checkbox { value: y }) => x.cmp(y),
        (PropertyValue::Timestamp { ms: x }, PropertyValue::Timestamp { ms: y }) => x.cmp(y),
        (PropertyValue::Date { start: x, .. }, PropertyValue::Date { start: y, .. }) => x.cmp(y),
        _ => a
            .display_text()
            .to_lowercase()
            .cmp(&b.display_text().to_lowercase()),
    }
}

/// 5 种数据库视图类型（与 `db_views.view_type` CHECK 一致）
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DbViewType {
    Table,
    Board,
    Calendar,
    List,
    Gallery,
}

impl DbViewType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Table => "table",
            Self::Board => "board",
            Self::Calendar => "calendar",
            Self::List => "list",
            Self::Gallery => "gallery",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "table" => Some(Self::Table),
            "board" => Some(Self::Board),
            "calendar" => Some(Self::Calendar),
            "list" => Some(Self::List),
            "gallery" => Some(Self::Gallery),
            _ => None,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Table => "表格",
            Self::Board => "看板",
            Self::Calendar => "日历",
            Self::List => "列表",
            Self::Gallery => "画廊",
        }
    }

    pub fn icon(&self) -> &'static str {
        match self {
            Self::Table => "⊞",
            Self::Board => "⫼",
            Self::Calendar => "📅",
            Self::List => "☰",
            Self::Gallery => "▦",
        }
    }
}

/// 筛选运算符
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterOp {
    Equals,
    NotEquals,
    Contains,
    NotContains,
    IsEmpty,
    IsNotEmpty,
    GreaterThan,
    LessThan,
    Checked,
    Unchecked,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FilterRule {
    pub property_id: Id,
    pub op: FilterOp,
    #[serde(default)]
    pub value: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterCombinator {
    #[default]
    And,
    Or,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FilterGroup {
    #[serde(default)]
    pub combinator: FilterCombinator,
    #[serde(default)]
    pub rules: Vec<FilterRule>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortDirection {
    #[default]
    Asc,
    Desc,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortRule {
    pub property_id: Id,
    pub direction: SortDirection,
}

/// 视图配置（存在 `db_views.config_json`）
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DbViewConfig {
    #[serde(default)]
    pub filter: FilterGroup,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sorts: Vec<SortRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_by_property_id: Option<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date_property_id: Option<Id>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_property_ids: Vec<Id>,
}

/// 数据库视图记录（对应 `db_views` 表）
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DbView {
    pub id: Id,
    pub database_id: Id,
    pub name: String,
    pub view_type: DbViewType,
    pub config: DbViewConfig,
    pub position: String,
    pub updated_at: i64,
    pub hlc: String,
}

/// 一条完整的数据库行（行即 `PageKind::Row` 页面 + 所有属性值映射）
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DbRow {
    pub page: Page,
    pub values: HashMap<Id, PropertyValue>,
}

/// 经引擎计算后的数据库行（含 Title/Timestamp/Rollup/Formula 计算结果）
#[derive(Clone, Debug, PartialEq)]
pub struct ComputedRow {
    pub page: Page,
    pub values: HashMap<Id, PropertyValue>,
}

/// 查询结果分组（用于 Board 看板或分组列表）
#[derive(Clone, Debug, PartialEq)]
pub struct RowGroup {
    pub key: String,
    pub color: String,
    pub rows: Vec<ComputedRow>,
}

/// 完整查询输出
#[derive(Clone, Debug, PartialEq)]
pub struct DatabaseQueryResult {
    pub properties: Vec<DbProperty>,
    pub rows: Vec<ComputedRow>,
    pub groups: Vec<RowGroup>,
}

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

#[derive(Clone, Debug, PartialEq)]
enum FormulaVal {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
}

impl FormulaVal {
    fn as_bool(&self) -> bool {
        match self {
            Self::Null => false,
            Self::Bool(b) => *b,
            Self::Num(n) => *n != 0.0,
            Self::Str(s) => !s.is_empty(),
        }
    }

    fn as_num(&self) -> f64 {
        match self {
            Self::Null => 0.0,
            Self::Bool(b) => {
                if *b {
                    1.0
                } else {
                    0.0
                }
            }
            Self::Num(n) => *n,
            Self::Str(s) => s.trim().parse::<f64>().unwrap_or(0.0),
        }
    }

    fn as_str(&self) -> String {
        match self {
            Self::Null => String::new(),
            Self::Bool(b) => b.to_string(),
            Self::Num(n) => {
                if n.fract().abs() < 1e-9 {
                    format!("{:.0}", n)
                } else {
                    format!("{:.2}", n)
                }
            }
            Self::Str(s) => s.clone(),
        }
    }

    fn into_property_value(self) -> PropertyValue {
        match self {
            Self::Null => PropertyValue::Empty,
            Self::Bool(value) => PropertyValue::Checkbox { value },
            Self::Num(value) => PropertyValue::Number { value },
            Self::Str(value) => PropertyValue::Text { value },
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Num(f64),
    Str(String),
    Ident(String),
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    EqEq,
    NotEq,
    Lt,
    Le,
    Gt,
    Ge,
    AndAnd,
    OrOr,
    Bang,
    LParen,
    RParen,
    Comma,
}

fn tokenize(src: &str) -> CoreResult<Vec<Token>> {
    let mut out = Vec::new();
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if ch == '"' || ch == '\'' {
            let quote = ch;
            i += 1;
            let mut s = String::new();
            while i < chars.len() && chars[i] != quote {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    i += 1;
                }
                s.push(chars[i]);
                i += 1;
            }
            if i >= chars.len() {
                return Err(CoreError::InvalidInput("unterminated string".into()));
            }
            i += 1;
            out.push(Token::Str(s));
            continue;
        }
        if ch.is_ascii_digit() {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            let raw: String = chars[start..i].iter().collect();
            let num: f64 = raw
                .parse()
                .map_err(|_| CoreError::InvalidInput(format!("invalid number: {raw}")))?;
            out.push(Token::Num(num));
            continue;
        }
        if ch.is_alphabetic() || ch == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let ident: String = chars[start..i].iter().collect();
            out.push(Token::Ident(ident));
            continue;
        }
        let next = chars.get(i + 1).copied();
        match (ch, next) {
            ('=', Some('=')) => {
                out.push(Token::EqEq);
                i += 2;
            }
            ('!', Some('=')) => {
                out.push(Token::NotEq);
                i += 2;
            }
            ('<', Some('=')) => {
                out.push(Token::Le);
                i += 2;
            }
            ('>', Some('=')) => {
                out.push(Token::Ge);
                i += 2;
            }
            ('&', Some('&')) => {
                out.push(Token::AndAnd);
                i += 2;
            }
            ('|', Some('|')) => {
                out.push(Token::OrOr);
                i += 2;
            }
            ('+', _) => {
                out.push(Token::Plus);
                i += 1;
            }
            ('-', _) => {
                out.push(Token::Minus);
                i += 1;
            }
            ('*', _) => {
                out.push(Token::Star);
                i += 1;
            }
            ('/', _) => {
                out.push(Token::Slash);
                i += 1;
            }
            ('%', _) => {
                out.push(Token::Percent);
                i += 1;
            }
            ('<', _) => {
                out.push(Token::Lt);
                i += 1;
            }
            ('>', _) => {
                out.push(Token::Gt);
                i += 1;
            }
            ('!', _) => {
                out.push(Token::Bang);
                i += 1;
            }
            ('(', _) => {
                out.push(Token::LParen);
                i += 1;
            }
            (')', _) => {
                out.push(Token::RParen);
                i += 1;
            }
            (',', _) => {
                out.push(Token::Comma);
                i += 1;
            }
            _ => {
                return Err(CoreError::InvalidInput(format!(
                    "unexpected char in formula: {ch}"
                )));
            }
        }
    }
    Ok(out)
}

#[derive(Clone, Debug)]
enum Expr {
    Lit(FormulaVal),
    Unary {
        op: Token,
        expr: Box<Expr>,
    },
    Binary {
        op: Token,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Call {
        name: String,
        args: Vec<Expr>,
    },
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<Token> {
        if self.pos < self.tokens.len() {
            let tok = self.tokens[self.pos].clone();
            self.pos += 1;
            Some(tok)
        } else {
            None
        }
    }

    fn parse_or(&mut self) -> CoreResult<Expr> {
        let mut left = self.parse_and()?;
        while matches!(self.peek(), Some(Token::OrOr)) {
            let op = self.next().unwrap_or(Token::OrOr);
            let right = self.parse_and()?;
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> CoreResult<Expr> {
        let mut left = self.parse_cmp()?;
        while matches!(self.peek(), Some(Token::AndAnd)) {
            let op = self.next().unwrap_or(Token::AndAnd);
            let right = self.parse_cmp()?;
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_cmp(&mut self) -> CoreResult<Expr> {
        let mut left = self.parse_add()?;
        while matches!(
            self.peek(),
            Some(Token::EqEq | Token::NotEq | Token::Lt | Token::Le | Token::Gt | Token::Ge)
        ) {
            let op = self.next().unwrap_or(Token::EqEq);
            let right = self.parse_add()?;
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_add(&mut self) -> CoreResult<Expr> {
        let mut left = self.parse_mul()?;
        while matches!(self.peek(), Some(Token::Plus | Token::Minus)) {
            let op = self.next().unwrap_or(Token::Plus);
            let right = self.parse_mul()?;
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_mul(&mut self) -> CoreResult<Expr> {
        let mut left = self.parse_unary()?;
        while matches!(self.peek(), Some(Token::Star | Token::Slash | Token::Percent)) {
            let op = self.next().unwrap_or(Token::Star);
            let right = self.parse_unary()?;
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> CoreResult<Expr> {
        if matches!(self.peek(), Some(Token::Minus | Token::Bang)) {
            let op = self.next().unwrap_or(Token::Minus);
            let expr = self.parse_unary()?;
            return Ok(Expr::Unary {
                op,
                expr: Box::new(expr),
            });
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> CoreResult<Expr> {
        let Some(tok) = self.next() else {
            return Err(CoreError::InvalidInput("unexpected end of formula".into()));
        };
        match tok {
            Token::Num(n) => Ok(Expr::Lit(FormulaVal::Num(n))),
            Token::Str(s) => Ok(Expr::Lit(FormulaVal::Str(s))),
            Token::Ident(name) => {
                if matches!(self.peek(), Some(Token::LParen)) {
                    let _ = self.next();
                    let mut args = Vec::new();
                    if !matches!(self.peek(), Some(Token::RParen)) {
                        loop {
                            args.push(self.parse_or()?);
                            if matches!(self.peek(), Some(Token::Comma)) {
                                let _ = self.next();
                            } else {
                                break;
                            }
                        }
                    }
                    if !matches!(self.next(), Some(Token::RParen)) {
                        return Err(CoreError::InvalidInput("expected ')'".into()));
                    }
                    Ok(Expr::Call { name, args })
                } else if name.eq_ignore_ascii_case("true") {
                    Ok(Expr::Lit(FormulaVal::Bool(true)))
                } else if name.eq_ignore_ascii_case("false") {
                    Ok(Expr::Lit(FormulaVal::Bool(false)))
                } else {
                    // 裸标识符按列名处理
                    Ok(Expr::Call {
                        name: "prop".to_string(),
                        args: vec![Expr::Lit(FormulaVal::Str(name))],
                    })
                }
            }
            Token::LParen => {
                let expr = self.parse_or()?;
                if !matches!(self.next(), Some(Token::RParen)) {
                    return Err(CoreError::InvalidInput("expected ')'".into()));
                }
                Ok(expr)
            }
            _ => Err(CoreError::InvalidInput("unexpected token in formula".into())),
        }
    }
}

fn eval_expr(
    expr: &Expr,
    props: &HashMap<&str, &DbProperty>,
    values: &HashMap<Id, PropertyValue>,
) -> CoreResult<FormulaVal> {
    match expr {
        Expr::Lit(v) => Ok(v.clone()),
        Expr::Unary { op, expr } => {
            let v = eval_expr(expr, props, values)?;
            match op {
                Token::Minus => Ok(FormulaVal::Num(-v.as_num())),
                Token::Bang => Ok(FormulaVal::Bool(!v.as_bool())),
                _ => Ok(v),
            }
        }
        Expr::Binary { op, left, right } => {
            let l = eval_expr(left, props, values)?;
            match op {
                Token::AndAnd => {
                    if !l.as_bool() {
                        return Ok(FormulaVal::Bool(false));
                    }
                    return Ok(FormulaVal::Bool(
                        eval_expr(right, props, values)?.as_bool(),
                    ));
                }
                Token::OrOr => {
                    if l.as_bool() {
                        return Ok(FormulaVal::Bool(true));
                    }
                    return Ok(FormulaVal::Bool(
                        eval_expr(right, props, values)?.as_bool(),
                    ));
                }
                _ => {}
            }
            let r = eval_expr(right, props, values)?;
            match op {
                Token::Plus => match (&l, &r) {
                    (FormulaVal::Str(_), _) | (_, FormulaVal::Str(_)) => {
                        Ok(FormulaVal::Str(format!("{}{}", l.as_str(), r.as_str())))
                    }
                    _ => Ok(FormulaVal::Num(l.as_num() + r.as_num())),
                },
                Token::Minus => Ok(FormulaVal::Num(l.as_num() - r.as_num())),
                Token::Star => Ok(FormulaVal::Num(l.as_num() * r.as_num())),
                Token::Slash => {
                    let denom = r.as_num();
                    if denom.abs() < 1e-12 {
                        Ok(FormulaVal::Num(0.0))
                    } else {
                        Ok(FormulaVal::Num(l.as_num() / denom))
                    }
                }
                Token::Percent => {
                    let denom = r.as_num();
                    if denom.abs() < 1e-12 {
                        Ok(FormulaVal::Num(0.0))
                    } else {
                        Ok(FormulaVal::Num(l.as_num() % denom))
                    }
                }
                Token::EqEq => Ok(FormulaVal::Bool(l.as_str() == r.as_str())),
                Token::NotEq => Ok(FormulaVal::Bool(l.as_str() != r.as_str())),
                Token::Lt => Ok(FormulaVal::Bool(l.as_num() < r.as_num())),
                Token::Le => Ok(FormulaVal::Bool(l.as_num() <= r.as_num())),
                Token::Gt => Ok(FormulaVal::Bool(l.as_num() > r.as_num())),
                Token::Ge => Ok(FormulaVal::Bool(l.as_num() >= r.as_num())),
                _ => Ok(FormulaVal::Null),
            }
        }
        Expr::Call { name, args } => eval_call(name, args, props, values),
    }
}

fn eval_call(
    name: &str,
    args: &[Expr],
    props: &HashMap<&str, &DbProperty>,
    values: &HashMap<Id, PropertyValue>,
) -> CoreResult<FormulaVal> {
    let fname = name.to_ascii_lowercase();
    if fname == "if" {
        if args.len() != 3 {
            return Err(CoreError::InvalidInput("if() requires 3 args".into()));
        }
        let cond = eval_expr(&args[0], props, values)?.as_bool();
        return eval_expr(if cond { &args[1] } else { &args[2] }, props, values);
    }

    let mut evaled = Vec::with_capacity(args.len());
    for a in args {
        evaled.push(eval_expr(a, props, values)?);
    }

    match fname.as_str() {
        "prop" => {
            let col = evaled.first().map(FormulaVal::as_str).unwrap_or_default();
            let Some(p) = props.get(col.as_str()) else {
                return Ok(FormulaVal::Null);
            };
            let v = values.get(&p.id).unwrap_or(&PropertyValue::Empty);
            Ok(match v {
                PropertyValue::Empty => FormulaVal::Null,
                PropertyValue::Number { value } => FormulaVal::Num(*value),
                PropertyValue::Checkbox { value } => FormulaVal::Bool(*value),
                other => FormulaVal::Str(other.display_text()),
            })
        }
        "concat" => Ok(FormulaVal::Str(
            evaled.iter().map(FormulaVal::as_str).collect::<String>(),
        )),
        "length" => Ok(FormulaVal::Num(
            evaled
                .first()
                .map(|v| v.as_str().chars().count() as f64)
                .unwrap_or(0.0),
        )),
        "upper" => Ok(FormulaVal::Str(
            evaled
                .first()
                .map(|v| v.as_str().to_uppercase())
                .unwrap_or_default(),
        )),
        "lower" => Ok(FormulaVal::Str(
            evaled
                .first()
                .map(|v| v.as_str().to_lowercase())
                .unwrap_or_default(),
        )),
        "format" => Ok(FormulaVal::Str(
            evaled.first().map(FormulaVal::as_str).unwrap_or_default(),
        )),
        "empty" => Ok(FormulaVal::Bool(
            evaled.first().is_none_or(|v| v.as_str().trim().is_empty()),
        )),
        "contains" => {
            let hay = evaled.first().map(FormulaVal::as_str).unwrap_or_default();
            let sub = evaled.get(1).map(FormulaVal::as_str).unwrap_or_default();
            Ok(FormulaVal::Bool(hay.contains(&sub)))
        }
        "round" => Ok(FormulaVal::Num(
            evaled.first().map(FormulaVal::as_num).unwrap_or(0.0).round(),
        )),
        "floor" => Ok(FormulaVal::Num(
            evaled.first().map(FormulaVal::as_num).unwrap_or(0.0).floor(),
        )),
        "ceil" => Ok(FormulaVal::Num(
            evaled.first().map(FormulaVal::as_num).unwrap_or(0.0).ceil(),
        )),
        "abs" => Ok(FormulaVal::Num(
            evaled.first().map(FormulaVal::as_num).unwrap_or(0.0).abs(),
        )),
        "min" => Ok(FormulaVal::Num(
            evaled
                .iter()
                .map(FormulaVal::as_num)
                .reduce(f64::min)
                .unwrap_or(0.0),
        )),
        "max" => Ok(FormulaVal::Num(
            evaled
                .iter()
                .map(FormulaVal::as_num)
                .reduce(f64::max)
                .unwrap_or(0.0),
        )),
        "now" => Ok(FormulaVal::Str(format_timestamp_date(crate::id::now_ms()))),
        "datebetween" => {
            let a = evaled.first().map(FormulaVal::as_str).unwrap_or_default();
            let b = evaled.get(1).map(FormulaVal::as_str).unwrap_or_default();
            match (parse_iso_date_days(&a), parse_iso_date_days(&b)) {
                (Some(da), Some(db)) => Ok(FormulaVal::Num((da - db) as f64)),
                _ => Ok(FormulaVal::Num(0.0)),
            }
        }
        _ => Err(CoreError::InvalidInput(format!("unknown formula fn: {name}"))),
    }
}

/// 解析并求值 Notion 风格公式
pub fn eval_formula(
    expr_src: &str,
    props: &HashMap<&str, &DbProperty>,
    values: &HashMap<Id, PropertyValue>,
) -> CoreResult<PropertyValue> {
    let tokens = tokenize(expr_src)?;
    if tokens.is_empty() {
        return Ok(PropertyValue::Empty);
    }
    let mut parser = Parser { tokens, pos: 0 };
    let ast = parser.parse_or()?;
    if parser.pos < parser.tokens.len() {
        return Err(CoreError::InvalidInput("trailing tokens in formula".into()));
    }
    Ok(eval_expr(&ast, props, values)?.into_property_value())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::model::{PageKind, PageStyle};

    fn dummy_prop(name: &str, pt: PropertyType, config: PropertyConfig) -> DbProperty {
        DbProperty {
            id: Id::new(),
            database_id: Id::new(),
            name: name.to_string(),
            prop_type: pt,
            config,
            ai_autofill: None,
            position: "a0".to_string(),
            updated_at: 1000,
            hlc: "0".to_string(),
        }
    }

    fn dummy_page(title: &str) -> Page {
        Page {
            id: Id::new(),
            parent_id: None,
            kind: PageKind::Row,
            title: title.to_string(),
            icon: None,
            cover: None,
            style: PageStyle::default(),
            position: "a0".to_string(),
            is_favorite: false,
            trashed_at: None,
            created_at: 1_767_225_600_000, // 2026-01-01
            updated_at: 1_767_312_000_000, // 2026-01-02
            hlc: "0".to_string(),
        }
    }

    #[test]
    fn all_17_property_types_roundtrip_and_format() {
        assert_eq!(PropertyType::ALL.len(), 17);
        for pt in PropertyType::ALL {
            assert_eq!(PropertyType::parse(pt.as_str()), Some(*pt));
            assert!(!pt.icon().is_empty());
            assert!(!pt.display_label().is_empty());
        }
        assert_eq!(format_timestamp_date(0), "1970-01-01");
        assert_eq!(
            parse_iso_date_days("2026-12-26").unwrap()
                - parse_iso_date_days("2026-12-20").unwrap(),
            6
        );
    }

    #[test]
    fn formula_ast_arithmetic_logic_and_builtins() {
        let p_hours = dummy_prop("工时", PropertyType::Number, PropertyConfig::default());
        let p_done = dummy_prop("完成", PropertyType::Checkbox, PropertyConfig::default());
        let p_due = dummy_prop("截止", PropertyType::Date, PropertyConfig::default());
        let props: HashMap<&str, &DbProperty> = [
            ("工时", &p_hours),
            ("完成", &p_done),
            ("截止", &p_due),
        ]
        .into_iter()
        .collect();
        let vals: HashMap<Id, PropertyValue> = [
            (p_hours.id.clone(), PropertyValue::Number { value: 6.0 }),
            (p_done.id.clone(), PropertyValue::Checkbox { value: false }),
            (
                p_due.id.clone(),
                PropertyValue::Date {
                    start: "2026-12-30".into(),
                    end: None,
                },
            ),
        ]
        .into_iter()
        .collect();

        assert_eq!(
            eval_formula(r#"prop("工时") * 2 + 3"#, &props, &vals).unwrap(),
            PropertyValue::Number { value: 15.0 }
        );
        assert_eq!(
            eval_formula(
                r#"if(prop("完成"), "已完成", concat("剩余 ", format(prop("工时")), "h"))"#,
                &props,
                &vals
            )
            .unwrap(),
            PropertyValue::Text {
                value: "剩余 6h".into()
            }
        );
        assert_eq!(
            eval_formula(r#"dateBetween(prop("截止"), "2026-12-26")"#, &props, &vals).unwrap(),
            PropertyValue::Number { value: 4.0 }
        );
    }

    #[test]
    fn query_computes_rollup_formula_filter_sort_and_group() {
        let p_title = dummy_prop("名称", PropertyType::Title, PropertyConfig::default());
        let p_status = dummy_prop(
            "状态",
            PropertyType::Status,
            PropertyConfig {
                options: vec![
                    SelectOption::new("待办", "gray"),
                    SelectOption::new("进行中", "blue"),
                    SelectOption::new("已完成", "green"),
                ],
                ..Default::default()
            },
        );
        let p_rel = dummy_prop("子任务", PropertyType::Relation, PropertyConfig::default());
        let sub_done_prop_id = Id::new();
        let p_rollup = dummy_prop(
            "子任务进度",
            PropertyType::Rollup,
            PropertyConfig {
                rollup_relation_prop_id: Some(p_rel.id.clone()),
                rollup_target_prop_id: Some(sub_done_prop_id.clone()),
                rollup_agg: Some(RollupAgg::PercentChecked),
                ..Default::default()
            },
        );
        let p_formula = dummy_prop(
            "标签",
            PropertyType::Formula,
            PropertyConfig {
                formula_expr: Some(r#"concat(format(round(prop("子任务进度"))), "%")"#.into()),
                ..Default::default()
            },
        );

        let sub1 = DbRow {
            page: dummy_page("子1"),
            values: [(sub_done_prop_id.clone(), PropertyValue::Checkbox { value: true })]
                .into_iter()
                .collect(),
        };
        let sub2 = DbRow {
            page: dummy_page("子2"),
            values: [(sub_done_prop_id, PropertyValue::Checkbox { value: false })]
                .into_iter()
                .collect(),
        };
        let related: HashMap<Id, DbRow> = [
            (sub1.page.id.clone(), sub1.clone()),
            (sub2.page.id.clone(), sub2.clone()),
        ]
        .into_iter()
        .collect();

        let r1 = DbRow {
            page: dummy_page("B 计划"),
            values: [
                (
                    p_status.id.clone(),
                    PropertyValue::Status {
                        value: "进行中".into(),
                    },
                ),
                (
                    p_rel.id.clone(),
                    PropertyValue::Relation {
                        row_ids: vec![sub1.page.id.clone(), sub2.page.id.clone()],
                    },
                ),
            ]
            .into_iter()
            .collect(),
        };
        let r2 = DbRow {
            page: dummy_page("A 计划"),
            values: [(
                p_status.id.clone(),
                PropertyValue::Status {
                    value: "待办".into(),
                },
            )]
            .into_iter()
            .collect(),
        };

        let props = vec![p_title.clone(), p_status.clone(), p_rel, p_rollup, p_formula.clone()];
        let cfg = DbViewConfig {
            sorts: vec![SortRule {
                property_id: p_title.id.clone(),
                direction: SortDirection::Asc,
            }],
            group_by_property_id: Some(p_status.id.clone()),
            ..Default::default()
        };

        let res = execute_database_query(&props, &[r1, r2], &related, &cfg, None);
        assert_eq!(res.rows.len(), 2);
        assert_eq!(res.rows[0].page.title, "A 计划");
        assert_eq!(res.rows[1].page.title, "B 计划");
        assert_eq!(
            res.rows[1].values.get(&p_formula.id),
            Some(&PropertyValue::Text {
                value: "50%".into()
            })
        );
        // 3 个预设泳道都保留
        assert_eq!(res.groups.len(), 3);
        assert_eq!(res.groups[0].rows.len(), 1);
        assert_eq!(res.groups[1].rows.len(), 1);
        assert_eq!(res.groups[2].rows.len(), 0);
    }
}
