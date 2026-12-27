use super::*;

#[test]
fn open_file_with_invalid_path_reports_fallback_toast() {
    let st = AppState::open_file("/dev/null/runotion-m3-invalid.db");
    assert!(!st.pages.is_empty());
    let toast = st.status_toast.as_deref().unwrap_or_default();
    assert!(toast.contains("无法打开本地数据库"), "toast was: {toast}");
}

#[test]
fn refresh_after_external_write_keeps_dirty_edits_and_updates_clean_blocks() {
    let mut st = AppState::new_in_memory();
    let page_id = st.active_page_id.clone().unwrap();
    let b0 = st.active_blocks[0].id.clone();
    st.insert_block_after(Some(&b0), BlockKind::Paragraph, "待外部更新");
    st.flush_edits_to_store();
    let b1 = st
        .active_blocks
        .iter()
        .find(|b| b.id != b0)
        .unwrap()
        .id
        .clone();

    if let Some(e) = st.block_edits.get_mut(&b0) {
        *e = TextEdit::new("本地未保存");
        e.focused = true;
    }
    if let Some(e) = st.block_edits.get_mut(&b1) {
        e.focused = false;
    }
    st.focused_block_id = Some(b0.clone());
    st.title_edit = TextEdit::new("本地标题");
    st.title_edit.focused = true;

    let mut external = st
        .active_blocks
        .iter()
        .find(|b| b.id == b1)
        .unwrap()
        .clone();
    external.content = RichText::from_plain("外部写入的新内容");
    st.store.upsert_block(&external).unwrap();

    st.refresh_after_external_write();

    assert_eq!(st.active_page_id.as_ref(), Some(&page_id));
    assert_eq!(st.title_edit.text, "本地标题");
    assert!(st.title_edit.focused);
    assert_eq!(st.focused_block_id.as_ref(), Some(&b0));
    assert_eq!(st.block_edits.get(&b0).unwrap().text, "本地未保存");
    assert_eq!(
        st.block_edits.get(&b1).unwrap().text,
        "外部写入的新内容"
    );
}
