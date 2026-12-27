//! SQLite 数据库引擎（属性 / 视图 / 行 / 单元格值 / 查询）持久化实现

use super::database_read::{fetch_db_row_by_id_conn, list_db_properties_conn, list_db_rows_conn};
use super::insert_sync_op;
use crate::database::{
    AiAutofillConfig, DatabaseQueryResult, DbProperty, DbRow, DbView, DbViewConfig, DbViewType,
    PropertyConfig, PropertyType, PropertyValue, SelectOption, execute_database_query,
};
use crate::error::{CoreError, CoreResult};
use crate::id::{Id, now_ms, position};
use crate::model::{Page, PageKind, PageStyle, SyncOpKind};
use crate::repo::{CreatePageInput, SqliteStore};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::{HashMap, HashSet};

impl SqliteStore {
    pub(super) fn create_default_database_impl(
        &self,
        parent_id: Option<Id>,
        title: String,
        icon: Option<String>,
    ) -> CoreResult<Page> {
        let conn = self.lock_conn()?;
        // 页面 + 属性 + 视图 + 示例行全部在一个事务内完成，失败不留半初始化数据库
        let tx = conn.unchecked_transaction()?;
        let db = self.create_page_conn(
            &tx,
            CreatePageInput {
                parent_id,
                kind: PageKind::Database,
                title,
                icon: icon.or_else(|| Some("🗂️".to_string())),
                cover: None,
                style: PageStyle {
                    full_width: true,
                    ..Default::default()
                },
                after_id: None,
            },
        )?;

        let ts = now_ms();
        let _p_title = self.upsert_db_property_conn(
            &tx,
            &DbProperty {
                id: Id::new(),
                database_id: db.id.clone(),
                name: "名称".to_string(),
                prop_type: PropertyType::Title,
                config: PropertyConfig::default(),
                ai_autofill: None,
                position: "a0".to_string(),
                updated_at: ts,
                hlc: self.next_hlc()?,
            },
        )?;
        let p_status = self.upsert_db_property_conn(
            &tx,
            &DbProperty {
                id: Id::new(),
                database_id: db.id.clone(),
                name: "状态".to_string(),
                prop_type: PropertyType::Status,
                config: PropertyConfig {
                    options: vec![
                        SelectOption::new("未开始", "gray"),
                        SelectOption::new("进行中", "blue"),
                        SelectOption::new("已完成", "green"),
                    ],
                    ..Default::default()
                },
                ai_autofill: None,
                position: "a1".to_string(),
                updated_at: ts,
                hlc: self.next_hlc()?,
            },
        )?;
        let p_priority = self.upsert_db_property_conn(
            &tx,
            &DbProperty {
                id: Id::new(),
                database_id: db.id.clone(),
                name: "优先级".to_string(),
                prop_type: PropertyType::Select,
                config: PropertyConfig {
                    options: vec![
                        SelectOption::new("P0 高", "red"),
                        SelectOption::new("P1 中", "yellow"),
                        SelectOption::new("P2 低", "blue"),
                    ],
                    ..Default::default()
                },
                ai_autofill: None,
                position: "a2".to_string(),
                updated_at: ts,
                hlc: self.next_hlc()?,
            },
        )?;
        let p_date = self.upsert_db_property_conn(
            &tx,
            &DbProperty {
                id: Id::new(),
                database_id: db.id.clone(),
                name: "截止日期".to_string(),
                prop_type: PropertyType::Date,
                config: PropertyConfig::default(),
                ai_autofill: None,
                position: "a3".to_string(),
                updated_at: ts,
                hlc: self.next_hlc()?,
            },
        )?;
        let p_ai = self.upsert_db_property_conn(
            &tx,
            &DbProperty {
                id: Id::new(),
                database_id: db.id.clone(),
                name: "AI 摘要".to_string(),
                prop_type: PropertyType::Text,
                config: PropertyConfig::default(),
                ai_autofill: Some(AiAutofillConfig {
                    prompt: "用一句话总结该条目的核心目标与下一步行动".to_string(),
                    auto_on_new_row: false,
                }),
                position: "a4".to_string(),
                updated_at: ts,
                hlc: self.next_hlc()?,
            },
        )?;

        // 预置 5 视图（Table / Board / Calendar / List / Gallery）
        let views = [
            (
                "全部表格",
                DbViewType::Table,
                DbViewConfig::default(),
                "a0",
            ),
            (
                "状态看板",
                DbViewType::Board,
                DbViewConfig {
                    group_by_property_id: Some(p_status.id.clone()),
                    ..Default::default()
                },
                "a1",
            ),
            (
                "排期日历",
                DbViewType::Calendar,
                DbViewConfig {
                    date_property_id: Some(p_date.id.clone()),
                    ..Default::default()
                },
                "a2",
            ),
            (
                "精简列表",
                DbViewType::List,
                DbViewConfig::default(),
                "a3",
            ),
            (
                "卡片画廊",
                DbViewType::Gallery,
                DbViewConfig::default(),
                "a4",
            ),
        ];
        for (name, vt, cfg, pos) in views {
            self.upsert_db_view_conn(
                &tx,
                &DbView {
                    id: Id::new(),
                    database_id: db.id.clone(),
                    name: name.to_string(),
                    view_type: vt,
                    config: cfg,
                    position: pos.to_string(),
                    updated_at: ts,
                    hlc: self.next_hlc()?,
                },
            )?;
        }

        // 写入 3 条示范行，开箱即见 Notion 质感
        let sample_rows: Vec<(String, Vec<(Id, PropertyValue)>)> = vec![
            (
                "搭建本地优先知识库".to_string(),
                vec![
                    (
                        p_status.id.clone(),
                        PropertyValue::Status {
                            value: "已完成".into(),
                        },
                    ),
                    (
                        p_priority.id.clone(),
                        PropertyValue::Select {
                            value: "P0 高".into(),
                        },
                    ),
                    (
                        p_date.id.clone(),
                        PropertyValue::Date {
                            start: "2026-12-24".into(),
                            end: None,
                        },
                    ),
                    (
                        p_ai.id.clone(),
                        PropertyValue::Text {
                            value: "完成 SQLite WAL/FTS5 存储与双主题逐块编辑器。".into(),
                        },
                    ),
                ],
            ),
            (
                "打通多视图数据库与 AI 自动填充".to_string(),
                vec![
                    (
                        p_status.id.clone(),
                        PropertyValue::Status {
                            value: "进行中".into(),
                        },
                    ),
                    (
                        p_priority.id.clone(),
                        PropertyValue::Select {
                            value: "P0 高".into(),
                        },
                    ),
                    (
                        p_date.id.clone(),
                        PropertyValue::Date {
                            start: "2026-12-26".into(),
                            end: None,
                        },
                    ),
                    (
                        p_ai.id.clone(),
                        PropertyValue::Text {
                            value: "支持表格/看板/日历/列表/画廊与 Side Peek。".into(),
                        },
                    ),
                ],
            ),
            (
                "配置 Tailscale 多端实时同步".to_string(),
                vec![
                    (
                        p_status.id.clone(),
                        PropertyValue::Status {
                            value: "未开始".into(),
                        },
                    ),
                    (
                        p_priority.id.clone(),
                        PropertyValue::Select {
                            value: "P1 中".into(),
                        },
                    ),
                    (
                        p_date.id.clone(),
                        PropertyValue::Date {
                            start: "2026-12-28".into(),
                            end: None,
                        },
                    ),
                ],
            ),
        ];
        let mut next_pos = position::first();
        for (title, vals) in &sample_rows {
            self.create_db_row_at_conn(&tx, &db.id, title.clone(), vals, Some(next_pos.clone()))?;
            next_pos = position::after(&next_pos);
        }
        tx.commit()?;
        Ok(db)
    }

    pub(super) fn list_db_properties_impl(&self, database_id: &Id) -> CoreResult<Vec<DbProperty>> {
        let conn = self.lock_conn()?;
        list_db_properties_conn(&conn, database_id)
    }

    pub(super) fn upsert_db_property_impl(&self, prop: &DbProperty) -> CoreResult<DbProperty> {
        let conn = self.lock_conn()?;
        let tx = conn.unchecked_transaction()?;
        let out = self.upsert_db_property_conn(&tx, prop)?;
        tx.commit()?;
        Ok(out)
    }

    fn upsert_db_property_conn(
        &self,
        conn: &Connection,
        prop: &DbProperty,
    ) -> CoreResult<DbProperty> {
        let mut out = prop.clone();
        out.updated_at = now_ms();
        out.hlc = self.next_hlc()?;
        let config_json = serde_json::to_string(&out.config)?;
        let ai_json = match &out.ai_autofill {
            Some(a) => Some(serde_json::to_string(a)?),
            None => None,
        };
        let payload = serde_json::to_string(&out)?;
        conn.execute(
            "INSERT INTO db_properties (id, database_id, name, prop_type, config_json, ai_autofill_json, position, updated_at, hlc) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) \
             ON CONFLICT(id) DO UPDATE SET \
             name = excluded.name, prop_type = excluded.prop_type, config_json = excluded.config_json, \
             ai_autofill_json = excluded.ai_autofill_json, position = excluded.position, \
             updated_at = excluded.updated_at, hlc = excluded.hlc",
            params![
                out.id.as_str(),
                out.database_id.as_str(),
                out.name,
                out.prop_type.as_str(),
                config_json,
                ai_json,
                out.position,
                out.updated_at,
                out.hlc
            ],
        )?;
        insert_sync_op(
            conn,
            "db_property",
            &out.id,
            SyncOpKind::Upsert,
            &payload,
            &out.hlc,
            out.updated_at,
        )?;
        Ok(out)
    }

    pub(super) fn delete_db_property_impl(&self, property_id: &Id) -> CoreResult<()> {
        let conn = self.lock_conn()?;
        let hlc = self.next_hlc()?;
        let ts = now_ms();
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM db_properties WHERE id = ?1",
            params![property_id.as_str()],
        )?;
        insert_sync_op(
            &tx,
            "db_property",
            property_id,
            SyncOpKind::Delete,
            "{}",
            &hlc,
            ts,
        )?;
        tx.commit()?;
        Ok(())
    }

    pub(super) fn list_db_views_impl(&self, database_id: &Id) -> CoreResult<Vec<DbView>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, database_id, name, view_type, config_json, position, updated_at, hlc \
             FROM db_views WHERE database_id = ?1 ORDER BY position ASC, id ASC",
        )?;
        let rows = stmt.query_map(params![database_id.as_str()], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, i64>(6)?,
                row.get::<_, String>(7)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, db_id, name, vt, cfg_json, pos, updated_at, hlc) = row?;
            let view_type = DbViewType::parse(&vt).unwrap_or(DbViewType::Table);
            let config: DbViewConfig = serde_json::from_str(&cfg_json).unwrap_or_default();
            out.push(DbView {
                id: Id::from_raw(id),
                database_id: Id::from_raw(db_id),
                name,
                view_type,
                config,
                position: pos,
                updated_at,
                hlc,
            });
        }
        Ok(out)
    }

    pub(super) fn upsert_db_view_impl(&self, view: &DbView) -> CoreResult<DbView> {
        let conn = self.lock_conn()?;
        let tx = conn.unchecked_transaction()?;
        let out = self.upsert_db_view_conn(&tx, view)?;
        tx.commit()?;
        Ok(out)
    }

    fn upsert_db_view_conn(&self, conn: &Connection, view: &DbView) -> CoreResult<DbView> {
        let mut out = view.clone();
        out.updated_at = now_ms();
        out.hlc = self.next_hlc()?;
        let cfg_json = serde_json::to_string(&out.config)?;
        let payload = serde_json::to_string(&out)?;
        conn.execute(
            "INSERT INTO db_views (id, database_id, name, view_type, config_json, position, updated_at, hlc) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) \
             ON CONFLICT(id) DO UPDATE SET \
             name = excluded.name, view_type = excluded.view_type, config_json = excluded.config_json, \
             position = excluded.position, updated_at = excluded.updated_at, hlc = excluded.hlc",
            params![
                out.id.as_str(),
                out.database_id.as_str(),
                out.name,
                out.view_type.as_str(),
                cfg_json,
                out.position,
                out.updated_at,
                out.hlc
            ],
        )?;
        insert_sync_op(
            conn,
            "db_view",
            &out.id,
            SyncOpKind::Upsert,
            &payload,
            &out.hlc,
            out.updated_at,
        )?;
        Ok(out)
    }

    pub(super) fn delete_db_view_impl(&self, view_id: &Id) -> CoreResult<()> {
        let conn = self.lock_conn()?;
        let hlc = self.next_hlc()?;
        let ts = now_ms();
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM db_views WHERE id = ?1",
            params![view_id.as_str()],
        )?;
        insert_sync_op(&tx, "db_view", view_id, SyncOpKind::Delete, "{}", &hlc, ts)?;
        tx.commit()?;
        Ok(())
    }

    pub(super) fn create_db_row_impl(
        &self,
        database_id: &Id,
        title: String,
        initial_values: &[(Id, PropertyValue)],
    ) -> CoreResult<DbRow> {
        let conn = self.lock_conn()?;
        // 行页面与全部 row_values 写入同一事务，失败不留半初始化行
        let tx = conn.unchecked_transaction()?;
        let row = self.create_db_row_at_conn(&tx, database_id, title, initial_values, None)?;
        tx.commit()?;
        Ok(row)
    }

    fn create_db_row_at_conn(
        &self,
        conn: &Connection,
        database_id: &Id,
        title: String,
        initial_values: &[(Id, PropertyValue)],
        precomputed_position: Option<String>,
    ) -> CoreResult<DbRow> {
        let input = CreatePageInput {
            parent_id: Some(database_id.clone()),
            kind: PageKind::Row,
            title,
            icon: None,
            cover: None,
            style: PageStyle::default(),
            after_id: None,
        };
        let page = match precomputed_position {
            Some(pos) => self.create_page_row_conn(conn, input, pos)?,
            None => self.create_page_conn(conn, input)?,
        };
        let mut values = HashMap::new();
        for (prop_id, val) in initial_values {
            self.set_row_value_conn(conn, &page.id, prop_id, val)?;
            values.insert(prop_id.clone(), val.clone());
        }
        Ok(DbRow { page, values })
    }

    pub(super) fn create_db_rows_impl(
        &self,
        database_id: &Id,
        rows: &[(String, Vec<(Id, PropertyValue)>)],
    ) -> CoreResult<usize> {
        if rows.is_empty() {
            return Ok(0);
        }
        let conn = self.lock_conn()?;
        let tx = conn.unchecked_transaction()?;
        // 仅查询一次末尾兄弟位置，后续行顺序追加，避免每行重扫全表
        let last_pos: Option<String> = tx
            .query_row(
                "SELECT position FROM pages WHERE trashed_at IS NULL AND parent_id = ?1 \
                 ORDER BY position DESC, id DESC LIMIT 1",
                params![database_id.as_str()],
                |row| row.get(0),
            )
            .optional()?;
        let mut next_pos = last_pos
            .as_deref()
            .map(position::after)
            .unwrap_or_else(position::first);
        for (title, vals) in rows {
            self.create_db_row_at_conn(
                &tx,
                database_id,
                title.clone(),
                vals,
                Some(next_pos.clone()),
            )?;
            next_pos = position::after(&next_pos);
        }
        tx.commit()?;
        Ok(rows.len())
    }

    pub(super) fn list_db_rows_impl(&self, database_id: &Id) -> CoreResult<Vec<DbRow>> {
        let conn = self.lock_conn()?;
        list_db_rows_conn(&conn, database_id)
    }

    pub(super) fn set_row_value_impl(
        &self,
        row_id: &Id,
        property_id: &Id,
        value: &PropertyValue,
    ) -> CoreResult<()> {
        let conn = self.lock_conn()?;
        let tx = conn.unchecked_transaction()?;
        self.set_row_value_conn(&tx, row_id, property_id, value)?;
        tx.commit()?;
        Ok(())
    }

    fn set_row_value_conn(
        &self,
        conn: &Connection,
        row_id: &Id,
        property_id: &Id,
        value: &PropertyValue,
    ) -> CoreResult<()> {
        let ts = now_ms();
        let hlc = self.next_hlc()?;
        let value_json = serde_json::to_string(value)?;
        let sync_payload = serde_json::json!({
            "row_id": row_id,
            "property_id": property_id,
            "value": value,
            "updated_at": ts,
            "hlc": &hlc
        })
        .to_string();
        let composite_id = Id::from_raw(format!("{}:{}", row_id.as_str(), property_id.as_str()));

        conn.execute(
            "INSERT INTO row_values (row_id, property_id, value_json, updated_at, hlc) \
             VALUES (?1, ?2, ?3, ?4, ?5) \
             ON CONFLICT(row_id, property_id) DO UPDATE SET \
             value_json = excluded.value_json, updated_at = excluded.updated_at, hlc = excluded.hlc",
            params![row_id.as_str(), property_id.as_str(), value_json, ts, hlc],
        )?;
        insert_sync_op(
            conn,
            "row_value",
            &composite_id,
            SyncOpKind::Upsert,
            &sync_payload,
            &hlc,
            ts,
        )?;
        Ok(())
    }

    pub(super) fn query_database_impl(
        &self,
        database_id: &Id,
        config: &DbViewConfig,
        quick_search: Option<&str>,
    ) -> CoreResult<DatabaseQueryResult> {
        let (properties, raw_rows, related_rows) = {
            let conn = self.lock_conn()?;
            let properties = list_db_properties_conn(&conn, database_id)?;
            for prop in &properties {
                if prop.prop_type != PropertyType::Rollup {
                    continue;
                }
                let Some(target_id) = &prop.config.rollup_target_prop_id else {
                    continue;
                };
                let target_type: Option<String> = conn
                    .query_row(
                        "SELECT prop_type FROM db_properties WHERE id = ?1",
                        params![target_id.as_str()],
                        |row| row.get(0),
                    )
                    .optional()?;
                if let Some(raw_type) = target_type
                    && matches!(
                        PropertyType::parse(&raw_type),
                        Some(PropertyType::Formula | PropertyType::Rollup)
                    )
                {
                    return Err(CoreError::InvalidInput(format!(
                        "rollup {} cannot target computed property {} ({raw_type})",
                        prop.id, target_id
                    )));
                }
            }
            let raw_rows = list_db_rows_conn(&conn, database_id)?;

            // 仅加载 Relation 实际引用的目标行，避免每个 Relation 全量读取目标库（且去重）
            let mut related_rows: HashMap<Id, DbRow> = HashMap::new();
            for r in &raw_rows {
                related_rows.insert(r.page.id.clone(), r.clone());
            }
            let mut needed_ids: HashSet<Id> = HashSet::new();
            for prop in &properties {
                if prop.prop_type != PropertyType::Relation {
                    continue;
                }
                for row in &raw_rows {
                    if let Some(PropertyValue::Relation { row_ids }) = row.values.get(&prop.id) {
                        for rid in row_ids {
                            if !related_rows.contains_key(rid) {
                                needed_ids.insert(rid.clone());
                            }
                        }
                    }
                }
            }
            for rid in needed_ids {
                if let Some(row) = fetch_db_row_by_id_conn(&conn, &rid)? {
                    related_rows.insert(rid, row);
                }
            }
            (properties, raw_rows, related_rows)
        };
        // 已释放连接锁：纯内存查询/聚合期间不阻塞其他存储调用
        Ok(execute_database_query(
            &properties,
            &raw_rows,
            &related_rows,
            config,
            quick_search,
        ))
    }
}
