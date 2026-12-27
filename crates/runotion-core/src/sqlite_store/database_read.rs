//! 数据库属性/行读取辅助查询（连接级，供数据库操作与种子流程复用）

use super::{PAGE_SELECT, query_pages_with_param};
use crate::database::{
    AiAutofillConfig, DbProperty, DbRow, PropertyConfig, PropertyType, PropertyValue,
};
use crate::error::CoreResult;
use crate::id::Id;
use rusqlite::{Connection, params};
use std::collections::HashMap;

pub(super) fn list_db_properties_conn(conn: &Connection, database_id: &Id) -> CoreResult<Vec<DbProperty>> {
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

fn load_row_values_conn(
    stmt: &mut rusqlite::Statement<'_>,
    row_id: &Id,
) -> CoreResult<HashMap<Id, PropertyValue>> {
    let rows = stmt.query_map(params![row_id.as_str()], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut values = HashMap::new();
    for r in rows {
        let (pid, vjson) = r?;
        if let Ok(val) = serde_json::from_str::<PropertyValue>(&vjson) {
            values.insert(Id::from_raw(pid), val);
        }
    }
    Ok(values)
}

pub(super) fn list_db_rows_conn(conn: &Connection, database_id: &Id) -> CoreResult<Vec<DbRow>> {
    let sql = format!(
        "{PAGE_SELECT} WHERE trashed_at IS NULL AND kind = 'row' AND parent_id = ?1 \
         ORDER BY position ASC, id ASC"
    );
    let pages = query_pages_with_param(conn, &sql, Some(database_id.as_str()))?;
    let mut stmt = conn.prepare(
        "SELECT property_id, value_json FROM row_values WHERE row_id = ?1",
    )?;
    let mut out = Vec::with_capacity(pages.len());
    for page in pages {
        let values = load_row_values_conn(&mut stmt, &page.id)?;
        out.push(DbRow { page, values });
    }
    Ok(out)
}

pub(super) fn fetch_db_row_by_id_conn(conn: &Connection, row_id: &Id) -> CoreResult<Option<DbRow>> {
    let sql = format!(
        "{PAGE_SELECT} WHERE id = ?1 AND kind = 'row' AND trashed_at IS NULL"
    );
    let mut pages = query_pages_with_param(conn, &sql, Some(row_id.as_str()))?;
    let Some(page) = pages.pop() else {
        return Ok(None);
    };
    let mut stmt = conn.prepare("SELECT property_id, value_json FROM row_values WHERE row_id = ?1")?;
    let values = load_row_values_conn(&mut stmt, &page.id)?;
    Ok(Some(DbRow { page, values }))
}

