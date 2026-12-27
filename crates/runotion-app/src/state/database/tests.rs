use crate::state::AppState;
use rune::TextEdit;
use runotion_core::{DbViewType, PropertyType, PropertyValue, Store};


#[test]
fn peek_noop_close_preserves_precision_and_date_range() {
    let mut st = AppState::new_in_memory().unwrap();
    st.apply_template("projects_tasks");
    let db_id = st.active_page_id.clone().unwrap();
    let props = st.store.list_db_properties(&db_id).unwrap();
    let number_prop = props
        .iter()
        .find(|p| p.prop_type == PropertyType::Number)
        .unwrap();
    let date_prop = props
        .iter()
        .find(|p| p.prop_type == PropertyType::Date)
        .unwrap();
    let row_id = st
        .store
        .list_db_rows(&db_id)
        .unwrap()
        .first()
        .map(|r| r.page.id.clone())
        .or_else(|| {
            st.store
                .create_db_row(&db_id, "测试行".into(), &[])
                .ok()
                .map(|r| r.page.id)
        })
        .unwrap();
    st.store
        .set_row_value(
            &row_id,
            &number_prop.id,
            &PropertyValue::Number {
                value: 12.3456789,
            },
        )
        .unwrap();
    st.store
        .set_row_value(
            &row_id,
            &date_prop.id,
            &PropertyValue::Date {
                start: "2024-01-01".into(),
                end: Some("2024-01-05".into()),
            },
        )
        .unwrap();
    let ops_before = st.store.list_pending_sync_ops(1000).unwrap().len();

    // 打开后不做任何修改直接关闭：不得改写精度/日期区间，也不得产生同步操作
    st.open_row_peek(&db_id, &row_id);
    st.close_row_peek();
    let values = st
        .store
        .list_db_rows(&db_id)
        .unwrap()
        .into_iter()
        .find(|r| r.page.id == row_id)
        .unwrap()
        .values;
    assert_eq!(
        values.get(&number_prop.id),
        Some(&PropertyValue::Number {
            value: 12.3456789
        })
    );
    assert_eq!(
        values.get(&date_prop.id),
        Some(&PropertyValue::Date {
            start: "2024-01-01".into(),
            end: Some("2024-01-05".into()),
        })
    );
    assert_eq!(st.store.list_pending_sync_ops(1000).unwrap().len(), ops_before);

    // 修改日期区间文本应解析出起止两端；非法数字输入保留原值而不是清空
    st.open_row_peek(&db_id, &row_id);
    if let Some(peek) = st.row_peek.as_mut() {
        if let Some(ed) = peek.prop_edits.get_mut(&date_prop.id) {
            *ed = TextEdit::new("2024-02-01 → 2024-02-03");
        }
        if let Some(ed) = peek.prop_edits.get_mut(&number_prop.id) {
            *ed = TextEdit::new("not-a-number");
        }
    }
    st.close_row_peek();
    let values = st
        .store
        .list_db_rows(&db_id)
        .unwrap()
        .into_iter()
        .find(|r| r.page.id == row_id)
        .unwrap()
        .values;
    assert_eq!(
        values.get(&date_prop.id),
        Some(&PropertyValue::Date {
            start: "2024-02-01".into(),
            end: Some("2024-02-03".into()),
        })
    );
    assert_eq!(
        values.get(&number_prop.id),
        Some(&PropertyValue::Number {
            value: 12.3456789
        })
    );
}

#[test]
fn move_card_to_ungrouped_lane_clears_status() {
    let mut st = AppState::new_in_memory().unwrap();
    st.apply_template("projects_tasks");
    let db_id = st.active_page_id.clone().unwrap();
    let board = st
        .db_views
        .iter()
        .find(|v| v.view_type == DbViewType::Board)
        .map(|v| v.id.clone())
        .unwrap();
    st.select_db_view(&board);
    let status_prop_id = st
        .db_query
        .as_ref()
        .unwrap()
        .properties
        .iter()
        .find(|p| matches!(p.prop_type, PropertyType::Status | PropertyType::Select))
        .unwrap()
        .id
        .clone();
    let row_id = st.db_query.as_ref().unwrap().rows[0].page.id.clone();
    st.store
        .set_row_value(
            &row_id,
            &status_prop_id,
            &PropertyValue::Status {
                value: "进行中".into(),
            },
        )
        .unwrap();
    st.reload_active_database();
    assert!(st.move_db_card_to_group(&db_id, &row_id, "未分类"));
    let values = st
        .store
        .list_db_rows(&db_id)
        .unwrap()
        .into_iter()
        .find(|r| r.page.id == row_id)
        .unwrap()
        .values;
    assert_eq!(values.get(&status_prop_id), Some(&PropertyValue::Empty));
}

#[test]
fn create_row_in_ungrouped_lane_does_not_store_sentinel() {
    let mut st = AppState::new_in_memory().unwrap();
    st.apply_template("projects_tasks");
    let db_id = st.active_page_id.clone().unwrap();
    let board = st
        .db_views
        .iter()
        .find(|v| v.view_type == DbViewType::Board)
        .map(|v| v.id.clone())
        .unwrap();
    st.select_db_view(&board);
    let status_prop_id = st
        .db_query
        .as_ref()
        .unwrap()
        .properties
        .iter()
        .find(|p| matches!(p.prop_type, PropertyType::Status | PropertyType::Select))
        .unwrap()
        .id
        .clone();

    // 合成未分类泳道的 `+ 新建` 不应把字面量「未分类」写入分组属性
    st.create_db_row_in_group(&db_id, Some("未分类"));
    let row_id = st
        .row_peek
        .as_ref()
        .expect("creating row opens row peek")
        .row_id
        .clone();
    let values = st
        .store
        .list_db_rows(&db_id)
        .unwrap()
        .into_iter()
        .find(|r| r.page.id == row_id)
        .unwrap()
        .values;
    assert!(
        values
            .get(&status_prop_id)
            .is_none_or(PropertyValue::is_empty)
    );
}

#[test]
fn row_peek_caches_row_values_and_refreshes_after_cell_write() {
    let mut st = AppState::new_in_memory().unwrap();
    st.apply_template("projects_tasks");
    let db_id = st.active_page_id.clone().unwrap();
    let row_id = st.store.list_db_rows(&db_id).unwrap()[0].page.id.clone();
    st.open_row_peek(&db_id, &row_id);
    let status_prop = st
        .row_peek
        .as_ref()
        .unwrap()
        .properties
        .iter()
        .find(|p| p.prop_type == PropertyType::Status)
        .cloned()
        .unwrap();
    let option_name = status_prop.config.options[0].name.clone();
    st.set_db_cell_option(&db_id, &row_id, &status_prop.id, &option_name);
    let cached = st
        .row_peek
        .as_ref()
        .unwrap()
        .row_values
        .get(&status_prop.id)
        .map(PropertyValue::display_text);
    assert_eq!(cached.as_deref(), Some(option_name.as_str()));
}

#[test]
fn db_view_filter_and_sort_persistence_patches_only_target_rule() {
    use runotion_core::{FilterOp, FilterRule, SortDirection, SortRule};

    let mut st = AppState::new_in_memory().unwrap();
    st.apply_template("projects_tasks");
    let db_id = st.active_page_id.clone().unwrap();
    let view_id = st.active_db_view().unwrap().id.clone();
    let props = st.store.list_db_properties(&db_id).unwrap();
    let status_id = props
        .iter()
        .find(|p| matches!(p.prop_type, PropertyType::Status | PropertyType::Select))
        .unwrap()
        .id
        .clone();
    let text_id = props
        .iter()
        .find(|p| p.prop_type == PropertyType::Text)
        .unwrap()
        .id
        .clone();
    let number_id = props
        .iter()
        .find(|p| p.prop_type == PropertyType::Number)
        .unwrap()
        .id
        .clone();

    if let Some(v) = st.db_views.iter_mut().find(|v| v.id == view_id) {
        v.config.filter.rules = vec![
            FilterRule {
                property_id: text_id.clone(),
                op: FilterOp::Contains,
                value: "关键".into(),
            },
            FilterRule {
                property_id: status_id.clone(),
                op: FilterOp::Equals,
                value: "旧值".into(),
            },
        ];
        v.config.sorts = vec![
            SortRule {
                property_id: number_id.clone(),
                direction: SortDirection::Asc,
            },
            SortRule {
                property_id: text_id.clone(),
                direction: SortDirection::Asc,
            },
        ];
    }
    st.db_filter_status = Some("已完成".into());
    st.db_sort_prop_id = Some(text_id.clone());
    st.db_sort_asc = Some(false);
    st.persist_active_db_view_config();

    let saved = st
        .store
        .list_db_views(&db_id)
        .unwrap()
        .into_iter()
        .find(|v| v.id == view_id)
        .unwrap();
    assert_eq!(saved.config.filter.rules.len(), 2);
    assert!(saved.config.filter.rules.iter().any(|r| r.property_id == text_id
        && r.op == FilterOp::Contains
        && r.value == "关键"));
    assert!(saved.config.filter.rules.iter().any(|r| r.property_id == status_id
        && r.op == FilterOp::Equals
        && r.value == "已完成"));
    assert_eq!(saved.config.sorts.len(), 2);
    assert!(saved.config.sorts.iter().any(|s| s.property_id == number_id
        && s.direction == SortDirection::Asc));
    assert!(saved.config.sorts.iter().any(|s| s.property_id == text_id
        && s.direction == SortDirection::Desc));
}

#[test]
fn cycling_column_type_migrates_existing_row_values() {
    let mut st = AppState::new_in_memory().unwrap();
    st.apply_template("projects_tasks");
    let db_id = st.active_page_id.clone().unwrap();
    let props = st.store.list_db_properties(&db_id).unwrap();
    let number_prop = props
        .iter()
        .find(|p| p.prop_type == PropertyType::Number)
        .unwrap()
        .id
        .clone();
    let row_id = st.store.list_db_rows(&db_id).unwrap()[0].page.id.clone();
    st.store
        .set_row_value(
            &row_id,
            &number_prop,
            &PropertyValue::Number { value: 42.0 },
        )
        .unwrap();

    st.cycle_db_property_type(&db_id, &number_prop);

    let updated_prop = st
        .store
        .list_db_properties(&db_id)
        .unwrap()
        .into_iter()
        .find(|p| p.id == number_prop)
        .unwrap();
    assert_eq!(updated_prop.prop_type, PropertyType::Select);
    let row_value = st
        .store
        .list_db_rows(&db_id)
        .unwrap()
        .into_iter()
        .find(|r| r.page.id == row_id)
        .unwrap()
        .values
        .remove(&number_prop);
    assert_eq!(
        row_value,
        Some(PropertyValue::Select {
            value: "42".into()
        })
    );
}
