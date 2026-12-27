//! Phase 4：5 套开箱即用的个人高质量 Notion 模板（页面 + 预配置数据库 + 示例数据）

use crate::database::{
    AiAutofillConfig, DbProperty, DbView, DbViewConfig, DbViewType, PropertyConfig, PropertyType,
    PropertyValue, SelectOption,
};
use crate::error::{CoreError, CoreResult};
use crate::id::{Id, now_ms};
use crate::model::{BlockKind, Page, PageKind, PageStyle, RichText};
use crate::repo::{CreatePageInput, Store};

#[derive(Clone, Copy, Debug)]
pub struct BuiltinTemplate {
    pub id: &'static str,
    pub icon: &'static str,
    pub title: &'static str,
    pub category: &'static str,
    pub desc: &'static str,
    pub is_database: bool,
}

pub const BUILTIN_TEMPLATES: &[BuiltinTemplate] = &[
    BuiltinTemplate {
        id: "projects_tasks",
        icon: "🗂️",
        title: "任务与项目看板",
        category: "效率执行",
        desc: "含状态看板、排期日历、工时公式与 AI 摘要列",
        is_database: true,
    },
    BuiltinTemplate {
        id: "reading_library",
        icon: "📚",
        title: "个人阅读与书影库",
        category: "知识输入",
        desc: "画廊卡片 + 分类评分 + 阅读状态追踪",
        is_database: true,
    },
    BuiltinTemplate {
        id: "weekly_review",
        icon: "🗓️",
        title: "周计划与每日复盘",
        category: "个人复盘",
        desc: "三目标聚焦、每日行动清单与周末回顾结构",
        is_database: false,
    },
    BuiltinTemplate {
        id: "meeting_notes",
        icon: "🎙️",
        title: "会议纪要与行动项",
        category: "沟通协作",
        desc: "按日期归档会议、决策结论与 AI 行动提取",
        is_database: true,
    },
    BuiltinTemplate {
        id: "zettelkasten_kb",
        icon: "🧠",
        title: "知识卡片与灵感库",
        category: "第二大脑",
        desc: "多标签卡片盒、来源链接与 AI 一句话提炼",
        is_database: true,
    },
];

pub fn instantiate_template(
    store: &dyn Store,
    template_id: &str,
    parent_id: Option<Id>,
) -> CoreResult<Page> {
    match template_id {
        "projects_tasks" => build_projects_tasks(store, parent_id),
        "reading_library" => build_reading_library(store, parent_id),
        "weekly_review" => build_weekly_review(store, parent_id),
        "meeting_notes" => build_meeting_notes(store, parent_id),
        "zettelkasten_kb" => build_zettelkasten_kb(store, parent_id),
        other => Err(CoreError::InvalidInput(format!(
            "unknown template id: {other}"
        ))),
    }
}

fn add_prop(
    store: &dyn Store,
    db_id: &Id,
    name: &str,
    prop_type: PropertyType,
    config: PropertyConfig,
    ai_autofill: Option<AiAutofillConfig>,
    pos: &str,
) -> CoreResult<DbProperty> {
    store.upsert_db_property(&DbProperty {
        id: Id::new(),
        database_id: db_id.clone(),
        name: name.to_string(),
        prop_type,
        config,
        ai_autofill,
        position: pos.to_string(),
        updated_at: now_ms(),
        hlc: String::new(),
    })
}

fn seed_5_views(
    store: &dyn Store,
    db_id: &Id,
    group_prop: Option<Id>,
    date_prop: Option<Id>,
    default_first: DbViewType,
) -> CoreResult<()> {
    let mut specs = vec![
        ("表格视图", DbViewType::Table, DbViewConfig::default()),
        (
            "看板视图",
            DbViewType::Board,
            DbViewConfig {
                group_by_property_id: group_prop,
                ..Default::default()
            },
        ),
        (
            "日历视图",
            DbViewType::Calendar,
            DbViewConfig {
                date_property_id: date_prop,
                ..Default::default()
            },
        ),
        ("列表视图", DbViewType::List, DbViewConfig::default()),
        ("画廊视图", DbViewType::Gallery, DbViewConfig::default()),
    ];
    if let Some(pos) = specs.iter().position(|(_, vt, _)| *vt == default_first) {
        let first = specs.remove(pos);
        specs.insert(0, first);
    }
    for (idx, (name, vt, cfg)) in specs.into_iter().enumerate() {
        store.upsert_db_view(&DbView {
            id: Id::new(),
            database_id: db_id.clone(),
            name: name.to_string(),
            view_type: vt,
            config: cfg,
            position: format!("a{idx}"),
            updated_at: now_ms(),
            hlc: String::new(),
        })?;
    }
    Ok(())
}

fn build_projects_tasks(store: &dyn Store, parent_id: Option<Id>) -> CoreResult<Page> {
    let db = store.create_page(CreatePageInput {
        parent_id,
        kind: PageKind::Database,
        title: "任务与项目看板".to_string(),
        icon: Some("🗂️".to_string()),
        cover: None,
        style: PageStyle {
            full_width: true,
            ..Default::default()
        },
        after_id: None,
    })?;
    let _p_title = add_prop(
        store,
        &db.id,
        "任务名称",
        PropertyType::Title,
        PropertyConfig::default(),
        None,
        "a0",
    )?;
    let p_status = add_prop(
        store,
        &db.id,
        "状态",
        PropertyType::Status,
        PropertyConfig {
            options: vec![
                SelectOption::new("收件箱", "gray"),
                SelectOption::new("进行中", "blue"),
                SelectOption::new("待验收", "purple"),
                SelectOption::new("已完成", "green"),
            ],
            ..Default::default()
        },
        None,
        "a1",
    )?;
    let p_prio = add_prop(
        store,
        &db.id,
        "优先级",
        PropertyType::Select,
        PropertyConfig {
            options: vec![
                SelectOption::new("P0 紧急", "red"),
                SelectOption::new("P1 重要", "orange"),
                SelectOption::new("P2 常规", "blue"),
            ],
            ..Default::default()
        },
        None,
        "a2",
    )?;
    let p_hours = add_prop(
        store,
        &db.id,
        "预估工时",
        PropertyType::Number,
        PropertyConfig::default(),
        None,
        "a3",
    )?;
    let p_due = add_prop(
        store,
        &db.id,
        "截止日期",
        PropertyType::Date,
        PropertyConfig::default(),
        None,
        "a4",
    )?;
    let _p_formula = add_prop(
        store,
        &db.id,
        "工作量评估",
        PropertyType::Formula,
        PropertyConfig {
            formula_expr: Some(
                r#"if(prop("预估工时") >= 4, "深度专注", concat(format(prop("预估工时")), "h 轻量"))"#
                    .to_string(),
            ),
            ..Default::default()
        },
        None,
        "a5",
    )?;
    let p_ai = add_prop(
        store,
        &db.id,
        "AI 行动建议",
        PropertyType::Text,
        PropertyConfig::default(),
        Some(AiAutofillConfig {
            prompt: "用一句话给出这项任务最优先的第一步执行动作".to_string(),
            auto_on_new_row: false,
        }),
        "a6",
    )?;

    seed_5_views(
        store,
        &db.id,
        Some(p_status.id.clone()),
        Some(p_due.id.clone()),
        DbViewType::Board,
    )?;

    let samples = [
        (
            "完成季度核心目标拆解",
            "进行中",
            "P0 紧急",
            4.0,
            "2026-12-27",
            "先对齐 3 条可量化结果，再拆出本周关键交付。",
        ),
        (
            "整理技术架构复盘文档",
            "待验收",
            "P1 重要",
            2.0,
            "2026-12-28",
            "补充压测数据与回滚预案后发起评审。",
        ),
        (
            "升级本机离线模型与知识索引",
            "已完成",
            "P1 重要",
            3.0,
            "2026-12-25",
            "已完成本地大模型接入与 FTS5 混合检索验证。",
        ),
        (
            "规划新年阅读书单与主题",
            "收件箱",
            "P2 常规",
            1.5,
            "2026-12-30",
            "",
        ),
    ];
    for (title, st, prio, hrs, due, ai) in samples {
        let mut vals = vec![
            (
                p_status.id.clone(),
                PropertyValue::Status {
                    value: st.to_string(),
                },
            ),
            (
                p_prio.id.clone(),
                PropertyValue::Select {
                    value: prio.to_string(),
                },
            ),
            (p_hours.id.clone(), PropertyValue::Number { value: hrs }),
            (
                p_due.id.clone(),
                PropertyValue::Date {
                    start: due.to_string(),
                    end: None,
                },
            ),
        ];
        if !ai.is_empty() {
            vals.push((
                p_ai.id.clone(),
                PropertyValue::Text {
                    value: ai.to_string(),
                },
            ));
        }
        let row = store.create_db_row(&db.id, title.to_string(), &vals)?;
        store.create_block(
            &row.page.id,
            None,
            None,
            BlockKind::Paragraph,
            RichText::from_plain("点击右侧或下方直接记录任务详情、参考链接与进展复盘。"),
        )?;
    }
    Ok(db)
}

fn build_reading_library(store: &dyn Store, parent_id: Option<Id>) -> CoreResult<Page> {
    let db = store.create_page(CreatePageInput {
        parent_id,
        kind: PageKind::Database,
        title: "个人阅读与书影库".to_string(),
        icon: Some("📚".to_string()),
        cover: None,
        style: PageStyle {
            full_width: true,
            ..Default::default()
        },
        after_id: None,
    })?;
    let _ = add_prop(
        store,
        &db.id,
        "书名 / 作品",
        PropertyType::Title,
        PropertyConfig::default(),
        None,
        "a0",
    )?;
    let p_status = add_prop(
        store,
        &db.id,
        "阅读状态",
        PropertyType::Status,
        PropertyConfig {
            options: vec![
                SelectOption::new("想读", "gray"),
                SelectOption::new("在读", "blue"),
                SelectOption::new("已读完", "green"),
            ],
            ..Default::default()
        },
        None,
        "a1",
    )?;
    let p_cat = add_prop(
        store,
        &db.id,
        "分类",
        PropertyType::Select,
        PropertyConfig {
            options: vec![
                SelectOption::new("系统设计", "purple"),
                SelectOption::new("商业思考", "orange"),
                SelectOption::new("人文历史", "yellow"),
            ],
            ..Default::default()
        },
        None,
        "a2",
    )?;
    let p_score = add_prop(
        store,
        &db.id,
        "评分",
        PropertyType::Number,
        PropertyConfig::default(),
        None,
        "a3",
    )?;
    let p_ai = add_prop(
        store,
        &db.id,
        "AI 核心收获",
        PropertyType::Text,
        PropertyConfig::default(),
        Some(AiAutofillConfig {
            prompt: "提炼这本书最值得长期记住的一条启发".to_string(),
            auto_on_new_row: false,
        }),
        "a4",
    )?;
    let p_date = add_prop(
        store,
        &db.id,
        "读完日期",
        PropertyType::Date,
        PropertyConfig::default(),
        None,
        "a5",
    )?;

    seed_5_views(
        store,
        &db.id,
        Some(p_status.id.clone()),
        Some(p_date.id.clone()),
        DbViewType::Gallery,
    )?;

    let books = [
        (
            "Designing Data-Intensive Applications",
            "已读完",
            "系统设计",
            9.6,
            "2026-12-20",
            "以日志和不可变事件流思考复制、分区与最终一致性。",
        ),
        (
            "The Elements of Typographic Style",
            "在读",
            "人文历史",
            9.2,
            "2026-12-26",
            "留白、字阶与行高节奏决定数字阅读的呼吸感。",
        ),
        (
            "Thinking in Systems",
            "想读",
            "商业思考",
            9.0,
            "2026-12-30",
            "理解存量、流量与反馈回路，找到高杠杆干预点。",
        ),
    ];
    for (title, st, cat, score, due, note) in books {
        store.create_db_row(
            &db.id,
            title.to_string(),
            &[
                (
                    p_status.id.clone(),
                    PropertyValue::Status {
                        value: st.to_string(),
                    },
                ),
                (
                    p_cat.id.clone(),
                    PropertyValue::Select {
                        value: cat.to_string(),
                    },
                ),
                (p_score.id.clone(), PropertyValue::Number { value: score }),
                (
                    p_date.id.clone(),
                    PropertyValue::Date {
                        start: due.to_string(),
                        end: None,
                    },
                ),
                (
                    p_ai.id.clone(),
                    PropertyValue::Text {
                        value: note.to_string(),
                    },
                ),
            ],
        )?;
    }
    Ok(db)
}

fn build_weekly_review(store: &dyn Store, parent_id: Option<Id>) -> CoreResult<Page> {
    let page = store.create_page(CreatePageInput {
        parent_id,
        kind: PageKind::Page,
        title: "周计划与每日复盘".to_string(),
        icon: Some("🗓️".to_string()),
        cover: None,
        style: PageStyle::default(),
        after_id: None,
    })?;
    let mut last: Option<Id> = None;
    let items: &[(BlockKind, &str)] = &[
        (
            BlockKind::Callout {
                icon: "🎯".to_string(),
                color: "purple".to_string(),
            },
            "本周北极星：只做 3 件真正推进长期复利的事，拒绝伪忙碌。",
        ),
        (BlockKind::Heading { level: 2 }, "本周三大核心成果"),
        (
            BlockKind::Todo { checked: false },
            "成果 1：交付核心里程碑并完成端到端自测",
        ),
        (
            BlockKind::Todo { checked: false },
            "成果 2：清理收件箱并把关键思考沉淀为知识卡片",
        ),
        (
            BlockKind::Todo { checked: false },
            "成果 3：保持连续 5 天高质量深度专注时段",
        ),
        (BlockKind::Heading { level: 2 }, "每日复盘记录"),
        (
            BlockKind::Toggle { collapsed: false },
            "周一 / 周二：关键推进与卡点",
        ),
        (
            BlockKind::Toggle { collapsed: false },
            "周三 / 周四：中期纠偏与优先级重排",
        ),
        (
            BlockKind::Toggle { collapsed: false },
            "周五 / 周末：交付总结与下周预热",
        ),
        (BlockKind::Divider, ""),
        (
            BlockKind::Quote,
            "慢就是稳，稳就是快；每周复盘一次，胜过盲跑十周。",
        ),
    ];
    for (kind, text) in items {
        let b = store.create_block(
            &page.id,
            None,
            last.as_ref(),
            kind.clone(),
            RichText::from_plain(*text),
        )?;
        last = Some(b.id);
    }
    Ok(page)
}

fn build_meeting_notes(store: &dyn Store, parent_id: Option<Id>) -> CoreResult<Page> {
    let db = store.create_page(CreatePageInput {
        parent_id,
        kind: PageKind::Database,
        title: "会议纪要与行动项".to_string(),
        icon: Some("🎙️".to_string()),
        cover: None,
        style: PageStyle {
            full_width: true,
            ..Default::default()
        },
        after_id: None,
    })?;
    let _ = add_prop(
        store,
        &db.id,
        "会议主题",
        PropertyType::Title,
        PropertyConfig::default(),
        None,
        "a0",
    )?;
    let p_date = add_prop(
        store,
        &db.id,
        "日期",
        PropertyType::Date,
        PropertyConfig::default(),
        None,
        "a1",
    )?;
    let p_type = add_prop(
        store,
        &db.id,
        "会议类型",
        PropertyType::Select,
        PropertyConfig {
            options: vec![
                SelectOption::new("周会同步", "blue"),
                SelectOption::new("架构评审", "purple"),
                SelectOption::new("复盘会", "green"),
            ],
            ..Default::default()
        },
        None,
        "a2",
    )?;
    let p_synced = add_prop(
        store,
        &db.id,
        "行动项已分配",
        PropertyType::Checkbox,
        PropertyConfig::default(),
        None,
        "a3",
    )?;
    let p_ai = add_prop(
        store,
        &db.id,
        "AI 决议摘要",
        PropertyType::Text,
        PropertyConfig::default(),
        Some(AiAutofillConfig {
            prompt: "提炼本次会议的核心决议与负责人".to_string(),
            auto_on_new_row: false,
        }),
        "a4",
    )?;

    seed_5_views(
        store,
        &db.id,
        Some(p_type.id.clone()),
        Some(p_date.id.clone()),
        DbViewType::Table,
    )?;

    let r1 = store.create_db_row(
        &db.id,
        "Runotion 全端发布评审".to_string(),
        &[
            (
                p_date.id.clone(),
                PropertyValue::Date {
                    start: "2026-12-26".into(),
                    end: None,
                },
            ),
            (
                p_type.id.clone(),
                PropertyValue::Select {
                    value: "架构评审".into(),
                },
            ),
            (
                p_synced.id.clone(),
                PropertyValue::Checkbox { value: true },
            ),
            (
                p_ai.id.clone(),
                PropertyValue::Text {
                    value: "确认纯 Rust 全端架构与 Tailscale 同步方案。".into(),
                },
            ),
        ],
    )?;
    store.create_block(
        &r1.page.id,
        None,
        None,
        BlockKind::Todo { checked: false },
        RichText::from_plain("完成 Linux 桌面与 iOS 真机同步回归验证"),
    )?;

    store.create_db_row(
        &db.id,
        "下周迭代启动会".to_string(),
        &[
            (
                p_date.id,
                PropertyValue::Date {
                    start: "2026-12-29".into(),
                    end: None,
                },
            ),
            (
                p_type.id,
                PropertyValue::Select {
                    value: "周会同步".into(),
                },
            ),
            (p_synced.id, PropertyValue::Checkbox { value: false }),
        ],
    )?;
    Ok(db)
}

fn build_zettelkasten_kb(store: &dyn Store, parent_id: Option<Id>) -> CoreResult<Page> {
    let db = store.create_page(CreatePageInput {
        parent_id,
        kind: PageKind::Database,
        title: "知识卡片与灵感库".to_string(),
        icon: Some("🧠".to_string()),
        cover: None,
        style: PageStyle {
            full_width: true,
            ..Default::default()
        },
        after_id: None,
    })?;
    let _ = add_prop(
        store,
        &db.id,
        "卡片标题",
        PropertyType::Title,
        PropertyConfig::default(),
        None,
        "a0",
    )?;
    let p_tags = add_prop(
        store,
        &db.id,
        "主题标签",
        PropertyType::MultiSelect,
        PropertyConfig {
            options: vec![
                SelectOption::new("Local-First", "purple"),
                SelectOption::new("Rust", "orange"),
                SelectOption::new("AI Agent", "blue"),
                SelectOption::new("设计系统", "pink"),
            ],
            ..Default::default()
        },
        None,
        "a1",
    )?;
    let p_url = add_prop(
        store,
        &db.id,
        "参考来源",
        PropertyType::Url,
        PropertyConfig::default(),
        None,
        "a2",
    )?;
    let p_ai = add_prop(
        store,
        &db.id,
        "AI 一句话提炼",
        PropertyType::Text,
        PropertyConfig::default(),
        Some(AiAutofillConfig {
            prompt: "用不超过 30 字提炼这张卡片的核心洞见".to_string(),
            auto_on_new_row: false,
        }),
        "a3",
    )?;
    let p_status = add_prop(
        store,
        &db.id,
        "整理状态",
        PropertyType::Status,
        PropertyConfig {
            options: vec![
                SelectOption::new("待整理", "gray"),
                SelectOption::new("已归档", "green"),
            ],
            ..Default::default()
        },
        None,
        "a4",
    )?;
    let p_date = add_prop(
        store,
        &db.id,
        "复习日期",
        PropertyType::Date,
        PropertyConfig::default(),
        None,
        "a5",
    )?;

    seed_5_views(
        store,
        &db.id,
        Some(p_status.id.clone()),
        Some(p_date.id.clone()),
        DbViewType::List,
    )?;

    let cards = [
        (
            "HLC 混合逻辑时钟实现无锁多端合并",
            vec!["Local-First", "Rust"],
            "https://cse.buffalo.edu/tech-reports/2014-04.pdf",
            "已归档",
            "2026-12-22",
            "结合物理时间与逻辑计数器，保证离线事件全序收敛。",
        ),
        (
            "AG-UI 协议让流式 Agent 与 UI 状态解耦",
            vec!["AI Agent", "Rust"],
            "https://docs.ag-ui.com",
            "待整理",
            "2026-12-26",
            "统一文本流、工具调用轨迹与原子撤销事件契约。",
        ),
        (
            "极简纸白界面降低认知噪音",
            vec!["设计系统"],
            "https://www.notion.so",
            "待整理",
            "2026-12-30",
            "克制边框与层级，让内容与思考本身成为视觉绝对主角。",
        ),
    ];
    for (title, tags, url, status, due, summary) in cards {
        store.create_db_row(
            &db.id,
            title.to_string(),
            &[
                (
                    p_tags.id.clone(),
                    PropertyValue::MultiSelect {
                        values: tags.into_iter().map(str::to_string).collect(),
                    },
                ),
                (
                    p_url.id.clone(),
                    PropertyValue::Url {
                        value: url.to_string(),
                    },
                ),
                (
                    p_status.id.clone(),
                    PropertyValue::Status {
                        value: status.to_string(),
                    },
                ),
                (
                    p_date.id.clone(),
                    PropertyValue::Date {
                        start: due.to_string(),
                        end: None,
                    },
                ),
                (
                    p_ai.id.clone(),
                    PropertyValue::Text {
                        value: summary.to_string(),
                    },
                ),
            ],
        )?;
    }
    Ok(db)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::repo::SqliteStore;

    #[test]
    fn all_5_templates_instantiate_cleanly() {
        let store = SqliteStore::open_in_memory("tpl-test").unwrap();
        assert_eq!(BUILTIN_TEMPLATES.len(), 5);
        for tpl in BUILTIN_TEMPLATES {
            let page = instantiate_template(&store, tpl.id, None).unwrap();
            assert_eq!(page.title, tpl.title);
            if tpl.is_database {
                assert_eq!(page.kind, PageKind::Database);
                assert_eq!(store.list_db_views(&page.id).unwrap().len(), 5);
                assert!(!store.list_db_rows(&page.id).unwrap().is_empty());
            } else {
                assert_eq!(page.kind, PageKind::Page);
                assert!(!store.list_blocks(&page.id).unwrap().is_empty());
            }
        }
    }
}
