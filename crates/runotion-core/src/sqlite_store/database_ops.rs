//! SQLite 数据库引擎（属性 / 视图 / 行 / 单元格值 / 查询）持久化实现

use super::{PAGE_SELECT, insert_sync_op, query_pages_with_param};
use crate::database::{
    AiAutofillConfig, DatabaseQueryResult, DbProperty, DbRow, DbView, DbViewConfig, DbViewType,
    PropertyConfig, PropertyType, PropertyValue, SelectOption, execute_database_query,
};
use crate::error::CoreResult;
use crate::id::{Id, now_ms};
use crate::model::{Page, PageKind, PageStyle, SyncOpKind};
use crate::repo::{CreatePageInput, SqliteStore, Store};
use rusqlite::{Connection, params};
use std::collections::HashMap;

impl SqliteStore {
    pub(super) fn create_default_database_impl(
        &self,
        parent_id: Option<Id>,
        title: String,
        icon: Option<String>,
    ) -> CoreResult<Page> {
        let db = self.create_page(CreatePageInput {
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
        })?;

        let ts = now_ms();
        let p_title = self.upsert_db_property(&DbProperty {
            id: Id::new(),
            database_id: db.id.clone(),
            name: "名称".to_string(),
            prop_type: PropertyType::Title,
            config: PropertyConfig::default(),
            ai_autofill: None,
            position: "a0".to_string(),
            updated_at: ts,
            hlc: self.next_hlc()?,
        })?;
        let p_status = self.upsert_db_property(&DbProperty {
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
        })?;
        let p_priority = self.upsert_db_property(&DbProperty {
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
        })?;
        let p_date = self.upsert_db_property(&DbProperty {
            id: Id::new(),
            database_id: db.id.clone(),
            name: "截止日期".to_string(),
            prop_type: PropertyType::Date,
            config: PropertyConfig::default(),
            ai_autofill: None,
            position: "a3".to_string(),
            updated_at: ts,
            hlc: self.next_hlc()?,
        })?;
        let p_ai = self.upsert_db_property(&DbProperty {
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
        })?;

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
            self.upsert_db_view(&DbView {
                id: Id::new(),
                database_id: db.id.clone(),
                name: name.to_string(),
                view_type: vt,
                config: cfg,
                position: pos.to_string(),
                updated_at: ts,
                hlc: self.next_hlc()?,
            })?;
        }

        // 写入 3 条示范行，开箱即见 Notion 质感
        let _ = p_title;
        let _ = self.create_db_row(
            &db.id,
            "搭建本地优先知识库".to_string(),
            &[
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
        )?;
        let _ = self.create_db_row(
            &db.id,
            "打通多视图数据库与 AI 自动填充".to_string(),
            &[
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
        )?;
        let _ = self.create_db_row(
            &db.id,
            "配置 Tailscale 多端实时同步".to_string(),
            &[
                (
                    p_status.id,
                    PropertyValue::Status {
                        value: "未开始".into(),
                    },
                ),
                (
                    p_priority.id,
                    PropertyValue::Select {
                        value: "P1 中".into(),
                    },
                ),
                (
                    p_date.id,
                    PropertyValue::Date {
                        start: "2026-12-28".into(),
                        end: None,
                    },
                ),
            ],
        )?;

        Ok(db)
    }

    pub(super) fn list_db_properties_impl(&self, database_id: &Id) -> CoreResult<Vec<DbProperty>> {
        let conn = self.lock_conn()?;
        list_db_properties_conn(&conn, database_id)
    }

    pub(super) fn upsert_db_property_impl(&self, prop: &DbProperty) -> CoreResult<DbProperty> {
        let conn = self.lock_conn()?;
        let mut out = prop.clone();
        out.updated_at = now_ms();
        out.hlc = self.next_hlc()?;
        let config_json = serde_json::to_string(&out.config)?;
        let ai_json = match &out.ai_autofill {
            Some(a) => Some(serde_json::to_string(a)?),
            None => None,
        };
        let payload = serde_json::to_string(&out)?;
        let tx = conn.unchecked_transaction()?;
        tx.execute(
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
            &tx,
            "db_property",
            &out.id,
            SyncOpKind::Upsert,
            &payload,
            &out.hlc,
            out.updated_at,
        )?;
        tx.commit()?;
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
        let mut out = view.clone();
        out.updated_at = now_ms();
        out.hlc = self.next_hlc()?;
        let cfg_json = serde_json::to_string(&out.config)?;
        let payload = serde_json::to_string(&out)?;
        let tx = conn.unchecked_transaction()?;
        tx.execute(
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
            &tx,
            "db_view",
            &out.id,
            SyncOpKind::Upsert,
            &payload,
            &out.hlc,
            out.updated_at,
        )?;
        tx.commit()?;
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
        let page = self.create_page(CreatePageInput {
            parent_id: Some(database_id.clone()),
            kind: PageKind::Row,
            title,
            icon: None,
            cover: None,
            style: PageStyle::default(),
            after_id: None,
        })?;
        let mut values = HashMap::new();
        for (prop_id, val) in initial_values {
            self.set_row_value(&page.id, prop_id, val)?;
            values.insert(prop_id.clone(), val.clone());
        }
        Ok(DbRow { page, values })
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

        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO row_values (row_id, property_id, value_json, updated_at, hlc) \
             VALUES (?1, ?2, ?3, ?4, ?5) \
             ON CONFLICT(row_id, property_id) DO UPDATE SET \
             value_json = excluded.value_json, updated_at = excluded.updated_at, hlc = excluded.hlc",
            params![row_id.as_str(), property_id.as_str(), value_json, ts, hlc],
        )?;
        insert_sync_op(
            &tx,
            "row_value",
            &composite_id,
            SyncOpKind::Upsert,
            &sync_payload,
            &hlc,
            ts,
        )?;
        tx.commit()?;
        Ok(())
    }

    pub(super) fn query_database_impl(
        &self,
        database_id: &Id,
        config: &DbViewConfig,
        quick_search: Option<&str>,
    ) -> CoreResult<DatabaseQueryResult> {
        let conn = self.lock_conn()?;
        let properties = list_db_properties_conn(&conn, database_id)?;
        let raw_rows = list_db_rows_conn(&conn, database_id)?;

        // 收集所有 Relation 引用到的外部行，供 Rollup 聚合
        let mut related_rows: HashMap<Id, DbRow> = HashMap::new();
        for prop in &properties {
            if prop.prop_type == PropertyType::Relation
                && let Some(target_db_id) = &prop.config.relation_database_id
            {
                for r in list_db_rows_conn(&conn, target_db_id)? {
                    related_rows.insert(r.page.id.clone(), r);
                }
            }
        }
        // 同时允许同行库内自关联
        for r in &raw_rows {
            related_rows
                .entry(r.page.id.clone())
                .or_insert_with(|| r.clone());
        }

        Ok(execute_database_query(
            &properties,
            &raw_rows,
            &related_rows,
            config,
            quick_search,
        ))
    }
}

fn list_db_properties_conn(conn: &Connection, database_id: &Id) -> CoreResult<Vec<DbProperty>> {
    let mut stmt = conn.prepare(
        "SELECT id, database_id, name, prop_type, config_json, ai_autofill_json, position, updated_at, hlc \
         FROM db_properties WHERE database_id = ?1 ORDER BY position ASC, id ASC",
    )?;
    let rows = stmt.query_map(params![database_id.as_str()], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, Option<String>>(5)?,
            row.get::<_, String>(6)?,
            row.get::<_, i64>(7)?,
            row.get::<_, String>(8)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, db_id, name, pt, cfg_json, ai_json, pos, updated_at, hlc) = row?;
        let prop_type = PropertyType::parse(&pt).unwrap_or(PropertyType::Text);
        let config: PropertyConfig = serde_json::from_str(&cfg_json).unwrap_or_default();
        let ai_autofill: Option<AiAutofillConfig> =
            ai_json.and_then(|s| serde_json::from_str(&s).ok());
        out.push(DbProperty {
            id: Id::from_raw(id),
            database_id: Id::from_raw(db_id),
            name,
            prop_type,
            config,
            ai_autofill,
            position: pos,
            updated_at,
            hlc,
        });
    }
    Ok(out)
}

fn list_db_rows_conn(conn: &Connection, database_id: &Id) -> CoreResult<Vec<DbRow>> {
    let sql = format!(
        "{PAGE_SELECT} WHERE trashed_at IS NULL AND kind = 'row' AND parent_id = ?1 \
         ORDER BY position ASC, id ASC"
    );
    let pages = query_pages_with_param(conn, &sql, Some(database_id.as_str()))?;
    let mut out = Vec::with_capacity(pages.len());
    for page in pages {
        let mut stmt = conn.prepare(
            "SELECT property_id, value_json FROM row_values WHERE row_id = ?1",
        )?;
        let rows = stmt.query_map(params![page.id.as_str()], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut values = HashMap::new();
        for r in rows {
            let (pid, vjson) = r?;
            if let Ok(val) = serde_json::from_str::<PropertyValue>(&vjson) {
                values.insert(Id::from_raw(pid), val);
            }
        }
        out.push(DbRow { page, values });
    }
    Ok(out)
}

