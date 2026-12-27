//! Phase 3：Notion 数据库引擎（17 种属性、Filter/Sort/Group、Relation/Rollup、Formula AST、AI Autofill）

mod formula;
mod query;

pub use formula::{FormulaAst, eval_formula, eval_formula_ast, parse_formula};
pub use query::execute_database_query;

use crate::id::Id;
use crate::model::Page;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::HashMap;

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

/// 解析并严格校验 `YYYY-MM-DD`：拒绝 `2026-02-31` 这类不存在的日期
fn parse_ymd_checked(raw: &str) -> Option<(i32, u32, u32)> {
    let prefix = raw.trim().get(..10)?;
    let mut parts = prefix.split('-');
    let y: i32 = parts.next()?.parse().ok()?;
    let m: u32 = parts.next()?.parse().ok()?;
    let d: u32 = parts.next()?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // 往返校验：非法日期会被 days_from_civil 静默顺延到下月，必须拒绝
    let days = days_from_civil(i64::from(y), m, d);
    if civil_from_days(days) != (i64::from(y), m, d) {
        return None;
    }
    Some((y, m, d))
}

/// 解析 `YYYY-MM-DD` 为自 Unix 纪元起的天数
pub fn parse_iso_date_days(raw: &str) -> Option<i64> {
    let (y, m, d) = parse_ymd_checked(raw)?;
    Some(days_from_civil(i64::from(y), m, d))
}

/// 解析 `YYYY-MM-DD` 为 `(year, month, day)`
pub fn parse_iso_ymd(raw: &str) -> Option<(i32, u32, u32)> {
    parse_ymd_checked(raw)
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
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

    #[test]
    fn rollup_targeting_formula_property_is_explicitly_rejected() {
        let p_rel = dummy_prop("子项", PropertyType::Relation, PropertyConfig::default());
        let p_target_formula = dummy_prop("子公式", PropertyType::Formula, PropertyConfig::default());
        let p_rollup = dummy_prop(
            "汇总",
            PropertyType::Rollup,
            PropertyConfig {
                rollup_relation_prop_id: Some(p_rel.id.clone()),
                rollup_target_prop_id: Some(p_target_formula.id.clone()),
                rollup_agg: Some(RollupAgg::Sum),
                ..Default::default()
            },
        );
        let sub = DbRow {
            page: dummy_page("子行"),
            values: [(p_target_formula.id.clone(), PropertyValue::Number { value: 9.0 })]
                .into_iter()
                .collect(),
        };
        let related: HashMap<Id, DbRow> = [(sub.page.id.clone(), sub.clone())].into_iter().collect();
        let row = DbRow {
            page: dummy_page("主行"),
            values: [(
                p_rel.id.clone(),
                PropertyValue::Relation {
                    row_ids: vec![sub.page.id.clone()],
                },
            )]
            .into_iter()
            .collect(),
        };
        let props = vec![p_rel, p_target_formula, p_rollup.clone()];
        let res = execute_database_query(
            &props,
            &[row],
            &related,
            &DbViewConfig::default(),
            None,
        );
        assert_eq!(
            res.rows[0].values.get(&p_rollup.id),
            Some(&PropertyValue::Text {
                value: "#ERR: rollup target cannot be a computed property".into()
            })
        );
    }

    #[test]
    fn iso_dates_reject_impossible_calendar_days() {
        assert!(parse_iso_ymd("2026-02-31").is_none());
        assert!(parse_iso_ymd("2026-04-31").is_none());
        assert!(parse_iso_ymd("2025-02-29").is_none());
        assert!(parse_iso_date_days("2026-02-31").is_none());
        assert_eq!(parse_iso_ymd("2024-02-29"), Some((2024, 2, 29)));
        assert_eq!(parse_iso_ymd("2026-12-26"), Some((2026, 12, 26)));
        assert!(parse_iso_date_days("2024-02-29").is_some());
    }

    #[test]
    fn formula_dependencies_topo_sort_and_cycles_are_reported() {
        let p_x = dummy_prop("原始", PropertyType::Number, PropertyConfig::default());
        let p_b = dummy_prop(
            "B",
            PropertyType::Formula,
            PropertyConfig {
                formula_expr: Some(r#"prop("原始") + 1"#.into()),
                ..Default::default()
            },
        );
        let p_a = dummy_prop(
            "A",
            PropertyType::Formula,
            PropertyConfig {
                formula_expr: Some(r#"prop("B") * 2"#.into()),
                ..Default::default()
            },
        );
        let p_clear = dummy_prop(
            "清空",
            PropertyType::Formula,
            PropertyConfig {
                formula_expr: None,
                ..Default::default()
            },
        );

        let row = DbRow {
            page: dummy_page("行"),
            values: [
                (p_x.id.clone(), PropertyValue::Number { value: 4.0 }),
                // 模拟残留原始值：公式属性必须重算/清空而非沿用
                (p_a.id.clone(), PropertyValue::Number { value: 999.0 }),
                (p_clear.id.clone(), PropertyValue::Number { value: 123.0 }),
            ]
            .into_iter()
            .collect(),
        };
        // A 声明在 B 之前，仍应按依赖先算 B 再算 A
        let props = vec![p_a.clone(), p_b.clone(), p_x.clone(), p_clear.clone()];
        let res = execute_database_query(&props, &[row], &HashMap::new(), &DbViewConfig::default(), None);
        assert_eq!(
            res.rows[0].values.get(&p_b.id),
            Some(&PropertyValue::Number { value: 5.0 })
        );
        assert_eq!(
            res.rows[0].values.get(&p_a.id),
            Some(&PropertyValue::Number { value: 10.0 })
        );
        assert!(!res.rows[0].values.contains_key(&p_clear.id));

        // 循环引用必须显式报错而非静默读到旧值
        let p_cycle1 = dummy_prop(
            "C1",
            PropertyType::Formula,
            PropertyConfig {
                formula_expr: Some(r#"prop("C2") + 1"#.into()),
                ..Default::default()
            },
        );
        let p_cycle2 = dummy_prop(
            "C2",
            PropertyType::Formula,
            PropertyConfig {
                formula_expr: Some(r#"prop("C1") + 1"#.into()),
                ..Default::default()
            },
        );
        let res_cycle = execute_database_query(
            &[p_cycle1.clone(), p_cycle2.clone()],
            &[DbRow {
                page: dummy_page("环"),
                values: HashMap::new(),
            }],
            &HashMap::new(),
            &DbViewConfig::default(),
            None,
        );
        for pid in [&p_cycle1.id, &p_cycle2.id] {
            match res_cycle.rows[0].values.get(pid) {
                Some(PropertyValue::Text { value }) => {
                    assert!(value.contains("cycle"), "unexpected cycle error: {value}")
                }
                other => panic!("expected cycle error text, got {other:?}"),
            }
        }
    }

    #[test]
    fn numeric_and_checkbox_filters_sort_and_group_fallback() {
        let p_num = dummy_prop("数值", PropertyType::Number, PropertyConfig::default());
        let p_check = dummy_prop("完成", PropertyType::Checkbox, PropertyConfig::default());
        let rows = vec![
            DbRow {
                page: dummy_page("空值行"),
                values: HashMap::new(),
            },
            DbRow {
                page: dummy_page("值行"),
                values: [
                    (p_num.id.clone(), PropertyValue::Number { value: 3.5 }),
                    (p_check.id.clone(), PropertyValue::Checkbox { value: true }),
                ]
                .into_iter()
                .collect(),
            },
        ];

        let filter_num = DbViewConfig {
            filter: FilterGroup {
                combinator: FilterCombinator::And,
                rules: vec![FilterRule {
                    property_id: p_num.id.clone(),
                    op: FilterOp::Equals,
                    value: "3.5".into(),
                }],
            },
            ..Default::default()
        };
        let res = execute_database_query(&[p_num.clone(), p_check.clone()], &rows, &HashMap::new(), &filter_num, None);
        assert_eq!(res.rows.len(), 1);
        assert_eq!(res.rows[0].page.title, "值行");

        let filter_check = DbViewConfig {
            filter: FilterGroup {
                combinator: FilterCombinator::And,
                rules: vec![FilterRule {
                    property_id: p_check.id.clone(),
                    op: FilterOp::Equals,
                    value: "true".into(),
                }],
            },
            ..Default::default()
        };
        let res = execute_database_query(&[p_num.clone(), p_check.clone()], &rows, &HashMap::new(), &filter_check, None);
        assert_eq!(res.rows.len(), 1);
        assert_eq!(res.rows[0].page.title, "值行");

        // 降序排序空值仍沉底
        let sort_desc = DbViewConfig {
            sorts: vec![SortRule {
                property_id: p_num.id.clone(),
                direction: SortDirection::Desc,
            }],
            ..Default::default()
        };
        let res = execute_database_query(&[p_num.clone(), p_check.clone()], &rows, &HashMap::new(), &sort_desc, None);
        assert_eq!(res.rows[0].page.title, "值行");
        assert_eq!(res.rows[1].page.title, "空值行");

        // 显式指定不存在的分组属性：保持单一「全部」分组，不再静默回退
        let missing_group = DbViewConfig {
            group_by_property_id: Some(Id::from_raw("missing-group-prop")),
            ..Default::default()
        };
        let p_select = dummy_prop(
            "状态下拉",
            PropertyType::Select,
            PropertyConfig {
                options: vec![SelectOption::new("A", "blue")],
                ..Default::default()
            },
        );
        let res = execute_database_query(
            &[p_select, p_num, p_check],
            &rows,
            &HashMap::new(),
            &missing_group,
            None,
        );
        assert_eq!(res.groups.len(), 1);
        assert_eq!(res.groups[0].key, "全部");
    }
}
