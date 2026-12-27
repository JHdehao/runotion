//! 编辑器块、图片、拖拽、Markdown 与同步导入测试（从 `app_tests.rs` 拆出）

use crate::*;
use crate::state::NavView;
use rune::{Env, Runtime};

#[test]
fn templates_import_and_sync_ui_e2e() {
    let relay = std::sync::Arc::new(runotion_core::SqliteStore::open_in_memory("relay").unwrap());
    let server = runotion_sync::SyncServer::spawn(
        std::sync::Arc::clone(&relay),
        runotion_sync::SyncServerConfig {
            bind_addr: "127.0.0.1:0".into(),
            token: "tok-123".into(),
            media_dir: None,
        },
    )
    .unwrap();

    let mut st = AppState::new_in_memory().unwrap();
    // Markdown 导入
    st.import_md_edit = rune::TextEdit::new("# 端到端导入页\n\n- [ ] 检查同步");
    st.run_import_from_markdown();
    assert_eq!(st.active_page().unwrap().title, "端到端导入页");

    // 一键同步至中继服务
    st.open_import_sync();
    st.sync_endpoint_edit = rune::TextEdit::new(server.endpoint());
    st.sync_token_edit = rune::TextEdit::new("tok-123");
    st.run_sync_now();
    assert!(st.sync_status.as_deref().unwrap().contains("同步完成"));
    assert_eq!(st.sync_pending_count, 0);

    // 浮层渲染验收
    let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
    rt.frame(0.0);
    assert!(rt.find("import-sync-modal").is_some());
    rt.update(|s, _| {
        s.import_sync_open = false;
        s.templates_open = true;
    });
    rt.frame(0.0);
    assert!(rt.find("templates-modal").is_some());

    server.shutdown();
}

#[test]
fn image_block_insert_decode_resize_caption_and_render() {
    use runotion_core::{BlockKind, Id};
    let mut st = AppState::new_in_memory().unwrap();
    let first_id = st.active_blocks[0].id.clone();

    // 1) 通过 `/` 斜杠命令插入空图片块并验收占位卡渲染
    st.slash_menu = Some(crate::state::SlashMenuState {
        block_id: first_id.clone(),
        query: "image".into(),
        selected_idx: 0,
    });
    st.execute_slash_command("image");
    assert!(matches!(
        st.active_blocks.iter().find(|b| b.id == first_id).map(|b| &b.kind),
        Some(BlockKind::Image { url: None, .. })
    ));

    let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
    rt.frame(0.0);
    assert!(rt.find(&format!("img-empty-{first_id}")).is_some());
    assert!(rt.find(&format!("img-pick-{first_id}")).is_some());

    // 2) 生成真实 32x16 PNG 文件并绑定到图片块
    let tmp_png = std::env::temp_dir().join(format!("runotion-img-test-{}.png", Id::new()));
    let rgba = vec![80u8; 32 * 16 * 4];
    let png_bytes = rune::encode_png_rgba8(32, 16, &rgba).unwrap();
    std::fs::write(&tmp_png, png_bytes).unwrap();

    rt.update(|s, _| {
        s.set_block_image_from_path(&first_id, &tmp_png);
        s.set_block_image_width(&first_id, 75);
        if let Some(ed) = s.block_edits.get_mut(&first_id) {
            *ed = rune::TextEdit::new("测试图注");
        }
        s.flush_edits_to_store();
    });
    rt.frame(0.0);

    let img_block = rt
        .state
        .active_blocks
        .iter()
        .find(|b| b.id == first_id)
        .unwrap();
    let stored_rel = match &img_block.kind {
        BlockKind::Image {
            url: Some(rel),
            caption,
            width_pct,
            ..
        } => {
            assert_eq!(caption, "测试图注");
            assert_eq!(*width_pct, 75);
            rel.clone()
        }
        _ => String::new(),
    };
    assert!(!stored_rel.is_empty());
    assert!(rt.find(&format!("img-gpu-{first_id}")).is_some());
    assert!(rt.find(&format!("img-cap-{first_id}")).is_some());

    // 清理测试生成的临时 PNG 与复制进 media 的文件
    let _ = std::fs::remove_file(&tmp_png);
    let copied = crate::resolve_standard_data_dir().join(&stored_rel);
    let _ = std::fs::remove_file(copied);
}

#[test]
fn drag_reorder_blocks_with_indicator_and_undo() {
    use runotion_core::{BlockKind, Id};
    let mut st = AppState::new_in_memory().unwrap();
    st.create_new_page(None);
    let b1 = st.active_blocks[0].id.clone();
    st.insert_block_after(Some(&b1), BlockKind::Paragraph, "第二段");
    let b2 = st.active_blocks[1].id.clone();
    st.insert_block_after(Some(&b2), BlockKind::Paragraph, "第三段");
    let b3 = st.active_blocks[2].id.clone();

    let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
    rt.update(|s, _| {
        s.begin_block_drag(&b3);
        s.update_block_drag_hover(&b1, runotion_core::editor_ops::DropPlacement::Before);
    });
    rt.frame(0.0);
    assert!(rt.find(&format!("blk-wrap-{b1}")).is_some());
    assert!(rt.find(&format!("blk-grip-{b3}")).is_some());

    // 放下：把 b3 拖到 b1 上方
    rt.update(|s, _| {
        assert!(s.reorder_block_by_drop(
            &b3,
            &b1,
            runotion_core::editor_ops::DropPlacement::Before,
        ));
    });
    let ids: Vec<Id> = rt
        .state
        .visible_flat_blocks()
        .into_iter()
        .map(|i| i.block_id)
        .collect();
    assert_eq!(ids, vec![b3.clone(), b1.clone(), b2.clone()]);

    // ⌘Z 单步原子撤销恢复原顺序
    rt.update(|s, _| {
        s.undo();
    });
    let restored_ids: Vec<Id> = rt
        .state
        .visible_flat_blocks()
        .into_iter()
        .map(|i| i.block_id)
        .collect();
    assert_eq!(restored_ids, vec![b1, b2, b3]);
}

#[test]
fn markdown_workspace_folder_export_and_settings_buttons() {
    use runotion_core::Id;
    let mut st = AppState::new_in_memory().unwrap();
    let tmp_parent = std::env::temp_dir().join(format!("runotion-md-exp-{}", Id::new()));
    std::fs::create_dir_all(&tmp_parent).unwrap();

    let report = st.export_markdown_folder(Some(&tmp_parent)).unwrap();
    assert!(report.pages_exported >= 1);
    assert!(report.output_dir.join("INDEX.md").is_file());
    let _ = std::fs::remove_dir_all(&tmp_parent);

    // 验证设置中心「同步与备份」与「AI 引擎」面板均渲染新控件
    st.open_settings(crate::state::SettingsTab::Sync);
    let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
    rt.frame(0.0);
    assert!(rt.find("sync-export-markdown").is_some());

    rt.update(|s, _| s.open_settings(crate::state::SettingsTab::Ai));
    rt.frame(0.0);
    assert!(rt.find("ai-keychain-status").is_some());
}

#[test]
fn sidebar_page_drag_wikilinks_backlinks_and_rich_blocks() {
    use crate::state::drag_reorder::PageDropZone;
    use runotion_core::BlockKind;

    let mut st = AppState::new_in_memory().unwrap();
    // 1) 创建两个新页面，测试侧边栏拖拽嵌套与防环
    st.create_new_page(None);
    let p_alpha = st.active_page_id.clone().unwrap();
    st.title_edit = rune::TextEdit::new("Alpha 规范");
    st.flush_edits_to_store();

    st.create_new_page(None);
    let p_beta = st.active_page_id.clone().unwrap();
    st.title_edit = rune::TextEdit::new("Beta 实现");
    st.flush_edits_to_store();

    // 把 Beta 拖入 Alpha 成为子页面
    assert!(st.reorder_or_nest_page(&p_beta, &p_alpha, PageDropZone::Inside));
    assert_eq!(
        st.pages.iter().find(|p| p.id == p_beta).unwrap().parent_id.as_ref(),
        Some(&p_alpha)
    );
    // 禁止把父页面 Alpha 拖进其子页面 Beta（防循环）
    assert!(!st.reorder_or_nest_page(&p_alpha, &p_beta, PageDropZone::Inside));

    // 2) 在 Beta 中输入 `[[Alpha` 触发双向链接候选，插入 `[[Alpha 规范]]`
    st.select_page(&p_beta);
    let b0 = st.active_blocks[0].id.clone();
    if let Some(ed) = st.block_edits.get_mut(&b0) {
        *ed = rune::TextEdit::new("详见 [[Alpha");
    }
    st.flush_edits_to_store();
    assert!(st.wikilink_menu.is_some());
    assert!(st.filtered_wikilink_candidates().iter().any(|p| p.id == p_alpha));
    st.insert_wikilink_to_page(&p_alpha);
    assert!(st.wikilink_menu.is_none());
    assert!(st.active_blocks[0].content.plain_text().contains("[[Alpha 规范]]"));

    // 切到 Alpha 页：反向链接面板必须自动检出 Beta 实现
    st.select_page(&p_alpha);
    assert!(st.active_backlinks.iter().any(|h| h.source_page_id == p_beta));

    // 3) 插入 SimpleTable / Math / Mermaid 并渲染验收
    let ab0 = st.active_blocks[0].id.clone();
    st.slash_menu = Some(crate::state::SlashMenuState {
        block_id: ab0.clone(),
        query: "table".into(),
        selected_idx: 0,
    });
    st.execute_slash_command("table");
    st.table_add_row(&ab0);
    st.table_add_col(&ab0);
    assert!(matches!(
        st.active_blocks.iter().find(|b| b.id == ab0).map(|b| &b.kind),
        Some(BlockKind::SimpleTable { rows, .. }) if rows.len() == 4 && rows[0].len() == 4
    ));

    st.insert_block_after(
        Some(&ab0),
        BlockKind::Math {
            expression: "E = mc^2".into(),
        },
        "E = mc^2",
    );
    let math_id = st.active_blocks.last().unwrap().id.clone();
    st.insert_block_after(
        Some(&math_id),
        BlockKind::Mermaid {
            source: "flowchart TD\n  A --> B".into(),
        },
        "flowchart TD\n  A --> B",
    );
    let mermaid_id = st.active_blocks.last().unwrap().id.clone();

    let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
    rt.frame(0.0);
    assert!(rt.find("page-backlinks-panel").is_some());
    assert!(rt.find(&format!("tbl-blk-{ab0}")).is_some());
    assert!(rt.find(&format!("math-blk-{math_id}")).is_some());
    assert!(rt.find(&format!("mermaid-blk-{mermaid_id}")).is_some());
}

#[test]
fn inline_format_file_attachment_custom_cover_and_columns_e2e() {
    use runotion_core::{BlockKind, Id, PageCover};

    let mut st = AppState::new_in_memory().unwrap();
    st.create_new_page(None);
    let b0 = st.active_blocks[0].id.clone();

    // 1) 行内富文本格式化与切换剥离
    if let Some(ed) = st.block_edits.get_mut(&b0) {
        *ed = rune::TextEdit::new("核心摘要");
    }
    st.focused_block_id = Some(b0.clone());
    assert!(st.toggle_inline_format("**"));
    assert_eq!(st.active_blocks[0].content.plain_text(), "**核心摘要**");
    assert!(st.toggle_inline_format("**"));
    assert_eq!(st.active_blocks[0].content.plain_text(), "核心摘要");

    // 2) 自定义图片封面（PageCover::File）
    let tmp_cover = std::env::temp_dir().join(format!("runotion-cov-{}.png", Id::new()));
    let png = rune::encode_png_rgba8(16, 16, &vec![120u8; 16 * 16 * 4]).unwrap();
    std::fs::write(&tmp_cover, png).unwrap();
    st.set_active_cover_image(&tmp_cover);
    let cov_fid = match st.active_page().and_then(|p| p.cover.clone()) {
        Some(PageCover::File { file_id, .. }) => Some(file_id),
        _ => None,
    };
    assert!(cov_fid.is_some());

    // 3) 文件附件块（BlockKind::File）
    let tmp_doc = std::env::temp_dir().join(format!("runotion-att-{}.txt", Id::new()));
    std::fs::write(&tmp_doc, b"hello attachment").unwrap();
    let _ = st.insert_file_block_from_path(Some(&b0), &tmp_doc);
    let file_blk = st
        .active_blocks
        .iter()
        .find(|b| matches!(b.kind, BlockKind::File { .. }))
        .unwrap()
        .clone();
    let file_rel = file_blk.content.plain_text();
    assert!(file_rel.starts_with("media/"));

    // 4) `/columns` 双栏并排块
    st.insert_block_after(Some(&file_blk.id), BlockKind::Paragraph, "/columns");
    let col_host = st.active_blocks.last().unwrap().id.clone();
    st.slash_menu = Some(crate::state::SlashMenuState {
        block_id: col_host.clone(),
        query: "columns".into(),
        selected_idx: 0,
    });
    st.execute_slash_command("columns");
    assert!(
        st.active_blocks
            .iter()
            .filter(|b| matches!(b.kind, BlockKind::Column { .. }))
            .count()
            == 2
    );

    let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
    rt.frame(0.0);
    assert!(rt.find("page-cover").is_some());
    assert!(rt.find("inline-fmt-toolbar").is_some());
    assert!(rt.find(&format!("file-blk-{}", file_blk.id)).is_some());
    assert!(rt.find(&format!("col-list-{col_host}")).is_some());

    // 清理临时测试文件与 media 副本
    let _ = std::fs::remove_file(&tmp_cover);
    let _ = std::fs::remove_file(&tmp_doc);
    let _ = std::fs::remove_file(crate::resolve_standard_data_dir().join(&file_rel));
    if let Some(fid) = cov_fid
        && let Some(rel) = crate::state::media::find_cover_file_rel(&fid)
    {
        let _ = std::fs::remove_file(crate::resolve_standard_data_dir().join(rel));
    }
}

#[test]
fn single_page_markdown_export_and_history_rollback_panel() {
    use runotion_core::{BlockKind, Id};

    let mut st = AppState::new_in_memory().unwrap();
    st.create_new_page(None);
    st.title_edit = rune::TextEdit::new("第6批单页导出");
    let b0 = st.active_blocks[0].id.clone();
    if let Some(ed) = st.block_edits.get_mut(&b0) {
        *ed = rune::TextEdit::new("初始正文");
    }
    st.flush_edits_to_store();

    // 1) 单页 Markdown 渲染与导出 .md 文件
    let md = st.active_page_markdown().unwrap();
    assert!(md.contains("# 第6批单页导出"));
    assert!(md.contains("初始正文"));

    let tmp_dir = std::env::temp_dir().join(format!("runotion-single-md-{}", Id::new()));
    let exported = st.export_active_page_markdown(Some(&tmp_dir)).unwrap();
    assert!(exported.is_file());
    let saved = std::fs::read_to_string(&exported).unwrap();
    assert!(saved.contains("初始正文"));
    let _ = std::fs::remove_dir_all(&tmp_dir);

    // 2) 产生一条可追溯的事务记录，打开可视化版本历史面板并验证 `•••` 浮层按钮
    let n0 = st.active_blocks.len();
    st.insert_block_after(Some(&b0), BlockKind::Todo { checked: false }, "待回滚项");
    assert_eq!(st.active_blocks.len(), n0 + 1);

    st.style_popover_open = true;
    let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
    rt.frame(0.0);
    assert!(rt.find("opt-copy-page-md").is_some());
    assert!(rt.find("opt-export-page-md").is_some());
    assert!(rt.find("opt-open-history").is_some());

    // 点击打开历史版本回滚面板
    rt.click("opt-open-history");
    rt.frame(0.0);
    assert!(rt.state.history_open);
    assert!(rt.find("history-modal").is_some());
    let latest_tx_id = rt.state.recent_tx_records[0].0.id.clone();
    assert!(rt.find(&format!("hist-restore-{latest_tx_id}")).is_some());

    // 点击一键回滚至此变更前
    rt.click(&format!("hist-restore-{latest_tx_id}"));
    rt.frame(0.0);
    assert_eq!(rt.state.active_blocks.len(), n0);
}

#[test]
fn toc_outline_markdown_paste_split_and_mobile_sheet_parity() {
    use runotion_core::BlockKind;

    let mut st = AppState::new_in_memory().unwrap();
    st.create_new_page(None);
    let b0 = st.active_blocks[0].id.clone();

    // 1) 多行 Markdown 粘贴自动拆块（单行不拆，多行拆成标题+待办+段落并支持单步撤销）
    assert!(!st.paste_markdown_into_block(&b0, "单行普通文本"));
    let md_clip = "# 一级章节\n## 二级细节\n- [ ] 待办任务\n普通正文";
    assert!(st.paste_markdown_into_block(&b0, md_clip));
    assert_eq!(st.active_blocks.len(), 4);
    assert!(matches!(
        st.active_blocks[0].kind,
        BlockKind::Heading { level: 1 }
    ));
    assert!(matches!(
        st.active_blocks[1].kind,
        BlockKind::Heading { level: 2 }
    ));
    let h2_id = st.active_blocks[1].id.clone();

    // 2) 插入 `/toc` 目录块并验证顶栏目录浮层 + 点击跳转聚焦目标标题
    let last_id = st.active_blocks.last().unwrap().id.clone();
    st.insert_block_after(Some(&last_id), BlockKind::Paragraph, "/toc");
    let toc_id = st.active_blocks.last().unwrap().id.clone();
    st.slash_menu = Some(crate::state::SlashMenuState {
        block_id: toc_id.clone(),
        query: "toc".into(),
        selected_idx: 0,
    });
    st.execute_slash_command("toc");
    assert!(matches!(
        st.active_blocks.iter().find(|b| b.id == toc_id).map(|b| &b.kind),
        Some(BlockKind::TableOfContents)
    ));

    let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
    rt.frame(0.0);
    assert!(rt.find(&format!("toc-blk-{toc_id}")).is_some());
    assert!(rt.find(&format!("toc-item-{toc_id}-{h2_id}")).is_some());
    assert!(rt.find("top-toc-btn").is_some());

    // 点击顶栏目录按钮打开浮动目录并点击跳转至二级标题
    rt.click("top-toc-btn");
    rt.frame(0.0);
    assert!(rt.state.toc_open);
    assert!(rt.find("page-toc-popover").is_some());
    rt.click(&format!("toc-pop-{h2_id}"));
    rt.frame(0.0);
    assert!(!rt.state.toc_open);
    assert_eq!(rt.state.focused_block_id.as_ref(), Some(&h2_id));

    // 3) 移动端 `•••` 底部抽屉同步渲染复制/导出单页 Markdown 与版本历史入口
    let mut mob_st = AppState::new_in_memory().unwrap();
    mob_st.nav_view = NavView::Page;
    mob_st.style_popover_open = true;
    let mut mob_rt = Runtime::new(mob_st, view::root_view, (390.0, 844.0), Env::new(false, 1.0));
    mob_rt.frame(0.0);
    assert!(mob_rt.find("mob-opt-copy-md").is_some());
    assert!(mob_rt.find("mob-opt-export-md").is_some());
    assert!(mob_rt.find("mob-opt-history").is_some());
}
