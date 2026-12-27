//! 数据库视图、列类型、看板、日历与小工具测试（从 `app_tests.rs` 拆出）

use crate::*;
use rune::{Env, Runtime};
use runotion_core::Store;

#[test]
fn database_5_views_peek_and_ai_autofill() {
    let mut st = AppState::new_in_memory().unwrap();
    st.apply_template("projects_tasks");
    let db_id = st.active_page_id.clone().unwrap();
    assert_eq!(st.db_views.len(), 5);

    // 依次验证 5 种视图渲染无误
    let view_ids: Vec<_> = st.db_views.iter().map(|v| (v.id.clone(), v.view_type)).collect();
    for (vid, vt) in view_ids {
        st.select_db_view(&vid);
        let mut rt = Runtime::new(
            AppState::new_in_memory().unwrap(),
            view::root_view,
            (1280.0, 860.0),
            Env::new(false, 1.0),
        );
        rt.update(|s, _| {
            s.apply_template("projects_tasks");
            if let Some(target) = s.db_views.iter().find(|v| v.view_type == vt).map(|v| v.id.clone()) {
                s.select_db_view(&target);
            }
        });
        rt.frame(0.0);
        let expected_key = match vt {
            runotion_core::DbViewType::Table => "db-table-view",
            runotion_core::DbViewType::Board => "db-board-view",
            runotion_core::DbViewType::Calendar => "db-calendar-view",
            runotion_core::DbViewType::List => "db-list-view",
            runotion_core::DbViewType::Gallery => "db-gallery-view",
        };
        assert!(rt.find(expected_key).is_some(), "missing {expected_key}");
    }

    // 触发 AI Autofill 填充空缺的「AI 行动建议」单元格
    let props = st.store.list_db_properties(&db_id).unwrap();
    let ai_prop = props.iter().find(|p| p.ai_autofill.is_some()).unwrap();
    let empty_row = st
        .store
        .list_db_rows(&db_id)
        .unwrap()
        .into_iter()
        .find(|r| {
            r.values
                .get(&ai_prop.id)
                .is_none_or(runotion_core::PropertyValue::is_empty)
        })
        .unwrap();
    st.open_row_peek(&db_id, &empty_row.page.id);
    st.trigger_ai_autofill_cell(&db_id, &empty_row.page.id, &ai_prop.id);

    let updated_row = st
        .store
        .list_db_rows(&db_id)
        .unwrap()
        .into_iter()
        .find(|r| r.page.id == empty_row.page.id)
        .unwrap();
    assert!(!updated_row.values.get(&ai_prop.id).unwrap().is_empty());

    // Side Peek 与 Mobile Bottom Sheet 渲染验收
    let mut rt = Runtime::new(st, view::root_view, (390.0, 844.0), Env::new(false, 1.0));
    rt.set_safe_area([59.0, 0.0, 34.0, 0.0]);
    rt.frame(0.0);
    assert!(rt.find("row-peek-panel").is_some());
}

#[test]
fn database_board_drag_filter_sort_persistence_and_col_type_cycle() {
    use runotion_core::{DbViewType, PropertyType, PropertyValue};

    let mut st = AppState::new_in_memory().unwrap();
    st.apply_template("projects_tasks");
    let db_id = st.active_page_id.clone().unwrap();

    // 1) 筛选与排序持久化：切换筛选与排序后切走页面再切回，状态自动恢复
    st.cycle_db_filter();
    st.toggle_db_sort();
    let saved_filter = st.db_filter_status.clone();
    let saved_sort = st.db_sort_asc;
    assert!(saved_filter.is_some());
    assert_eq!(saved_sort, Some(true));

    let other_page = st
        .pages
        .iter()
        .find(|p| p.id != db_id)
        .unwrap()
        .id
        .clone();
    st.select_page(&other_page);
    st.select_page(&db_id);
    assert_eq!(st.db_filter_status, saved_filter);
    assert_eq!(st.db_sort_asc, saved_sort);

    // 清除筛选后测试看板卡片跨列拖拽改状态
    st.db_filter_status = None;
    st.persist_active_db_view_config();
    let board_vid = st
        .db_views
        .iter()
        .find(|v| v.view_type == DbViewType::Board)
        .unwrap()
        .id
        .clone();
    st.select_db_view(&board_vid);
    let row_id = st.db_query.as_ref().unwrap().rows[0].page.id.clone();
    assert!(st.move_db_card_to_group(&db_id, &row_id, "已完成"));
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
    let updated_val = st
        .db_query
        .as_ref()
        .unwrap()
        .rows
        .iter()
        .find(|r| r.page.id == row_id)
        .and_then(|r| r.values.get(&status_prop_id));
    assert!(matches!(
        updated_val,
        Some(PropertyValue::Status { value } | PropertyValue::Select { value }) if value == "已完成"
    ));

    // 2) 表头列类型循环切换持久化
    let table_vid = st
        .db_views
        .iter()
        .find(|v| v.view_type == DbViewType::Table)
        .unwrap()
        .id
        .clone();
    st.select_db_view(&table_vid);
    let non_title_prop = st
        .db_query
        .as_ref()
        .unwrap()
        .properties
        .iter()
        .find(|p| p.prop_type != PropertyType::Title)
        .unwrap()
        .clone();
    st.cycle_db_property_type(&db_id, &non_title_prop.id);
    let after_prop = st
        .db_query
        .as_ref()
        .unwrap()
        .properties
        .iter()
        .find(|p| p.id == non_title_prop.id)
        .unwrap();
    assert_ne!(after_prop.prop_type, non_title_prop.prop_type);

    let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
    rt.frame(0.0);
    assert!(rt.find(&format!("db-col-type-{}", non_title_prop.id)).is_some());
}

#[test]
fn database_view_management_and_arbitrary_column_sort_persist() {
    use runotion_core::DbViewType;

    let mut st = AppState::new_in_memory().unwrap();
    st.apply_template("projects_tasks");
    let orig_views = st.db_views.len();

    // 新增一个视图并校验数量增长
    st.add_db_view(DbViewType::Table);
    assert_eq!(st.db_views.len(), orig_views + 1);

    // 按非 Title 列点击排序并验证持久化
    let prop_id = st
        .db_query
        .as_ref()
        .unwrap()
        .properties
        .get(1)
        .unwrap()
        .id
        .clone();
    st.toggle_db_sort_by_property(&prop_id);
    assert_eq!(st.db_sort_prop_id.as_ref(), Some(&prop_id));
    assert_eq!(st.db_sort_asc, Some(true));

    let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
    rt.frame(0.0);
    assert!(rt.find("db-add-view-btn").is_some());
    assert!(rt.find("db-del-view-btn").is_some());
    assert!(rt.find(&format!("db-col-sort-{prop_id}")).is_some());

    // 删除刚新增的自定义视图
    rt.update(|s, _| s.delete_active_db_view());
    assert_eq!(rt.state.db_views.len(), orig_views);
}

#[test]
fn database_board_group_switch_calendar_quick_add_and_csv_export() {
    use runotion_core::{DbViewType, Id, PropertyType, PropertyValue};

    let mut st = AppState::new_in_memory().unwrap();
    st.apply_template("projects_tasks");
    let db_id = st.active_page_id.clone().unwrap();

    // 1) 单数据库直接导出 .csv
    let tmp_dir = std::env::temp_dir().join(format!("runotion-db-csv-{}", Id::new()));
    let csv_path = st.export_active_database_csv(Some(&tmp_dir)).unwrap();
    assert!(csv_path.is_file());
    let csv_raw = std::fs::read_to_string(&csv_path).unwrap();
    assert!(csv_raw.lines().count() >= 2);
    let _ = std::fs::remove_dir_all(&tmp_dir);

    // 2) 看板分组属性循环切换持久化
    let board_vid = st
        .db_views
        .iter()
        .find(|v| v.view_type == DbViewType::Board)
        .unwrap()
        .id
        .clone();
    st.select_db_view(&board_vid);
    let first_grp = st.active_board_group_property().unwrap().id.clone();

    let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
    rt.frame(0.0);
    assert!(rt.find("db-export-csv-btn").is_some());
    assert!(rt.find("db-group-by-btn").is_some());
    rt.click("db-group-by-btn");
    rt.frame(0.0);
    let second_grp = rt.state.active_board_group_property().unwrap().id.clone();
    assert_ne!(first_grp, second_grp);

    // 3) 日历视图「今天」按钮 + 点击日期格 `+` 直接在该日新建条目
    let cal_vid = rt
        .state
        .db_views
        .iter()
        .find(|v| v.view_type == DbViewType::Calendar)
        .unwrap()
        .id
        .clone();
    rt.update(|s, _| {
        s.select_db_view(&cal_vid);
        s.db_cal_year = 2026;
        s.db_cal_month = 12;
    });
    rt.frame(0.0);
    assert!(rt.find("cal-today").is_some());
    let add_key = "cal-add-2026-12-15";
    assert!(rt.find(add_key).is_some());
    let before_rows = rt.state.db_query.as_ref().unwrap().rows.len();
    rt.click(add_key);
    rt.frame(0.0);
    let after_rows = rt.state.db_query.as_ref().unwrap().rows.len();
    assert_eq!(after_rows, before_rows + 1);
    assert!(rt.state.row_peek.is_some());

    // 校验新行已自动写入 2026-12-15 Date 属性
    let date_prop_id = rt
        .state
        .db_query
        .as_ref()
        .unwrap()
        .properties
        .iter()
        .find(|p| p.prop_type == PropertyType::Date)
        .unwrap()
        .id
        .clone();
    let has_new_date = rt
        .state
        .db_query
        .as_ref()
        .unwrap()
        .rows
        .iter()
        .any(|r| {
            matches!(
                r.values.get(&date_prop_id),
                Some(PropertyValue::Date { start, .. }) if start == "2026-12-15"
            )
        });
    assert!(has_new_date);
    let _ = db_id;
}
