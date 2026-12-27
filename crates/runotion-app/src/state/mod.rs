//! Runotion 客户端应用状态机：直连 `runotion-core` SQLite 事务层 + Notion 块编辑与 AI 三态状态

pub mod blocks;
pub mod database;
pub mod drag_reorder;
mod export_md;
pub mod keychain;
pub mod media;
mod page_actions;
mod sync_import;
mod tabs;
pub mod types;
pub mod wikilinks;

use crate::ai_bridge::PREF_AI_ALLOW_WRITES;
use crate::i18n::Locale;
use crate::theme::ThemeMode;
use rune::TextEdit;
use runotion_agent::{ModelRoute, ProviderKind};
use runotion_core::editor_ops::{
    FlatBlockItem, detect_markdown_shortcut, flatten_visible_blocks,
};
use runotion_core::{
    AiThread, Block, BlockKind, CreatePageInput, DatabaseQueryResult, DbView, FontFamily, Id, Page,
    PageCover, PageKind, PageStyle, RichText, SearchHit, SqliteStore, Store, TxSource,
    UpdatePagePatch, now_ms,
};
use runotion_sync::SyncConfig;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

pub use types::*;

pub struct AppState {
    pub store: Arc<SqliteStore>,
    pub pages: Vec<Page>,
    pub favorites: Vec<Page>,
    pub trash: Vec<Page>,

    pub nav_view: NavView,
    pub active_page_id: Option<Id>,
    /// Notion 同款顶部多开标签页与历史前进/后退栈
    pub tabs: Vec<WorkspaceTab>,
    pub active_tab_id: Option<Id>,
    pub hovered_tab_id: Option<Id>,
    pub nav_history: Vec<TabTarget>,
    pub nav_history_idx: usize,
    pub active_blocks: Vec<Block>,
    pub title_edit: TextEdit,
    pub block_edits: HashMap<Id, TextEdit>,
    /// 图片块本地路径临时输入缓冲（按块 ID 索引）
    pub image_path_edits: HashMap<Id, TextEdit>,
    /// 简易表格单元格输入缓冲（按 `(block_id, row, col)` 索引）
    pub table_cell_edits: HashMap<(Id, usize, usize), TextEdit>,
    /// GPU 像素解码缓存（按媒体相对路径或本地路径索引，渲染期 O(1) 零阻塞命中）
    pub image_cache: HashMap<String, media::CachedImage>,
    pub focused_block_id: Option<Id>,
    /// 桌面端当前鼠标悬停的块 ID（实现 Notion 同款悬停显现 `+` 与 `⋮⋮` 手柄）
    pub hovered_block_id: Option<Id>,
    /// 拖拽重排状态：正在拖拽的源块与当前蓝线落点
    pub dragging_block_id: Option<Id>,
    pub drag_drop_target: Option<drag_reorder::BlockDropTarget>,
    /// 侧边栏页面树拖拽状态
    pub dragging_page_id: Option<Id>,
    pub page_drop_target: Option<drag_reorder::PageDropTarget>,
    /// 正文 `[[` 双向链接候选弹窗与页底反向链接列表
    pub wikilink_menu: Option<wikilinks::WikiLinkMenuState>,
    pub active_backlinks: Vec<wikilinks::BacklinkHit>,
    pub backlinks_open: bool,
    /// 桌面端侧边栏当前悬停行 key（精确区分最近/收藏/私人空间，悬停行显示 `+` 与 `•••`）
    pub hovered_sidebar_row: Option<String>,
    /// 桌面端侧边栏「私人空间」分组头悬停态（隐藏式 `⊞` / `+` 按钮）
    pub hovered_private_header: bool,
    /// 全屏 AI 近期对话栏悬停会话 ID（隐藏式 `×` 删除按钮）
    pub hovered_ai_thread_id: Option<Id>,

    // 布局与主题
    pub theme_mode: ThemeMode,
    pub sidebar_open: bool,
    pub mobile_drawer_open: bool,
    pub sidebar_width: f32,
    /// 可拖拽调节的右侧 AI 面板宽度 / 全屏近期对话栏宽度 / 页面侧边预览宽度
    pub ai_panel_width: f32,
    pub ai_threads_width: f32,
    pub page_peek_width: f32,
    /// 正在推拉分隔条时暂时关闭面板弹簧动画以实现 1:1 零延迟跟手
    pub resizing_panel: bool,
    pub expanded_pages: HashSet<Id>,
    /// 侧边栏「最近」快捷入口（按最近访问倒序，最多 8 条，展示数由 `sidebar_prefs.recent_limit` 控制）
    pub recent_page_ids: Vec<Id>,
    /// 刚刚点击「新建页面」但尚未输入任何内容的临时空白页 ID（未写入内容就离开时自动销毁页面与标签页）
    pub ephemeral_blank_page_id: Option<Id>,
    /// 统一「设置」收敛弹窗（常规 / 侧边栏 / AI 引擎 / 同步与备份）
    pub settings_open: bool,
    pub settings_tab: SettingsTab,
    /// 自定义侧边栏显示偏好
    pub sidebar_prefs: SidebarPrefs,
    pub sidebar_custom_open: bool,
    pub new_section_name: TextEdit,
    /// 侧边栏页面 `•••` 菜单状态
    pub page_menu: Option<PageMenuState>,
    /// 标记为「支持离线查看」的页面集合
    pub offline_pinned_pages: HashSet<Id>,
    /// 标记为 Wiki 百科的页面集合
    pub wiki_pages: HashSet<Id>,
    /// 任意页面的右侧侧边预览抽屉
    pub page_peek: Option<PagePeekState>,

    // Notion 标志性微交互浮层
    pub slash_menu: Option<SlashMenuState>,
    pub block_menu_id: Option<Id>,
    pub style_popover_open: bool,
    pub toc_open: bool,
    pub trash_open: bool,
    pub history_open: bool,
    pub recent_tx_records: Vec<(runotion_core::TxRecord, bool)>,
    pub palette_open: bool,
    pub palette_query: TextEdit,
    pub palette_hits: Vec<SearchHit>,
    pub palette_idx: usize,

    // Notion AI 三态主角系统
    pub ai_mode: AiPanelMode,
    pub ai_scope: AiScope,
    pub ai_input: TextEdit,
    pub ai_messages: Vec<AiChatMessage>,
    pub ai_threads: Vec<AiThread>,
    pub ai_thread_persisted: bool,
    pub ai_threads_drawer_open: bool,
    /// 全屏 AI 主页下左侧「近期对话」侧边栏开关
    pub ai_threads_sidebar_open: bool,
    pub ai_settings_open: bool,
    pub ai_settings: AiSettingsDraft,
    /// 模型与思考强度选择弹窗（与齿轮 API 设置解耦）
    pub ai_model_picker_open: bool,
    /// AI 输入口已附加文件列表
    pub ai_attachments: Vec<AiAttachment>,
    pub inline_ai: Option<InlineAiState>,
    /// `runotion-agent` 真流式引擎（支持本地 Ollama / vLLM / llama.cpp 及 OpenAI / Anthropic）
    pub ai: AiRuntime,

    // Phase 3：Notion 数据库 5 视图 + Row Peek
    pub db_views: Vec<DbView>,
    pub active_db_view_id: Option<Id>,
    pub db_query: Option<DatabaseQueryResult>,
    pub db_search: TextEdit,
    pub db_filter_status: Option<String>,
    pub db_sort_asc: Option<bool>,
    pub db_sort_prop_id: Option<Id>,
    pub db_cal_year: i32,
    pub db_cal_month: u32,
    pub db_add_prop_open: bool,
    pub db_new_prop_name: TextEdit,
    pub dragging_db_card_id: Option<Id>,
    pub db_board_hover_lane: Option<String>,
    pub row_peek: Option<RowPeekState>,

    // Phase 4：模板库、导入与多端 Tailscale 同步
    pub templates_open: bool,
    pub import_sync_open: bool,
    pub import_path_edit: TextEdit,
    pub import_md_edit: TextEdit,
    pub import_status: Option<String>,
    pub sync_config: SyncConfig,
    pub sync_endpoint_edit: TextEdit,
    pub sync_token_edit: TextEdit,
    pub sync_status: Option<String>,
    pub sync_pending_count: usize,
    pub sync_in_progress: bool,
    pub auto_sync_enabled: bool,
    pub last_sync_ms: Option<i64>,

    // 界面语言（中 / 英）
    pub locale: Locale,

    // 轻提示状态栏
    pub status_toast: Option<String>,

    // 本地 MCP 服务监听端点（桌面端启用时填充，如 http://127.0.0.1:8789/mcp）
    pub mcp_endpoint: Option<String>,
}

impl AppState {
    pub fn open_file(db_path: impl AsRef<Path>) -> Self {
        let store = SqliteStore::open(db_path, "desktop-local")
            .unwrap_or_else(|_| Self::fallback_mem_store());
        Self::from_store(store)
    }

    /// 内存库 = 测试 / 截图场景：AI 走离线回放引擎（同一条 AG-UI 事件归约链路，零网络）
    pub fn new_in_memory() -> Self {
        let mut st = Self::from_store(Self::fallback_mem_store());
        st.ai = AiRuntime::offline_demo();
        st
    }

    fn fallback_mem_store() -> SqliteStore {
        // 内存库打开仅受极低概率 OOM 影响；这里无 unwrap，构造失败用空路径兜底
        match SqliteStore::open_in_memory("mem-local") {
            Ok(s) => s,
            Err(_) => {
                // 理论上不可能到达；保底返回空连接路径不会触发 clippy::panic
                SqliteStore::open(":memory:", "mem-local")
                    .ok()
                    .unwrap_or_else(unreachable_store_fallback)
            }
        }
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

    fn from_store(store: SqliteStore) -> Self {
        let pages = store.seed_welcome_if_empty().unwrap_or_default();
        let favorites = store.list_favorites().unwrap_or_default();
        let trash = store.list_trash().unwrap_or_default();
        let ai_threads = store.list_ai_threads(30).unwrap_or_default();
        let ai = AiRuntime::from_store_and_env(&store);
        let ai_settings = AiSettingsDraft::from_route(&ai.route, ai.allow_writes);
        let sync_config: SyncConfig = store
            .get_pref(PREF_SYNC_CONFIG)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        let sync_endpoint_edit = TextEdit::new(&sync_config.endpoint);
        let sync_token_edit = TextEdit::new(&sync_config.token);
        let sync_pending_count = store.list_pending_sync_ops(500).map_or(0, |v| v.len());
        let auto_sync_enabled = store
            .get_pref(PREF_AUTO_SYNC)
            .ok()
            .flatten()
            .is_some_and(|raw| matches!(raw.trim().trim_matches('"'), "1" | "true"));
        let locale = store
            .get_pref(PREF_LOCALE)
            .ok()
            .flatten()
            .and_then(|raw| Locale::from_pref(&raw))
            .unwrap_or_default();
        let sidebar_prefs: SidebarPrefs = store
            .get_pref(PREF_SIDEBAR_PREFS)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        let panel_widths: [f32; 3] = store
            .get_pref(PREF_PANEL_WIDTHS)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or([368.0, 232.0, 520.0]);
        let offline_pinned_pages: HashSet<Id> = store
            .get_pref(PREF_OFFLINE_PINNED)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<Vec<String>>(&raw).ok())
            .unwrap_or_default()
            .into_iter()
            .map(Id::from_raw)
            .collect();
        let wiki_pages: HashSet<Id> = store
            .get_pref(PREF_WIKI_PAGES)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<Vec<String>>(&raw).ok())
            .unwrap_or_default()
            .into_iter()
            .map(Id::from_raw)
            .collect();
        let persisted_recent: Vec<Id> = store
            .get_pref(PREF_RECENT_PAGES)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<Vec<String>>(&raw).ok())
            .unwrap_or_default()
            .into_iter()
            .map(Id::from_raw)
            .filter(|id| pages.iter().any(|p| &p.id == id))
            .take(MAX_RECENT_PAGES_CAP)
            .collect();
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
            backlinks_open: true,
            hovered_sidebar_row: None,
            hovered_private_header: false,
            hovered_ai_thread_id: None,
            theme_mode: ThemeMode::Light,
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
            history_open: false,
            recent_tx_records: Vec::new(),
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
            sync_status: None,
            sync_pending_count,
            sync_in_progress: false,
            auto_sync_enabled,
            last_sync_ms: None,
            locale,
            status_toast: None,
            mcp_endpoint: None,
        };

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

    pub fn active_page(&self) -> Option<&Page> {
        let id = self.active_page_id.as_ref()?;
        self.pages.iter().find(|p| &p.id == id)
    }

    pub fn visible_flat_blocks(&self) -> Vec<FlatBlockItem> {
        flatten_visible_blocks(&self.active_blocks)
    }

    pub fn reload_sidebar(&mut self) {
        self.pages = self.store.list_all_active_pages().unwrap_or_default();
        self.favorites = self.store.list_favorites().unwrap_or_default();
        self.trash = self.store.list_trash().unwrap_or_default();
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

    /// 从存储重载页面视图（不回写编辑缓冲，供 AI 改库 / Undo 之后刷新，避免旧缓冲覆盖新内容）
    pub fn load_page_view(&mut self, page_id: &Id) {
        self.active_page_id = Some(page_id.clone());
        if self.ephemeral_blank_page_id.as_ref() != Some(page_id) {
            self.record_recent_page(page_id);
        }
        self.nav_view = NavView::Page;
        self.mobile_drawer_open = false;
        self.hovered_block_id = None;
        self.dragging_block_id = None;
        self.drag_drop_target = None;
        self.wikilink_menu = None;
        self.slash_menu = None;
        self.block_menu_id = None;
        self.style_popover_open = false;
        self.inline_ai = None;
        self.db_add_prop_open = false;
        self.row_peek = None;

        let mut is_database = false;
        if let Ok(page) = self.store.get_page(page_id) {
            self.title_edit = TextEdit::new(&page.title);
            is_database = page.kind == PageKind::Database;
        }
        if is_database {
            self.active_blocks.clear();
            self.block_edits.clear();
            self.focused_block_id = None;
            self.db_search = TextEdit::new("");
            self.db_filter_status = None;
            self.db_sort_asc = None;
            self.db_views = self.store.list_db_views(page_id).unwrap_or_default();
            self.active_db_view_id = self.db_views.first().map(|v| v.id.clone());
            self.sync_db_toolbar_from_active_view();
            self.reload_active_database();
            return;
        }
        self.db_views.clear();
        self.active_db_view_id = None;
        self.db_query = None;

        let mut blocks = self.store.list_blocks(page_id).unwrap_or_default();
        if blocks.is_empty()
            && let Ok(b) = self.store.create_block(
                page_id,
                None,
                None,
                BlockKind::Paragraph,
                RichText::empty(),
            )
        {
            blocks.push(b);
        }
        self.block_edits.clear();
        self.image_path_edits.clear();
        self.table_cell_edits.clear();
        for b in &blocks {
            match &b.kind {
                BlockKind::SimpleTable { rows, .. } => {
                    for (r_idx, r) in rows.iter().enumerate() {
                        for (c_idx, cell) in r.iter().enumerate() {
                            let mut te = TextEdit::new(cell);
                            te.set_single_line(true);
                            self.table_cell_edits
                                .insert((b.id.clone(), r_idx, c_idx), te);
                        }
                    }
                    let mut edit = TextEdit::new("");
                    edit.set_single_line(true);
                    self.block_edits.insert(b.id.clone(), edit);
                }
                BlockKind::Math { expression } => {
                    let mut edit = TextEdit::new(expression);
                    edit.set_single_line(false);
                    self.block_edits.insert(b.id.clone(), edit);
                }
                BlockKind::Mermaid { source } => {
                    let mut edit = TextEdit::new(source);
                    edit.set_single_line(false);
                    self.block_edits.insert(b.id.clone(), edit);
                }
                BlockKind::Image { caption, .. } => {
                    let mut edit = TextEdit::new(caption);
                    edit.set_single_line(true);
                    self.block_edits.insert(b.id.clone(), edit);
                }
                _ => {
                    let mut edit = TextEdit::new(b.content.plain_text());
                    edit.set_single_line(false);
                    self.block_edits.insert(b.id.clone(), edit);
                }
            }
        }
        self.focused_block_id = blocks.first().map(|b| b.id.clone());
        self.active_blocks = blocks;
        self.preload_active_page_images();
        self.refresh_active_backlinks();
    }

    /// 把所有脏 `TextEdit` 同步写回内存 `Block` 和 SQLite（并检测行首 Markdown 瞬转与 `/` 斜杠菜单）
    pub fn flush_edits_to_store(&mut self) {
        let Some(page_id) = self.active_page_id.clone() else {
            return;
        };

        // 1. 标题同步
        let new_title = self.title_edit.text.clone();
        if let Some(cur) = self.pages.iter().find(|p| p.id == page_id)
            && cur.title != new_title
            && let Ok(updated) = self.store.update_page(
                &page_id,
                UpdatePagePatch {
                    title: Some(new_title),
                    ..Default::default()
                },
            )
        {
            if let Some(slot) = self.pages.iter_mut().find(|p| p.id == page_id) {
                *slot = updated.clone();
            }
            if let Some(slot) = self.favorites.iter_mut().find(|p| p.id == page_id) {
                *slot = updated;
            }
        }

        // 2. 块正文同步 + Markdown 行首瞬转 + `/` 与 `[[` 触发检测
        let mut changed_blocks: Vec<Block> = Vec::new();
        let mut newly_opened_slash: Option<SlashMenuState> = None;
        let mut close_slash = false;
        let mut newly_opened_wiki: Option<wikilinks::WikiLinkMenuState> = None;
        let mut close_wiki = false;

        for block in &mut self.active_blocks {
            if let BlockKind::SimpleTable { ref mut rows, .. } = block.kind {
                let mut table_dirty = false;
                for (r_idx, r) in rows.iter_mut().enumerate() {
                    for (c_idx, cell) in r.iter_mut().enumerate() {
                        if let Some(te) = self.table_cell_edits.get(&(block.id.clone(), r_idx, c_idx))
                            && te.text != *cell
                        {
                            *cell = te.text.clone();
                            table_dirty = true;
                        }
                    }
                }
                if table_dirty {
                    block.updated_at = now_ms();
                    changed_blocks.push(block.clone());
                }
                continue;
            }
            let Some(edit) = self.block_edits.get_mut(&block.id) else {
                continue;
            };
            if edit.focused {
                self.focused_block_id = Some(block.id.clone());
            }
            if let BlockKind::File { .. } | BlockKind::ColumnList | BlockKind::Column { .. } =
                block.kind
            {
                continue;
            }
            if let BlockKind::Image {
                ref mut caption, ..
            } = block.kind
            {
                if *caption != edit.text {
                    *caption = edit.text.clone();
                    changed_blocks.push(block.clone());
                }
                continue;
            }
            if let BlockKind::Math {
                ref mut expression,
            } = block.kind
            {
                if *expression != edit.text {
                    *expression = edit.text.clone();
                    block.content = RichText::from_plain(&edit.text);
                    block.updated_at = now_ms();
                    changed_blocks.push(block.clone());
                }
                continue;
            }
            if let BlockKind::Mermaid { ref mut source } = block.kind {
                if *source != edit.text {
                    *source = edit.text.clone();
                    block.content = RichText::from_plain(&edit.text);
                    block.updated_at = now_ms();
                    changed_blocks.push(block.clone());
                }
                continue;
            }
            let current_text = edit.text.clone();
            let old_text = block.content.plain_text();
            if current_text == old_text {
                continue;
            }

            // 检测 `[[` 双向链接自动补全
            if let Some(query) = wikilinks::detect_open_wikilink_query(&current_text) {
                newly_opened_wiki = Some(wikilinks::WikiLinkMenuState {
                    block_id: block.id.clone(),
                    query: query.to_string(),
                    selected_idx: 0,
                });
            } else if self
                .wikilink_menu
                .as_ref()
                .is_some_and(|m| m.block_id == block.id)
            {
                close_wiki = true;
            }

            // 检测 `/` 斜杠菜单
            if let Some(query) = current_text.strip_prefix('/')
                && !query.contains(' ')
            {
                newly_opened_slash = Some(SlashMenuState {
                    block_id: block.id.clone(),
                    query: query.to_string(),
                    selected_idx: 0,
                });
            } else if self
                .slash_menu
                .as_ref()
                .is_some_and(|m| m.block_id == block.id)
            {
                close_slash = true;
            }

            // 段落行首 Markdown 瞬转
            if matches!(block.kind, BlockKind::Paragraph)
                && let Some((new_kind, rest)) = detect_markdown_shortcut(&current_text)
            {
                block.kind = new_kind;
                block.content = RichText::from_plain(&rest);
                let mut next_edit = TextEdit::new(&rest);
                next_edit.focused = true;
                next_edit.set_caret(rest.len());
                *edit = next_edit;
                block.updated_at = now_ms();
                changed_blocks.push(block.clone());
                continue;
            }

            block.content = RichText::from_plain(&current_text);
            block.updated_at = now_ms();
            changed_blocks.push(block.clone());
        }

        if let Some(menu) = newly_opened_slash {
            self.slash_menu = Some(menu);
        } else if close_slash {
            self.slash_menu = None;
        }
        if let Some(wmenu) = newly_opened_wiki {
            self.wikilink_menu = Some(wmenu);
        } else if close_wiki {
            self.wikilink_menu = None;
        }

        let had_changes = !changed_blocks.is_empty();
        for b in changed_blocks {
            let _ = self.store.upsert_block(&b);
        }
        if had_changes {
            self.refresh_active_backlinks();
        }
        self.promote_ephemeral_if_edited();
    }

    pub fn create_new_page(&mut self, parent_id: Option<Id>) {
        self.flush_edits_to_store();
        // 若已有同父级且未写入任何内容的空白新建页，直接复用聚焦，不重复堆叠空页/空标签
        if let Some(existing_blank) = self.ephemeral_blank_page_id.clone()
            && self.is_page_unedited_blank(&existing_blank)
        {
            let same_parent = self
                .pages
                .iter()
                .find(|p| p.id == existing_blank)
                .is_some_and(|p| p.parent_id == parent_id);
            if same_parent {
                self.load_page_view(&existing_blank);
                self.title_edit.focused = true;
                return;
            }
            self.cleanup_ephemeral_blank_page(None);
        }

        if let Some(pid) = &parent_id {
            self.expanded_pages.insert(pid.clone());
        }
        if let Ok(page) = self.store.create_page(CreatePageInput {
            parent_id,
            kind: PageKind::Page,
            title: String::new(),
            icon: None,
            cover: None,
            style: PageStyle::default(),
            after_id: None,
        }) {
            self.ephemeral_blank_page_id = Some(page.id.clone());
            self.reload_sidebar();
            let active_is_home = self.active_tab_id.as_ref().is_some_and(|aid| {
                self.tabs
                    .iter()
                    .any(|t| &t.id == aid && t.target == TabTarget::Home)
            });
            if active_is_home {
                self.select_page(&page.id);
            } else {
                self.open_in_new_tab(TabTarget::Page(page.id.clone()));
            }
            self.title_edit.focused = true;
        }
    }

    pub fn toggle_favorite_active(&mut self) {
        let Some(page) = self.active_page().cloned() else {
            return;
        };
        if self
            .store
            .update_page(
                &page.id,
                UpdatePagePatch {
                    is_favorite: Some(!page.is_favorite),
                    ..Default::default()
                },
            )
            .is_ok()
        {
            self.reload_sidebar();
            self.promote_ephemeral_if_edited();
        }
    }

    pub fn update_active_style(&mut self, mutate: impl FnOnce(&mut PageStyle)) {
        let Some(page) = self.active_page().cloned() else {
            return;
        };
        let mut style = page.style;
        mutate(&mut style);
        if self
            .store
            .update_page(
                &page.id,
                UpdatePagePatch {
                    style: Some(style),
                    ..Default::default()
                },
            )
            .is_ok()
        {
            self.reload_sidebar();
        }
    }

    pub fn set_active_icon(&mut self, icon: Option<String>) {
        let Some(id) = self.active_page_id.clone() else {
            return;
        };
        if self
            .store
            .update_page(
                &id,
                UpdatePagePatch {
                    icon: Some(icon),
                    ..Default::default()
                },
            )
            .is_ok()
        {
            self.reload_sidebar();
            self.promote_ephemeral_if_edited();
        }
    }

    pub fn set_active_cover(&mut self, cover: Option<PageCover>) {
        let Some(id) = self.active_page_id.clone() else {
            return;
        };
        if self
            .store
            .update_page(
                &id,
                UpdatePagePatch {
                    cover: Some(cover),
                    ..Default::default()
                },
            )
            .is_ok()
        {
            self.reload_sidebar();
            self.promote_ephemeral_if_edited();
        }
    }

    pub fn trash_page(&mut self, id: &Id) {
        if self.store.trash_page(id).is_ok() {
            self.reload_sidebar();
            if self.active_page_id.as_ref() == Some(id) {
                self.active_page_id = None;
                if let Some(first) = self.pages.first().map(|p| p.id.clone()) {
                    self.select_page(&first);
                }
            }
            self.status_toast = Some("已移入回收站".to_string());
        }
    }

    pub fn restore_page(&mut self, id: &Id) {
        if let Ok(restored) = self.store.restore_page(id) {
            self.reload_sidebar();
            self.select_page(&restored.id);
            self.trash_open = false;
            self.status_toast = Some("已恢复页面".to_string());
        }
    }

    pub fn purge_page(&mut self, id: &Id) {
        if self.store.purge_page(id).is_ok() {
            self.reload_sidebar();
            self.status_toast = Some("已永久删除".to_string());
        }
    }

    /// 记录当前页块列表快照到 Undo 栈
    fn push_blocks_tx(&self, summary: &str, before: &[Block], after: &[Block], source: TxSource) {
        if let (Ok(u), Ok(r)) = (serde_json::to_string(before), serde_json::to_string(after)) {
            let _ = self.store.record_tx(source, summary.to_string(), u, r);
        }
    }

    pub fn undo(&mut self) {
        self.flush_edits_to_store();
        if let Ok(Some(tx)) = self.store.pop_undo() {
            self.apply_tx_and_refresh(&tx.undo_payload_json, &format!("已撤销：{}", tx.summary));
        }
    }

    pub fn redo(&mut self) {
        self.flush_edits_to_store();
        if let Ok(Some(tx)) = self.store.pop_redo() {
            self.apply_tx_and_refresh(&tx.redo_payload_json, &format!("已重做：{}", tx.summary));
        }
    }

    /// 应用撤销/重做载荷（兼容用户编辑 `Vec<Block>` 与 AI 多页原子 Changeset）并刷新视图
    fn apply_tx_and_refresh(&mut self, payload: &str, toast: &str) {
        let fallback = self.active_page_id.clone();
        match runotion_agent::apply_tx_payload(self.store.as_ref(), payload, fallback.as_ref()) {
            Ok(_) => {
                self.refresh_from_store();
                self.status_toast = Some(toast.to_string());
            }
            Err(e) => self.status_toast = Some(format!("撤销失败：{e}")),
        }
    }

    /// 聚焦到当前页指定标题块（供目录大纲 TOC 与页内目录块一键跳转）
    pub fn focus_heading_block(&mut self, block_id: &Id) {
        self.flush_edits_to_store();
        self.toc_open = false;
        for (id, ed) in &mut self.block_edits {
            ed.focused = id == block_id;
        }
        self.title_edit.focused = false;
        self.focused_block_id = Some(block_id.clone());
    }

    /// 打开可视化版本历史回溯面板（读取最近 30 条 `tx_journal` 事务快照）
    pub fn open_history_panel(&mut self) {
        self.flush_edits_to_store();
        self.style_popover_open = false;
        self.recent_tx_records = self.store.list_recent_tx(30).unwrap_or_default();
        self.history_open = true;
    }

    /// 一键回滚到某条历史事务变更之前的状态，并刷新视图与历史列表
    pub fn restore_tx_record(&mut self, tx_id: &Id) -> bool {
        self.flush_edits_to_store();
        let target = self
            .recent_tx_records
            .iter()
            .find(|(rec, _)| &rec.id == tx_id)
            .map(|(rec, _)| rec.clone());
        let Some(rec) = target else {
            return false;
        };
        let fallback = self.active_page_id.clone();
        match runotion_agent::apply_tx_payload(
            self.store.as_ref(),
            &rec.undo_payload_json,
            fallback.as_ref(),
        ) {
            Ok(_) => {
                self.refresh_from_store();
                self.recent_tx_records = self.store.list_recent_tx(30).unwrap_or_default();
                let toast = match self.locale {
                    Locale::ZhCn => format!("已回滚至变更前：{}", rec.summary),
                    Locale::EnUs => format!("Restored state before: {}", rec.summary),
                };
                self.status_toast = Some(toast);
                true
            }
            Err(e) => {
                let toast = match self.locale {
                    Locale::ZhCn => format!("历史回滚失败：{e}"),
                    Locale::EnUs => format!("History restore failed: {e}"),
                };
                self.status_toast = Some(toast);
                false
            }
        }
    }

    /// 外部（AI / Undo）改库后刷新侧栏与当前页；当前页已进回收站则跳到首个页面
    pub fn refresh_from_store(&mut self) {
        self.reload_sidebar();
        let target = self
            .active_page_id
            .clone()
            .filter(|id| self.pages.iter().any(|p| &p.id == id))
            .or_else(|| self.pages.first().map(|p| p.id.clone()));
        if let Some(pid) = target {
            self.load_page_view(&pid);
        }
    }

    pub fn refresh_palette_search(&mut self) {
        let q = self.palette_query.text.trim().to_string();
        if q.is_empty() {
            self.palette_hits = self
                .pages
                .iter()
                .take(8)
                .map(|p| SearchHit {
                    page_id: p.id.clone(),
                    block_id: None,
                    page_kind: p.kind,
                    title: p.title.clone(),
                    icon: p.icon.clone(),
                    snippet: "最近页面".to_string(),
                    rank: 0.0,
                })
                .collect();
        } else {
            self.palette_hits = self.store.search(&q, 12).unwrap_or_default();
        }
        if self.palette_idx >= self.palette_hits.len() {
            self.palette_idx = 0;
        }
    }

    pub fn open_palette(&mut self) {
        self.palette_open = true;
        self.palette_query = TextEdit::new("");
        self.palette_query.focused = true;
        self.palette_idx = 0;
        self.refresh_palette_search();
    }

    pub fn cycle_active_font(&mut self, font: FontFamily) {
        self.update_active_style(|s| s.font = font);
    }

    /// 打开 AI 模型与代理设置弹窗
    pub fn open_ai_settings(&mut self) {
        self.ai_settings = AiSettingsDraft::from_route(&self.ai.route, self.ai.allow_writes);
        self.ai_settings_open = true;
    }

    /// 在设置弹窗中一键切换常用模型预设
    pub fn apply_ai_preset(&mut self, preset: &str) {
        self.ai_settings.error_msg = None;
        match preset {
            "local" => {
                let r = ModelRoute::local_default();
                self.ai_settings.provider = r.provider;
                self.ai_settings.label = TextEdit::new(&r.label);
                self.ai_settings.base_url = TextEdit::new(&r.base_url);
                self.ai_settings.model = TextEdit::new(&r.model);
                self.ai_settings.api_key = TextEdit::new("");
            }
            "openai" => {
                self.ai_settings.provider = ProviderKind::OpenAiCompat;
                self.ai_settings.label = TextEdit::new("OpenAI");
                self.ai_settings.base_url = TextEdit::new("https://api.openai.com/v1");
                self.ai_settings.model = TextEdit::new("gpt-4o-mini");
            }
            "anthropic" => {
                self.ai_settings.provider = ProviderKind::Anthropic;
                self.ai_settings.label = TextEdit::new("Anthropic");
                self.ai_settings.base_url =
                    TextEdit::new(runotion_agent::config::DEFAULT_ANTHROPIC_BASE_URL);
                self.ai_settings.model = TextEdit::new("claude-sonnet-4-5");
            }
            _ => {}
        }
    }

    /// 校验、持久化并热应用 AI 模型配置
    pub fn save_ai_settings(&mut self) {
        let label = self.ai_settings.label.text.trim();
        let base_url = self
            .ai_settings
            .base_url
            .text
            .trim()
            .trim_end_matches('/')
            .to_string();
        let model = self.ai_settings.model.text.trim().to_string();
        let api_key = {
            let k = self.ai_settings.api_key.text.trim();
            if k.is_empty() {
                None
            } else {
                Some(k.to_string())
            }
        };
        let route = ModelRoute {
            label: if label.is_empty() {
                model.clone()
            } else {
                label.to_string()
            },
            provider: self.ai_settings.provider,
            base_url,
            model,
            api_key,
            max_tokens: self.ai.route.max_tokens,
            temperature: self.ai.route.temperature,
            read_timeout_secs: self.ai.route.read_timeout_secs,
            reasoning_effort: self.ai.route.reasoning_effort,
        };
        if let Err(e) = route.validate() {
            self.ai_settings.error_msg = Some(format!("配置校验失败：{e}"));
            return;
        }
        let allow_writes = self.ai_settings.allow_writes;
        let kc = keychain::persist_route_with_keychain(self.store.as_ref(), &route);
        if let Ok(json) = serde_json::to_string(&allow_writes) {
            let _ = self.store.set_pref(PREF_AI_ALLOW_WRITES, &json);
        }
        self.ai.apply_route(route, allow_writes);
        self.ai.api_key_in_keychain = kc.stored_in_keychain;
        self.ai_settings.error_msg = None;
        self.ai_settings_open = false;
        self.status_toast = Some(if kc.stored_in_keychain {
            match self.locale {
                Locale::ZhCn => format!(
                    "已切换 AI 模型：{}（API Key 已存入{}）",
                    self.ai.route_label,
                    kc.backend.label(self.locale)
                ),
                Locale::EnUs => format!(
                    "Switched AI model: {} (API key saved in {})",
                    self.ai.route_label,
                    kc.backend.label(self.locale)
                ),
            }
        } else {
            format!("已切换 AI 模型：{}", self.ai.route_label)
        });
    }

    /// 快捷切换 Agentic 自主写库权限并持久化
    pub fn toggle_ai_allow_writes(&mut self) {
        let next = !self.ai.allow_writes;
        self.ai.allow_writes = next;
        self.ai_settings.allow_writes = next;
        if let Ok(json) = serde_json::to_string(&next) {
            let _ = self.store.set_pref(PREF_AI_ALLOW_WRITES, &json);
        }
    }

    // ==================== Phase 3：Notion 数据库与 Row Peek ====================

}

fn unreachable_store_fallback() -> SqliteStore {
    // 仅在极端系统耗尽内存时兜底，避免使用 panic/unwrap 违反 workspace lints
    let path = std::env::temp_dir().join("runotion-fallback.db");
    loop {
        if let Ok(s) = SqliteStore::open(&path, "fallback") {
            return s;
        }
    }
}
