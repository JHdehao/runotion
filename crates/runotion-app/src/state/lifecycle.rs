//! 应用初始化、页面打开与侧栏重载（从 `state/mod.rs` 拆出）

use super::*;

/// 读取偏好 JSON/文本；读库错误记入 `errors` 并退回默认值，避免瞬时错误被静默忽略
fn load_pref<T: Default>(
    store: &SqliteStore,
    key: &str,
    errors: &mut Vec<String>,
    parse: impl FnOnce(&str) -> Option<T>,
) -> T {
    match store.get_pref(key) {
        Ok(Some(raw)) => parse(&raw).unwrap_or_default(),
        Ok(None) => T::default(),
        Err(e) => {
            errors.push(format!("{key}: {e}"));
            T::default()
        }
    }
}

impl AppState {
    /// 打开本地数据库；打开失败直接返回错误，由调用方/入口决定如何退出，绝不静默切换到易失内存库
    pub fn open_file(db_path: impl AsRef<Path>) -> Result<Self, String> {
        let path = db_path.as_ref();
        let store = SqliteStore::open(path, "desktop-local").map_err(|e| {
            format!("无法打开本地数据库（{}）：{e}", path.display())
        })?;
        Ok(Self::from_store(store))
    }

    /// 内存库 = 测试 / 截图场景：AI 走离线回放引擎（同一条 AG-UI 事件归约链路，零网络）
    pub fn new_in_memory() -> Result<Self, String> {
        let store = SqliteStore::open_in_memory("mem-local")
            .map_err(|e| format!("无法打开内存数据库：{e}"))?;
        let mut st = Self::from_store(store);
        st.ai = AiRuntime::offline_demo();
        Ok(st)
    }

    pub fn welcome_ai_message() -> AiChatMessage {
        AiChatMessage {
            role: "assistant",
            text: "你好，我是 Runotion 内置 AI。我可以总结当前页面、按自然语言改写段落、检索全库知识，也可以直接帮你规划页面结构。".to_string(),
            tool_steps: Vec::new(),
            tools_expanded: false,
            citation_page_ids: Vec::new(),
            streaming: false,
        }
    }

    pub(super) fn from_store(store: SqliteStore) -> Self {
        let mut load_errors: Vec<String> = Vec::new();
        let pages = match store.seed_welcome_if_empty() {
            Ok(v) => v,
            Err(e) => {
                load_errors.push(format!("welcome: {e}"));
                Vec::new()
            }
        };
        let favorites = match store.list_favorites() {
            Ok(v) => v,
            Err(e) => {
                load_errors.push(format!("favorites: {e}"));
                Vec::new()
            }
        };
        let trash = match store.list_trash() {
            Ok(v) => v,
            Err(e) => {
                load_errors.push(format!("trash: {e}"));
                Vec::new()
            }
        };
        let ai_threads = match store.list_ai_threads(30) {
            Ok(v) => v,
            Err(e) => {
                load_errors.push(format!("ai_threads: {e}"));
                Vec::new()
            }
        };
        let ai = AiRuntime::from_store_and_env(&store);
        let ai_settings = AiSettingsDraft::from_route(&ai.route, ai.allow_writes);
        let sync_config: SyncConfig = load_pref(
            &store,
            PREF_SYNC_CONFIG,
            &mut load_errors,
            |raw| serde_json::from_str::<SyncConfig>(raw).ok(),
        );
        let sync_endpoint_edit = TextEdit::new(&sync_config.endpoint);
        // 不预填已保存 Token，留空保存时沿用旧值，避免明文裸露与误改
        let sync_token_edit = TextEdit::new("");
        let sync_pending_count = match store.list_pending_sync_ops(500) {
            Ok(v) => v.len(),
            Err(e) => {
                load_errors.push(format!("sync_pending: {e}"));
                0
            }
        };
        let auto_sync_enabled = load_pref(&store, PREF_AUTO_SYNC, &mut load_errors, |raw| {
            Some(matches!(raw.trim().trim_matches('"'), "1" | "true"))
        });
        let locale = load_pref(&store, PREF_LOCALE, &mut load_errors, |raw| {
            Locale::from_pref(raw)
        });
        let sidebar_prefs: SidebarPrefs = load_pref(
            &store,
            PREF_SIDEBAR_PREFS,
            &mut load_errors,
            |raw| serde_json::from_str::<SidebarPrefs>(raw).ok(),
        );
        let panel_widths_loaded: [f32; 3] = load_pref(
            &store,
            PREF_PANEL_WIDTHS,
            &mut load_errors,
            |raw| serde_json::from_str::<[f32; 3]>(raw).ok(),
        );
        let panel_widths = if panel_widths_loaded.iter().all(|v| *v == 0.0) {
            [368.0, 232.0, 520.0]
        } else {
            panel_widths_loaded
        };
        let offline_pinned_pages: HashSet<Id> = load_pref(
            &store,
            PREF_OFFLINE_PINNED,
            &mut load_errors,
            |raw| serde_json::from_str::<Vec<String>>(raw).ok(),
        )
        .into_iter()
        .map(Id::from_raw)
        .collect();
        let wiki_pages: HashSet<Id> = load_pref(
            &store,
            PREF_WIKI_PAGES,
            &mut load_errors,
            |raw| serde_json::from_str::<Vec<String>>(raw).ok(),
        )
        .into_iter()
        .map(Id::from_raw)
        .collect();
        let persisted_recent: Vec<Id> = load_pref(
            &store,
            PREF_RECENT_PAGES,
            &mut load_errors,
            |raw| serde_json::from_str::<Vec<String>>(raw).ok(),
        )
        .into_iter()
        .map(Id::from_raw)
        .filter(|id| pages.iter().any(|p| &p.id == id))
        .take(MAX_RECENT_PAGES_CAP)
        .collect();
        let theme_mode = load_pref(&store, super::PREF_THEME_MODE, &mut load_errors, |raw| {
            ThemeMode::from_code(raw)
        });
        let first_id = pages.first().map(|p| p.id.clone());

        let mut st = Self {
            store: Arc::new(store),
            pages,
            favorites,
            trash,
            nav_view: NavView::Page,
            active_page_id: None,
            tabs: Vec::new(),
            active_tab_id: None,
            hovered_tab_id: None,
            nav_history: Vec::new(),
            nav_history_idx: 0,
            active_blocks: Vec::new(),
            title_edit: TextEdit::new(""),
            block_edits: HashMap::new(),
            image_path_edits: HashMap::new(),
            table_cell_edits: HashMap::new(),
            image_cache: HashMap::new(),
            focused_block_id: None,
            hovered_block_id: None,
            dragging_block_id: None,
            drag_drop_target: None,
            dragging_page_id: None,
            page_drop_target: None,
            wikilink_menu: None,
            active_backlinks: Vec::new(),
            backlink_index: None,
            backlinks_open: true,
            hovered_sidebar_row: None,
            hovered_private_header: false,
            hovered_ai_thread_id: None,
            theme_mode,
            sidebar_open: true,
            mobile_drawer_open: false,
            sidebar_width: sidebar_prefs.width.clamp(180.0, 380.0),
            ai_panel_width: panel_widths[0].clamp(300.0, 560.0),
            ai_threads_width: panel_widths[1].clamp(180.0, 340.0),
            page_peek_width: panel_widths[2].clamp(360.0, 780.0),
            resizing_panel: false,
            expanded_pages: HashSet::new(),
            recent_page_ids: persisted_recent,
            ephemeral_blank_page_id: None,
            settings_open: false,
            settings_tab: SettingsTab::General,
            sidebar_prefs,
            sidebar_custom_open: false,
            new_section_name: TextEdit::new(""),
            page_menu: None,
            offline_pinned_pages,
            wiki_pages,
            page_peek: None,
            slash_menu: None,
            block_menu_id: None,
            style_popover_open: false,
            toc_open: false,
            trash_open: false,
            trash_confirm_id: None,
            history_open: false,
            recent_tx_records: Vec::new(),
            discarded_tx_ids: HashSet::new(),
            palette_open: false,
            palette_query: TextEdit::new(""),
            palette_hits: Vec::new(),
            palette_idx: 0,
            ai_mode: AiPanelMode::Closed,
            ai_scope: AiScope::CurrentPage,
            ai_input: TextEdit::new(""),
            ai_messages: vec![Self::welcome_ai_message()],
            ai_threads,
            ai_thread_persisted: false,
            ai_threads_drawer_open: false,
            ai_threads_sidebar_open: true,
            ai_settings_open: false,
            ai_settings,
            ai_model_picker_open: false,
            ai_attachments: Vec::new(),
            inline_ai: None,
            ai,
            db_views: Vec::new(),
            active_db_view_id: None,
            db_query: None,
            inline_db_queries: HashMap::new(),
            db_table_row_limit: 100,
            db_search: TextEdit::new(""),
            db_filter_status: None,
            db_sort_asc: None,
            db_sort_prop_id: None,
            db_cal_year: 2026,
            db_cal_month: 12,
            db_add_prop_open: false,
            db_new_prop_name: TextEdit::new(""),
            dragging_db_card_id: None,
            db_board_hover_lane: None,
            row_peek: None,
            templates_open: false,
            import_sync_open: false,
            import_path_edit: TextEdit::new(""),
            import_md_edit: TextEdit::new(""),
            import_status: None,
            sync_config,
            sync_endpoint_edit,
            sync_token_edit,
            sync_token_revealed: false,
            ai_key_revealed: false,
            sync_status: None,
            sync_pending_count,
            sync_in_progress: false,
            auto_sync_enabled,
            last_sync_ms: None,
            locale,
            status_toast: None,
            mcp_endpoint: None,
        };
        if !load_errors.is_empty() {
            let detail = load_errors.join("；");
            st.status_toast = Some(match st.locale {
                Locale::ZhCn => format!("启动时部分数据读取失败：{detail}"),
                Locale::EnUs => format!("Some workspace data failed to load at startup: {detail}"),
            });
        }

        if let Some(pid) = first_id {
            st.select_page(&pid);
            // iOS 手机端首屏落 Notion iOS 一级「主页（工作区目录）」，点页面再推入详情页
            #[cfg(target_os = "ios")]
            {
                st.nav_view = NavView::Home;
            }
        } else {
            let tab = WorkspaceTab {
                id: Id::new(),
                target: TabTarget::Home,
            };
            st.active_tab_id = Some(tab.id.clone());
            st.tabs.push(tab);
            st.nav_view = NavView::Home;
            st.nav_history.push(TabTarget::Home);
            st.nav_history_idx = 0;
        }
        st
    }

    pub fn reload_sidebar(&mut self) {
        self.backlink_index = None;
        // 读取失败时保留上一份列表，避免瞬时 DB 错误把 recent / 侧栏自定义分组与标签页清空
        if let Ok(pages) = self.store.list_all_active_pages() {
            self.pages = pages;
        }
        if let Ok(favorites) = self.store.list_favorites() {
            self.favorites = favorites;
        }
        if let Ok(trash) = self.store.list_trash() {
            self.trash = trash;
        }
        self.recent_page_ids
            .retain(|id| self.pages.iter().any(|p| &p.id == id));
        for sec in &mut self.sidebar_prefs.custom_sections {
            sec.page_ids
                .retain(|raw| self.pages.iter().any(|p| p.id.as_str() == raw));
        }
        self.tabs.retain(|tab| match &tab.target {
            TabTarget::Page(pid) => self.pages.iter().any(|p| &p.id == pid),
            TabTarget::Home | TabTarget::AiHome => true,
        });
        if self.tabs.is_empty() {
            let fallback = self
                .pages
                .first()
                .map(|p| TabTarget::Page(p.id.clone()))
                .unwrap_or(TabTarget::Home);
            let tab = WorkspaceTab {
                id: Id::new(),
                target: fallback,
            };
            self.active_tab_id = Some(tab.id.clone());
            self.tabs.push(tab);
        } else if !self
            .active_tab_id
            .as_ref()
            .is_some_and(|aid| self.tabs.iter().any(|t| &t.id == aid))
        {
            self.active_tab_id = self.tabs.first().map(|t| t.id.clone());
        }
    }

}
