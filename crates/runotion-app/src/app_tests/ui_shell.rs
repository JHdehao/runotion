//! 界面壳层、渲染、响应式布局与菜单交互测试（从 `app_tests.rs` 拆出）

use crate::*;
use crate::state::{AiPanelMode, NavView};
use rune::{Env, Runtime};
use runotion_core::Store;

#[test]
fn headless_desktop_and_mobile_render_clean() {
    // 1. 桌面默认纸白主题渲染
    let st1 = AppState::new_in_memory().unwrap();
    let mut rt = Runtime::new(st1, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
    rt.frame(0.0);
    assert!(rt.find("sidebar-shell").is_some());
    assert!(rt.find("page-title-input").is_some());
    assert!(rt.find("ai-fab").is_some());
    assert!(rt.find("nav-settings").is_some());

    // 2. 打开 Inline AI 紫光 Diff 预览 + 右侧并排 AI 助手
    let mut st2 = AppState::new_in_memory().unwrap();
    let first_bid = st2.active_blocks[0].id.clone();
    st2.open_inline_ai(&first_bid, "总结当前页");
    st2.trigger_inline_ai_preview(Some("提炼核心要点"));
    st2.ai_mode = AiPanelMode::SidePanel;
    st2.send_ai_chat(Some("Runotion"));
    let mut rt2 = Runtime::new(st2, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
    rt2.frame(0.0);
    assert!(rt2.find("inline-ai-bar").is_some());
    assert!(rt2.find("ai-accept").is_some());
    assert!(rt2.find("ai-side-drawer").is_some());
    assert!(rt2.find("ai-new-thread").is_some());
    assert!(rt2.find("ai-settings-btn").is_some());

    // 3. 移动端 iPhone 视口（390x844 + safe_area）渲染：Notion iOS 原生主页 + 阅读态无双层工具条 + 键盘态自动避让
    let mut st3 = AppState::new_in_memory().unwrap();
    st3.nav_view = NavView::Home;
    let mut mob = Runtime::new(st3, view::root_view, (390.0, 844.0), Env::new(false, 1.0));
    mob.set_safe_area([59.0, 0.0, 34.0, 0.0]);
    mob.frame(0.0);
    assert!(mob.find("mob-home-header").is_some());
    assert!(mob.find("mob-home-search").is_some());
    assert!(mob.find("mob-sec-private").is_some());
    assert!(mob.find("mobile-tab-bar").is_some());

    // 切入页面详情页：阅读态不显示 mobile-kb-bar（避免双层底栏）
    mob.update(|st, _| st.nav_view = NavView::Page);
    mob.frame(0.0);
    assert!(mob.find("mobile-tab-bar").is_some());
    assert!(mob.find("mobile-kb-bar").is_none());

    // 聚焦正文块进入编辑态：mobile-kb-bar 出现
    mob.update(|st, _| {
        if let Some(bid) = st.active_blocks.first().map(|b| b.id.clone())
            && let Some(e) = st.block_edits.get_mut(&bid)
        {
            e.focused = true;
        }
    });
    mob.frame(0.0);
    assert!(mob.find("mobile-kb-bar").is_some());
}

#[test]
fn i18n_toggle_and_release_readiness() {
    use crate::i18n::Locale;
    use crate::state::{PREF_AUTO_SYNC, PREF_LOCALE};

    // 1. 默认语言中文 → 从统一设置切英文并持久化，且不在界面塞多余 toast 标识
    let dir = std::env::temp_dir().join(format!(
        "runotion-i18n-test-{}",
        std::process::id()
    ));
    let _ = std::fs::create_dir_all(&dir);
    let db = dir.join("runotion.db");
    let _ = std::fs::remove_file(&db);

    let st = AppState::open_file(&db).unwrap();
    assert_eq!(st.locale, Locale::ZhCn);
    let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
    rt.frame(0.0);
    rt.click("nav-settings");
    assert!(rt.find("st-lang-en").is_some());
    rt.click("st-lang-en");
    assert_eq!(rt.state.locale, Locale::EnUs);
    assert!(rt.state.status_toast.is_none());
    rt.click("settings-hub-close");
    rt.frame(0.0);
    let texts: Vec<String> = rt.elements().into_iter().filter_map(|e| e.text).collect();
    for needle in ["Search", "Home", "Private", "Settings"] {
        assert!(
            texts.iter().any(|t| t.contains(needle)),
            "English UI should contain {needle}"
        );
    }
    assert_eq!(
        rt.state
            .store
            .get_pref(PREF_LOCALE)
            .unwrap()
            .as_deref(),
        Some("en-US")
    );
    rt.update(|s, _| s.toggle_auto_sync());
    assert!(rt.state.auto_sync_enabled);
    assert!(rt.state.status_toast.is_none());
    drop(rt);

    // 模拟重启重建状态：语言与自动同步偏好从 SQLite 恢复
    let reopened = AppState::open_file(&db).unwrap();
    assert_eq!(reopened.locale, Locale::EnUs);
    assert!(reopened.auto_sync_enabled);
    let mut rt2 = Runtime::new(reopened, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
    rt2.frame(0.0);
    rt2.click("nav-settings");
    rt2.click("st-lang-zh");
    assert_eq!(rt2.state.locale, Locale::ZhCn);
    assert_eq!(
        rt2.state
            .store
            .get_pref(PREF_LOCALE)
            .unwrap()
            .as_deref(),
        Some("zh-CN")
    );
    drop(rt2);

    // 2. 跨平台标准数据目录非空
    let std_dir = resolve_standard_data_dir();
    assert!(!std_dir.as_os_str().is_empty());

    // 3. 自动同步开关持久化 + 本地 JSON 备份导出
    let mut st2 = AppState::new_in_memory().unwrap();
    assert!(!st2.auto_sync_enabled);
    st2.toggle_auto_sync();
    assert!(st2.auto_sync_enabled);
    assert_eq!(
        st2.store.get_pref(PREF_AUTO_SYNC).unwrap().as_deref(),
        Some("1")
    );
    let backup_path = st2.export_local_backup().unwrap();
    assert!(backup_path.exists());
    let raw = std::fs::read_to_string(&backup_path).unwrap();
    assert!(!raw.is_empty());
    let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert!(
        parsed
            .get("pages")
            .and_then(|p| p.as_array())
            .is_some_and(|arr| !arr.is_empty())
    );
    let _ = std::fs::remove_file(&backup_path);
    if let Some(parent) = backup_path.parent() {
        let _ = std::fs::remove_dir(parent);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sidebar_sections_collapse_and_expand_persist() {
    let mut st = AppState::new_in_memory().unwrap();
    if st.favorites.is_empty() {
        let pid = st.active_page_id.clone().unwrap();
        st.toggle_favorite_page(&pid);
    }
    assert!(!st.favorites.is_empty());
    let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
    rt.frame(0.0);

    assert!(!rt.state.sidebar_prefs.recent_collapsed);
    assert!(!rt.state.sidebar_prefs.favorites_collapsed);
    assert!(!rt.state.sidebar_prefs.private_collapsed);

    // 桌面端平时隐藏折叠符号，全侧栏不出现实心 ▸/▾
    let texts_idle: Vec<String> = rt.elements().into_iter().filter_map(|e| e.text).collect();
    assert!(!texts_idle.iter().any(|t| t == "▸" || t == "▾" || t == ">" || t == "∨"));
    assert!(rt.find("sb-recent-chev-expanded").is_none());
    assert!(rt.find("sb-recent-chev-collapsed").is_none());

    // 悬停最近标题行后浮现矢量空心 ∨，点击折叠变为 >
    rt.update(|s, _| s.hovered_sidebar_row = Some("sb-recent-head".to_string()));
    rt.frame(0.0);
    assert!(rt.find("sb-recent-chev-expanded").is_some());

    // 点击「最近」「收藏」「私人空间」标题栏折叠
    rt.click("sb-recent-head");
    assert!(rt.state.sidebar_prefs.recent_collapsed);
    assert!(rt.find("sb-recent-chev-collapsed").is_some());
    rt.click("sb-fav-head");
    assert!(rt.state.sidebar_prefs.favorites_collapsed);
    rt.click("sb-private-head");
    assert!(rt.state.sidebar_prefs.private_collapsed);

    // 再次点击展开
    rt.click("sb-recent-head");
    assert!(!rt.state.sidebar_prefs.recent_collapsed);
    rt.click("sb-fav-head");
    assert!(!rt.state.sidebar_prefs.favorites_collapsed);
    rt.click("sb-private-head");
    assert!(!rt.state.sidebar_prefs.private_collapsed);
}

#[test]
fn mobile_more_sheets_open_and_have_visible_rect() {
    let rect_of = |rt: &Runtime<AppState>, key: &str| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .map(|e| e.rect)
    };

    // 1) 手机首页点击列表行右侧 `•••`
    let mut st = AppState::new_in_memory().unwrap();
    st.nav_view = NavView::Home;
    let first_pid = st.pages[0].id.clone();
    let mut rt = Runtime::new(st, view::root_view, (390.0, 844.0), Env::new(false, 1.0));
    rt.frame(0.0);

    let more_key = format!("mob-tree-more-{first_pid}");
    eprintln!("mob-tree-more rect: {:?}", rect_of(&rt, &more_key));
    rt.click(&more_key);
    rt.frame(0.0);
    eprintln!(
        "after click mob-tree-more: nav_view={:?} page_menu={} menu_rect={:?} backdrop_rect={:?}",
        rt.state.nav_view,
        rt.state.page_menu.is_some(),
        rect_of(&rt, "page-context-menu"),
        rect_of(&rt, "page-menu-backdrop"),
    );

    // 2) 手机详情页点击右上角 `•••`
    let mut st2 = AppState::new_in_memory().unwrap();
    st2.nav_view = NavView::Page;
    let mut rt2 = Runtime::new(st2, view::root_view, (390.0, 844.0), Env::new(false, 1.0));
    rt2.frame(0.0);

    eprintln!("top-more rect: {:?}", rect_of(&rt2, "top-more"));
    rt2.click("top-more");
    rt2.frame(0.0);
    eprintln!(
        "after click top-more: style_popover_open={} popover_rect={:?} backdrop_rect={:?}",
        rt2.state.style_popover_open,
        rect_of(&rt2, "style-popover"),
        rect_of(&rt2, "style-sheet-backdrop"),
    );

    assert_eq!(rt.state.nav_view, NavView::Home);
    assert!(rt.state.page_menu.is_some());
    let pm_rect = rect_of(&rt, "page-context-menu").expect("page-context-menu visible");
    assert!(
        pm_rect[1] < 500.0 && pm_rect[3] > 300.0 && pm_rect[2] >= 380.0,
        "pm_rect={pm_rect:?}"
    );
    let pm_scroll = rect_of(&rt, "page-menu-scroll").expect("page-menu-scroll visible");
    assert!(pm_scroll[3] > 280.0, "pm_scroll={pm_scroll:?}");

    assert!(rt2.state.style_popover_open);
    let sp_rect = rect_of(&rt2, "style-popover").expect("style-popover visible");
    assert!(
        sp_rect[1] < 600.0 && sp_rect[3] > 240.0 && sp_rect[2] >= 380.0,
        "sp_rect={sp_rect:?}"
    );
}

#[test]
fn ephemeral_blank_new_page_auto_discarded_when_unedited() {
    let st = AppState::new_in_memory().unwrap();
    let orig_pages = st.pages.len();
    let orig_tabs = st.tabs.len();
    let orig_tab_id = st.active_tab_id.clone().unwrap();
    let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
    rt.frame(0.0);

    // 1) 点击新建页面但不写任何内容，切回原标签页 → 自动销毁空页与空标签页
    rt.click("sb-new-page");
    let blank_id = rt.state.active_page_id.clone().unwrap();
    assert_eq!(rt.state.ephemeral_blank_page_id.as_ref(), Some(&blank_id));
    assert_eq!(rt.state.tabs.len(), orig_tabs + 1);

    // 连续再点一次新建页面：直接复用当前空白草稿，不叠出第三个标签页
    rt.click("sb-new-page");
    assert_eq!(rt.state.tabs.len(), orig_tabs + 1);
    assert_eq!(rt.state.active_page_id.as_ref(), Some(&blank_id));

    // 什么都不写，切回原标签页 → 空标签页与空页面同时自动销毁，不占任何空间
    rt.click(&format!("tab-item-{orig_tab_id}"));
    assert_eq!(rt.state.tabs.len(), orig_tabs);
    assert_eq!(rt.state.pages.len(), orig_pages);
    assert!(rt.state.ephemeral_blank_page_id.is_none());
    assert!(!rt.state.pages.iter().any(|p| p.id == blank_id));

    // 2) 新建页面后写入内容再切走 → 正式保留为新标签页与正式页面
    rt.click("sb-new-page");
    let real_id = rt.state.active_page_id.clone().unwrap();
    rt.update(|s, _| {
        s.title_edit = rune::TextEdit::new("今天的工作计划");
        s.flush_edits_to_store();
    });
    assert!(rt.state.ephemeral_blank_page_id.is_none());
    rt.click(&format!("tab-item-{orig_tab_id}"));
    assert_eq!(rt.state.tabs.len(), orig_tabs + 1);
    assert_eq!(rt.state.pages.len(), orig_pages + 1);
    assert!(rt.state.pages.iter().any(|p| p.id == real_id));

    // 3) 移动端点击底部「新建」，没写字直接点返回主页 → 自动回收空页面，不留空条目
    let mut st_mob = AppState::new_in_memory().unwrap();
    st_mob.nav_view = NavView::Home;
    let mob_orig_pages = st_mob.pages.len();
    let mut rt_mob = Runtime::new(st_mob, view::root_view, (390.0, 844.0), Env::new(false, 1.0));
    rt_mob.frame(0.0);
    rt_mob.click("mt-new");
    assert_eq!(rt_mob.state.nav_view, NavView::Page);
    assert!(rt_mob.state.ephemeral_blank_page_id.is_some());
    rt_mob.click("top-open-sb");
    assert_eq!(rt_mob.state.nav_view, NavView::Home);
    assert_eq!(rt_mob.state.pages.len(), mob_orig_pages);
    assert!(rt_mob.state.ephemeral_blank_page_id.is_none());
}

#[test]
fn trash_permanent_delete_requires_inline_confirmation() {
    let mut st = AppState::new_in_memory().unwrap();
    let pid = st.pages[0].id.clone();
    st.trash_page(&pid);
    assert!(st.trash.iter().any(|p| p.id == pid));
    st.trash_open = true;
    let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
    rt.frame(0.0);

    // 首次点击只进入确认态，不得立即物理删除
    rt.click(&format!("tr-del-{pid}"));
    rt.frame(0.0);
    assert!(rt.state.trash.iter().any(|p| p.id == pid));
    assert_eq!(rt.state.trash_confirm_id.as_ref(), Some(&pid));
    assert!(rt.find(&format!("tr-del-confirm-{pid}")).is_some());

    // 取消后恢复原样
    rt.click(&format!("tr-del-cancel-{pid}"));
    rt.frame(0.0);
    assert!(rt.state.trash_confirm_id.is_none());
    assert!(rt.state.trash.iter().any(|p| p.id == pid));

    // 再次点击并在确认按钮上二次确认后才真正永久删除
    rt.click(&format!("tr-del-{pid}"));
    rt.frame(0.0);
    rt.click(&format!("tr-del-confirm-{pid}"));
    rt.frame(0.0);
    assert!(!rt.state.trash.iter().any(|p| p.id == pid));
    assert!(rt.state.trash_confirm_id.is_none());
}

#[test]
fn stale_menus_do_not_swallow_keys_and_both_menus_are_exclusive() {
    use crate::state::SlashMenuState;
    use rune::{Key, KeyEvent, Mods};

    // `/[[` 同时命中时只保留 wikilink 菜单，避免斜杠菜单常显却不可导航
    let mut st = AppState::new_in_memory().unwrap();
    let bid = st.active_blocks[0].id.clone();
    if let Some(ed) = st.block_edits.get_mut(&bid) {
        *ed = rune::TextEdit::new("/[[A");
        ed.focused = true;
    }
    st.focused_block_id = Some(bid.clone());
    st.flush_edits_to_store();
    assert!(st.wikilink_menu.is_some());
    assert!(st.slash_menu.is_none());

    // 菜单打开后焦点切到标题框：按键不得再触发旧块菜单，且过期菜单被清理
    let mut st = AppState::new_in_memory().unwrap();
    let bid = st.active_blocks[0].id.clone();
    if let Some(ed) = st.block_edits.get_mut(&bid) {
        ed.focused = true;
    }
    st.focused_block_id = Some(bid.clone());
    st.slash_menu = Some(SlashMenuState {
        block_id: bid,
        query: String::new(),
        selected_idx: 0,
    });
    st.title_edit.focused = true;
    let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
    rt.frame(0.0);
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.slash_menu.is_none());
    assert!(rt.state.inline_ai.is_none());
}
