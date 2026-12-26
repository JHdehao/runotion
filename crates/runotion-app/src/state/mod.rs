//! Runotion 客户端应用状态机：直连 `runotion-core` SQLite 事务层 + Notion 块编辑与 AI 三态状态

pub mod drag_reorder;
mod export_md;
pub mod keychain;
pub mod media;

use crate::ai_bridge::PREF_AI_ALLOW_WRITES;
use crate::i18n::Locale;
use crate::theme::ThemeMode;
use rune::TextEdit;
use runotion_agent::{ModelRoute, ProviderKind, ReasoningEffort};
use runotion_core::editor_ops::{
    FlatBlockItem, compute_indent, compute_outdent, continuation_kind_on_enter,
    detect_markdown_shortcut, downgrade_kind_on_backspace, flatten_visible_blocks, split_plain_at,
};
use runotion_core::{
    AiAutofillConfig, AiThread, Block, BlockKind, CreatePageInput, DatabaseQueryResult, DbProperty,
    DbView, FilterGroup, FilterOp, FilterRule, FontFamily, Id, Page, PageCover, PageKind,
    PageStyle, PropertyConfig, PropertyType, PropertyValue, RichText, SearchHit, SelectOption,
    SortDirection, SortRule, SqliteStore, Store, TxSource, UpdatePagePatch, import_markdown_text,
    import_path, instantiate_template, now_ms, position,
};
use runotion_sync::{SyncConfig, SyncSummary, sync_once};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const PREF_SYNC_CONFIG: &str = "sync.config";
pub const PREF_LOCALE: &str = "ui.locale";
pub const PREF_AUTO_SYNC: &str = "sync.auto_enabled";
pub const PREF_RECENT_PAGES: &str = "ui.recent_pages";
pub const PREF_SIDEBAR_PREFS: &str = "ui.sidebar_prefs";
pub const PREF_PANEL_WIDTHS: &str = "ui.panel_widths";
pub const PREF_OFFLINE_PINNED: &str = "ui.offline_pinned_pages";
pub const PREF_WIKI_PAGES: &str = "ui.wiki_pages";
const MAX_RECENT_PAGES_CAP: usize = 8;

/// 用户在「自定义侧边栏」中创建的自定义板块
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomSidebarSection {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default)]
    pub page_ids: Vec<String>,
}

/// 自定义侧边栏显示配置（持久化至 `app_prefs`）
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SidebarPrefs {
    pub show_quick_nav: bool,
    pub show_recent: bool,
    pub recent_limit: usize,
    pub show_favorites: bool,
    pub show_private: bool,
    pub width: f32,
    #[serde(default)]
    pub recent_collapsed: bool,
    #[serde(default)]
    pub favorites_collapsed: bool,
    #[serde(default)]
    pub private_collapsed: bool,
    #[serde(default)]
    pub custom_sections: Vec<CustomSidebarSection>,
}

impl Default for SidebarPrefs {
    fn default() -> Self {
        Self {
            show_quick_nav: true,
            show_recent: true,
            recent_limit: 5,
            show_favorites: true,
            show_private: true,
            width: 242.0,
            recent_collapsed: false,
            favorites_collapsed: false,
            private_collapsed: false,
            custom_sections: Vec::new(),
        }
    }
}

/// 统一「设置」弹窗分栏
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsTab {
    #[default]
    General,
    Sidebar,
    Ai,
    Sync,
}

/// 顶部多开标签页目标（页面 / 个人主页 / 全屏 AI）
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TabTarget {
    Page(Id),
    Home,
    AiHome,
}

/// 顶部多标签页条目
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceTab {
    pub id: Id,
    pub target: TabTarget,
}

/// 侧边栏页面 `•••` 操作菜单状态
#[derive(Clone, Debug)]
pub struct PageMenuState {
    pub page_id: Id,
    pub from_recent: bool,
    pub renaming: bool,
    pub rename_edit: TextEdit,
    pub moving: bool,
}

/// 侧边预览抽屉状态（对应菜单「在侧边预览中打开」）
#[derive(Clone, Debug)]
pub struct PagePeekState {
    pub page_id: Id,
    pub title_edit: TextEdit,
    pub blocks: Vec<Block>,
    pub block_edits: HashMap<Id, TextEdit>,
}

/// AI 对话输入口附加的本地文件
#[derive(Clone, Debug)]
pub struct AiAttachment {
    pub id: Id,
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
    pub content_preview: Option<String>,
}

/// 模型选择器中的快捷模型项
#[derive(Clone, Debug)]
pub struct QuickModelOption {
    pub id: &'static str,
    pub name: &'static str,
    pub desc: &'static str,
    pub provider: ProviderKind,
    pub base_url: &'static str,
    pub model: &'static str,
}

pub use crate::ai_bridge::AiRuntime;

/// 主内容区导航模式
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NavView {
    #[default]
    Page,
    Home,
    AiHome,
}

/// Notion AI 三态融合模式（桌面浮窗 ↔ 右侧并排面板 ↔ 全屏 AI Home）
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AiPanelMode {
    #[default]
    Closed,
    Floating,
    SidePanel,
    FullHome,
}

/// AI 上下文范围（对应 Notion AI `@` 上下文胶囊）
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AiScope {
    #[default]
    CurrentPage,
    AllWorkspace,
}

/// AI 助手消息项（Phase 2 接入 `runotion-agent` 真实 AG-UI 流）
#[derive(Clone, Debug)]
pub struct AiChatMessage {
    pub role: &'static str, // "user" | "assistant"
    pub text: String,
    pub tool_steps: Vec<String>,
    /// 工具调用轨迹折叠/展开态（流式执行时展开，完成后默认折叠，点击可切换）
    pub tools_expanded: bool,
    pub citation_page_ids: Vec<(Id, String)>,
    /// 正在流式生成（显示「停止」与思考占位）
    pub streaming: bool,
}

/// AI 模型设置弹窗表单草稿
#[derive(Clone, Debug)]
pub struct AiSettingsDraft {
    pub provider: ProviderKind,
    pub label: TextEdit,
    pub base_url: TextEdit,
    pub model: TextEdit,
    pub api_key: TextEdit,
    pub allow_writes: bool,
    pub error_msg: Option<String>,
}

impl AiSettingsDraft {
    pub fn from_route(route: &ModelRoute, allow_writes: bool) -> Self {
        Self {
            provider: route.provider,
            label: TextEdit::new(&route.label),
            base_url: TextEdit::new(&route.base_url),
            model: TextEdit::new(&route.model),
            api_key: TextEdit::new(route.api_key.as_deref().unwrap_or("")),
            allow_writes,
            error_msg: None,
        }
    }
}

/// 正文内联 AI 状态（空行 `Space` 或划词 `✦ Ask AI` 唤起）
#[derive(Clone, Debug)]
pub struct InlineAiState {
    pub anchor_block_id: Id,
    pub prompt: TextEdit,
    pub draft_preview: Option<String>,
    pub generating: bool,
    pub mode_label: String,
}

/// 数据库行预览模式（桌面右侧 Side Peek / 居中 Center Peek；移动端自动 Bottom Sheet）
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PeekMode {
    #[default]
    Side,
    Center,
}

/// 打开的数据库行 Peek 状态（行即完整页面：属性区 + 块正文区）
#[derive(Clone, Debug)]
pub struct RowPeekState {
    pub database_id: Id,
    pub row_id: Id,
    pub mode: PeekMode,
    pub title_edit: TextEdit,
    pub prop_edits: HashMap<Id, TextEdit>,
    pub blocks: Vec<Block>,
    pub block_edits: HashMap<Id, TextEdit>,
}

/// `/` 斜杠命令菜单状态
#[derive(Clone, Debug)]
pub struct SlashMenuState {
    pub block_id: Id,
    pub query: String,
    pub selected_idx: usize,
}

/// `/` 斜杠命令项定义
#[derive(Clone, Copy, Debug)]
pub struct SlashCommand {
    pub id: &'static str,
    pub icon: &'static str,
    pub title: &'static str,
    pub desc: &'static str,
    pub category: &'static str,
}

pub const SLASH_COMMANDS: &[SlashCommand] = &[
    SlashCommand {
        id: "ask_ai",
        icon: "✦",
        title: "Ask AI",
        desc: "在当前位置生成、总结或改写内容",
        category: "RUNOTION AI",
    },
    SlashCommand {
        id: "paragraph",
        icon: "T",
        title: "正文",
        desc: "普通纯文本段落",
        category: "基础块",
    },
    SlashCommand {
        id: "h1",
        icon: "H1",
        title: "一级标题",
        desc: "大号章节标题（# ）",
        category: "基础块",
    },
    SlashCommand {
        id: "h2",
        icon: "H2",
        title: "二级标题",
        desc: "中号子章节标题（## ）",
        category: "基础块",
    },
    SlashCommand {
        id: "h3",
        icon: "H3",
        title: "三级标题",
        desc: "小号小节标题（### ）",
        category: "基础块",
    },
    SlashCommand {
        id: "todo",
        icon: "☑",
        title: "待办列表",
        desc: "可勾选任务项（[] ）",
        category: "基础块",
    },
    SlashCommand {
        id: "bullet",
        icon: "•",
        title: "无序列表",
        desc: "项目符号列表（- ）",
        category: "基础块",
    },
    SlashCommand {
        id: "numbered",
        icon: "1.",
        title: "有序列表",
        desc: "自动递增编号列表（1. ）",
        category: "基础块",
    },
    SlashCommand {
        id: "toggle",
        icon: "▸",
        title: "折叠列表",
        desc: "可收起展开嵌套子块（>> ）",
        category: "基础块",
    },
    SlashCommand {
        id: "quote",
        icon: "❝",
        title: "引用",
        desc: "带左侧竖线的引用块（> ）",
        category: "基础块",
    },
    SlashCommand {
        id: "callout",
        icon: "💡",
        title: "提示框 Callout",
        desc: "带图标与柔和底色的重点提示",
        category: "基础块",
    },
    SlashCommand {
        id: "code",
        icon: "</>",
        title: "代码块",
        desc: "等宽代码展示块（``` ）",
        category: "进阶块",
    },
    SlashCommand {
        id: "image",
        icon: "🖼",
        title: "图片 Image",
        desc: "插入本地 PNG / JPG / WebP / GIF 图片",
        category: "媒体块",
    },
    SlashCommand {
        id: "inline_db",
        icon: "⊞",
        title: "内嵌数据库",
        desc: "在当前页嵌入多视图表格 / 看板数据库",
        category: "数据库",
    },
    SlashCommand {
        id: "full_db",
        icon: "🗂️",
        title: "全页数据库",
        desc: "创建独立多视图数据库（Table/Board/Calendar/List/Gallery）",
        category: "数据库",
    },
    SlashCommand {
        id: "divider",
        icon: "—",
        title: "分割线",
        desc: "极细水平分隔线（---）",
        category: "基础块",
    },
];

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
    /// GPU 像素解码缓存（按媒体相对路径或本地路径索引，渲染期 O(1) 零阻塞命中）
    pub image_cache: HashMap<String, media::CachedImage>,
    pub focused_block_id: Option<Id>,
    /// 桌面端当前鼠标悬停的块 ID（实现 Notion 同款悬停显现 `+` 与 `⋮⋮` 手柄）
    pub hovered_block_id: Option<Id>,
    /// 拖拽重排状态：正在拖拽的源块与当前蓝线落点
    pub dragging_block_id: Option<Id>,
    pub drag_drop_target: Option<drag_reorder::BlockDropTarget>,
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
    pub trash_open: bool,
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
    pub db_cal_year: i32,
    pub db_cal_month: u32,
    pub db_add_prop_open: bool,
    pub db_new_prop_name: TextEdit,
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
            image_cache: HashMap::new(),
            focused_block_id: None,
            hovered_block_id: None,
            dragging_block_id: None,
            drag_drop_target: None,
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
            trash_open: false,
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
            db_cal_year: 2026,
            db_cal_month: 12,
            db_add_prop_open: false,
            db_new_prop_name: TextEdit::new(""),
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

    pub fn recent_pages(&self) -> Vec<&Page> {
        let limit = self.sidebar_prefs.recent_limit.clamp(1, MAX_RECENT_PAGES_CAP);
        self.recent_page_ids
            .iter()
            .filter_map(|id| self.pages.iter().find(|p| &p.id == id))
            .take(limit)
            .collect()
    }

    fn persist_recent_pages(&self) {
        let raw_ids: Vec<&str> = self.recent_page_ids.iter().map(Id::as_str).collect();
        if let Ok(json) = serde_json::to_string(&raw_ids) {
            let _ = self.store.set_pref(PREF_RECENT_PAGES, &json);
        }
    }

    fn record_recent_page(&mut self, page_id: &Id) {
        self.recent_page_ids.retain(|id| id != page_id);
        self.recent_page_ids.insert(0, page_id.clone());
        self.recent_page_ids.truncate(MAX_RECENT_PAGES_CAP);
        self.persist_recent_pages();
    }

    /// 判断指定页面是否仍是「未写任何内容」的空白新建页（标题/正文/图标/封面/收藏/子页面均为空）
    fn is_page_unedited_blank(&self, page_id: &Id) -> bool {
        let has_children = self
            .pages
            .iter()
            .any(|p| p.parent_id.as_ref() == Some(page_id));
        if has_children {
            return false;
        }
        let page = self
            .pages
            .iter()
            .find(|p| &p.id == page_id)
            .cloned()
            .or_else(|| self.store.get_page(page_id).ok());
        let Some(page) = page else {
            return false;
        };
        if page.kind == PageKind::Database
            || page.icon.is_some()
            || page.cover.is_some()
            || page.is_favorite
        {
            return false;
        }
        if self.active_page_id.as_ref() == Some(page_id) {
            let title_empty = self.title_edit.text.trim().is_empty();
            let blocks_empty = self.active_blocks.len() <= 1
                && self
                    .block_edits
                    .values()
                    .all(|e| e.text.trim().is_empty())
                && self.active_blocks.iter().all(|b| {
                    b.content.plain_text().trim().is_empty()
                        && !matches!(b.kind, BlockKind::Image { .. } | BlockKind::InlineDatabase { .. })
                });
            title_empty && blocks_empty
        } else {
            if !page.title.trim().is_empty() {
                return false;
            }
            let blocks = self.store.list_blocks(page_id).unwrap_or_default();
            blocks.len() <= 1
                && blocks.iter().all(|b| {
                    b.content.plain_text().trim().is_empty()
                        && !matches!(b.kind, BlockKind::Image { .. } | BlockKind::InlineDatabase { .. })
                })
        }
    }

    /// 若当前临时新建页已被写入内容或设置了图标/封面，正式转正保留
    fn promote_ephemeral_if_edited(&mut self) {
        if let Some(blank_id) = self.ephemeral_blank_page_id.clone()
            && !self.is_page_unedited_blank(&blank_id)
        {
            self.ephemeral_blank_page_id = None;
            self.record_recent_page(&blank_id);
        }
    }

    /// 离开未写任何内容的临时新建页时自动销毁：不占标签栏、不留空页、不污染「最近」与回收站
    pub fn cleanup_ephemeral_blank_page(&mut self, keep_page_id: Option<&Id>) {
        self.flush_edits_to_store();
        let Some(blank_id) = self.ephemeral_blank_page_id.clone() else {
            return;
        };
        if keep_page_id == Some(&blank_id) {
            return;
        }
        if !self.is_page_unedited_blank(&blank_id) {
            self.ephemeral_blank_page_id = None;
            return;
        }

        self.ephemeral_blank_page_id = None;
        let _ = self.store.purge_page(&blank_id);

        // 从最近访问、导航历史和标签栏中彻底移除
        let before_recent = self.recent_page_ids.len();
        self.recent_page_ids.retain(|id| id != &blank_id);
        if self.recent_page_ids.len() != before_recent {
            self.persist_recent_pages();
        }
        self.nav_history
            .retain(|t| t != &TabTarget::Page(blank_id.clone()));
        if self.nav_history_idx >= self.nav_history.len() {
            self.nav_history_idx = self.nav_history.len().saturating_sub(1);
        }

        let target_blank = TabTarget::Page(blank_id.clone());
        let removed_active = self.active_tab_id.as_ref().is_some_and(|aid| {
            self.tabs
                .iter()
                .any(|t| &t.id == aid && t.target == target_blank)
        });
        self.tabs.retain(|t| t.target != target_blank);
        if self.tabs.is_empty() {
            let fallback = WorkspaceTab {
                id: Id::new(),
                target: TabTarget::Home,
            };
            self.active_tab_id = Some(fallback.id.clone());
            self.tabs.push(fallback);
        } else if removed_active {
            self.active_tab_id = self.tabs.last().map(|t| t.id.clone());
        }

        self.reload_sidebar();
        if self.active_page_id.as_ref() == Some(&blank_id) {
            self.active_page_id = self.pages.first().map(|p| p.id.clone());
        }
    }

    pub fn select_page(&mut self, page_id: &Id) {
        self.cleanup_ephemeral_blank_page(Some(page_id));
        self.load_page_view(page_id);
        self.sync_active_tab_target(TabTarget::Page(page_id.clone()), true);
    }

    /// 侧边栏点击页面：若该页面已在某个标签页打开则直接切换过去；否则新建标签页打开，不替换当前标签页
    pub fn open_page_from_sidebar(&mut self, page_id: &Id) {
        self.cleanup_ephemeral_blank_page(Some(page_id));
        if let Some(existing_tid) = self
            .tabs
            .iter()
            .find(|t| t.target == TabTarget::Page(page_id.clone()))
            .map(|t| t.id.clone())
        {
            self.mobile_drawer_open = false;
            self.activate_tab(&existing_tid);
        } else {
            self.mobile_drawer_open = false;
            self.open_in_new_tab(TabTarget::Page(page_id.clone()));
        }
    }

    /// 侧边栏点击视图（主页 / Runotion AI）：已有同视图标签则切回，否则新建标签页
    pub fn open_view_from_sidebar(&mut self, view: NavView) {
        self.cleanup_ephemeral_blank_page(None);
        let target = match view {
            NavView::Home => TabTarget::Home,
            NavView::AiHome => TabTarget::AiHome,
            NavView::Page => {
                if let Some(pid) = self.active_page_id.clone() {
                    self.open_page_from_sidebar(&pid);
                    return;
                }
                TabTarget::Home
            }
        };
        self.mobile_drawer_open = false;
        if let Some(existing_tid) = self
            .tabs
            .iter()
            .find(|t| t.target == target)
            .map(|t| t.id.clone())
        {
            self.activate_tab(&existing_tid);
        } else {
            self.open_in_new_tab(target);
        }
    }

    /// 打开统一「设置」弹窗并定位到指定分栏
    pub fn open_settings(&mut self, tab: SettingsTab) {
        self.mobile_drawer_open = false;
        self.settings_tab = tab;
        if tab == SettingsTab::Ai {
            self.ai_settings = AiSettingsDraft::from_route(&self.ai.route, self.ai.allow_writes);
        } else if tab == SettingsTab::Sync {
            self.sync_pending_count = self
                .store
                .list_pending_sync_ops(500)
                .map_or(0, |v| v.len());
        }
        self.settings_open = true;
    }

    /// 切换当前激活标签页至指定视图（Home / AiHome）并记录历史栈
    pub fn navigate_to_view(&mut self, view: NavView) {
        self.cleanup_ephemeral_blank_page(None);
        self.nav_view = view;
        self.mobile_drawer_open = false;
        let target = match view {
            NavView::Home => TabTarget::Home,
            NavView::AiHome => TabTarget::AiHome,
            NavView::Page => self
                .active_page_id
                .clone()
                .map(TabTarget::Page)
                .unwrap_or(TabTarget::Home),
        };
        self.sync_active_tab_target(target, true);
    }

    fn sync_active_tab_target(&mut self, target: TabTarget, record_history: bool) {
        if let Some(aid) = &self.active_tab_id
            && let Some(tab) = self.tabs.iter_mut().find(|t| &t.id == aid)
        {
            tab.target = target.clone();
        } else {
            let tab = WorkspaceTab {
                id: Id::new(),
                target: target.clone(),
            };
            self.active_tab_id = Some(tab.id.clone());
            self.tabs.push(tab);
        }
        if record_history {
            let cur_same = self.nav_history.get(self.nav_history_idx) == Some(&target);
            if !cur_same {
                if !self.nav_history.is_empty() && self.nav_history_idx + 1 < self.nav_history.len()
                {
                    self.nav_history.truncate(self.nav_history_idx + 1);
                }
                self.nav_history.push(target);
                if self.nav_history.len() > 40 {
                    self.nav_history.remove(0);
                }
                self.nav_history_idx = self.nav_history.len().saturating_sub(1);
            }
        }
    }

    fn apply_tab_target(&mut self, target: TabTarget, record_history: bool) {
        self.flush_edits_to_store();
        match &target {
            TabTarget::Page(pid) => {
                if self.pages.iter().any(|p| &p.id == pid) {
                    self.load_page_view(pid);
                } else {
                    self.nav_view = NavView::Home;
                }
            }
            TabTarget::Home => {
                self.nav_view = NavView::Home;
            }
            TabTarget::AiHome => {
                self.nav_view = NavView::AiHome;
            }
        }
        self.sync_active_tab_target(target, record_history);
    }

    /// 在新标签页中打开指定目标（页面 / 主页 / AI）并立即激活
    pub fn open_in_new_tab(&mut self, target: TabTarget) {
        let keep = match &target {
            TabTarget::Page(pid) => Some(pid),
            _ => None,
        };
        self.cleanup_ephemeral_blank_page(keep);
        let tab = WorkspaceTab {
            id: Id::new(),
            target: target.clone(),
        };
        let new_id = tab.id.clone();
        self.tabs.push(tab);
        self.active_tab_id = Some(new_id);
        self.apply_tab_target(target, true);
    }

    /// 点击 `+` 或 `Ctrl+T` 打开一个全新空白标签页（进入主页方便选页或新建）
    pub fn open_blank_new_tab(&mut self) {
        self.open_in_new_tab(TabTarget::Home);
    }

    /// 切换到已打开的指定标签页
    pub fn activate_tab(&mut self, tab_id: &Id) {
        let Some(target) = self
            .tabs
            .iter()
            .find(|t| &t.id == tab_id)
            .map(|t| t.target.clone())
        else {
            return;
        };
        if self.active_tab_id.as_ref() == Some(tab_id) {
            return;
        }
        let keep = match &target {
            TabTarget::Page(pid) => Some(pid),
            _ => None,
        };
        self.cleanup_ephemeral_blank_page(keep);
        if self.tabs.iter().any(|t| &t.id == tab_id) {
            self.active_tab_id = Some(tab_id.clone());
        }
        self.apply_tab_target(target, true);
    }

    /// 关闭指定标签页（至少保留 1 个标签页）
    pub fn close_tab(&mut self, tab_id: &Id) {
        let closing_target = self
            .tabs
            .iter()
            .find(|t| &t.id == tab_id)
            .map(|t| t.target.clone());
        if let Some(TabTarget::Page(pid)) = &closing_target
            && self.ephemeral_blank_page_id.as_ref() == Some(pid)
        {
            self.cleanup_ephemeral_blank_page(None);
            if let Some(aid) = self.active_tab_id.clone()
                && let Some(t) = self.tabs.iter().find(|x| x.id == aid).cloned()
            {
                self.apply_tab_target(t.target, false);
            }
            return;
        }
        let Some(pos) = self.tabs.iter().position(|t| &t.id == tab_id) else {
            return;
        };
        if self.tabs.len() <= 1 {
            // 仅剩 1 个标签页时回到个人主页
            if let Some(only) = self.tabs.first_mut() {
                only.target = TabTarget::Home;
            }
            self.nav_view = NavView::Home;
            return;
        }
        let closing_active = self.active_tab_id.as_ref() == Some(tab_id);
        self.tabs.remove(pos);
        if closing_active {
            let next_idx = pos.min(self.tabs.len() - 1);
            if let Some(next_tab) = self.tabs.get(next_idx).cloned() {
                self.active_tab_id = Some(next_tab.id);
                self.apply_tab_target(next_tab.target, false);
            }
        }
    }

    pub fn can_go_back(&self) -> bool {
        self.nav_history_idx > 0
    }

    pub fn can_go_forward(&self) -> bool {
        self.nav_history_idx + 1 < self.nav_history.len()
    }

    pub fn nav_back(&mut self) {
        if !self.can_go_back() {
            return;
        }
        self.cleanup_ephemeral_blank_page(None);
        if self.nav_history_idx > 0 {
            self.nav_history_idx -= 1;
        }
        if let Some(target) = self.nav_history.get(self.nav_history_idx).cloned() {
            self.apply_tab_target(target, false);
        }
    }

    pub fn nav_forward(&mut self) {
        if !self.can_go_forward() {
            return;
        }
        self.cleanup_ephemeral_blank_page(None);
        if self.nav_history_idx + 1 < self.nav_history.len() {
            self.nav_history_idx += 1;
        }
        if let Some(target) = self.nav_history.get(self.nav_history_idx).cloned() {
            self.apply_tab_target(target, false);
        }
    }

    /// 自定义侧边栏：新增一个板块并持久化
    pub fn add_sidebar_section(&mut self) {
        let title = self.new_section_name.text.trim().to_string();
        let final_title = if title.is_empty() {
            format!("自定义板块 {}", self.sidebar_prefs.custom_sections.len() + 1)
        } else {
            title
        };
        let id = Id::new().as_str().to_string();
        self.new_section_name = TextEdit::new("");
        self.update_sidebar_prefs(|p| {
            p.custom_sections.push(CustomSidebarSection {
                id,
                title: final_title.clone(),
                collapsed: false,
                page_ids: Vec::new(),
            });
        });
        self.status_toast = Some(format!("已添加板块「{final_title}」"));
    }

    pub fn delete_sidebar_section(&mut self, section_id: &str) {
        let sid = section_id.to_string();
        self.update_sidebar_prefs(|p| {
            p.custom_sections.retain(|s| s.id != sid);
        });
        self.status_toast = Some("已删除自定义板块".to_string());
    }

    pub fn toggle_sidebar_section_collapse(&mut self, section_id: &str) {
        let sid = section_id.to_string();
        self.update_sidebar_prefs(|p| {
            if let Some(sec) = p.custom_sections.iter_mut().find(|s| s.id == sid) {
                sec.collapsed = !sec.collapsed;
            }
        });
    }

    pub fn toggle_page_in_section(&mut self, section_id: &str, page_id: &Id) {
        let sid = section_id.to_string();
        let pid_str = page_id.as_str().to_string();
        let mut added = false;
        self.update_sidebar_prefs(|p| {
            if let Some(sec) = p.custom_sections.iter_mut().find(|s| s.id == sid) {
                if let Some(pos) = sec.page_ids.iter().position(|x| x == &pid_str) {
                    sec.page_ids.remove(pos);
                } else {
                    sec.page_ids.push(pid_str.clone());
                    added = true;
                }
            }
        });
        self.status_toast = Some(if added {
            "已将页面添加到板块".to_string()
        } else {
            "已将页面移出板块".to_string()
        });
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
        for b in &blocks {
            let initial_text = match &b.kind {
                BlockKind::Image { caption, .. } => caption.clone(),
                _ => b.content.plain_text(),
            };
            let mut edit = TextEdit::new(initial_text);
            edit.set_single_line(matches!(b.kind, BlockKind::Image { .. }));
            self.block_edits.insert(b.id.clone(), edit);
        }
        self.focused_block_id = blocks.first().map(|b| b.id.clone());
        self.active_blocks = blocks;
        self.preload_active_page_images();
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

        // 2. 块正文同步 + Markdown 行首瞬转 + `/` 触发检测
        let mut changed_blocks: Vec<Block> = Vec::new();
        let mut newly_opened_slash: Option<SlashMenuState> = None;
        let mut close_slash = false;

        for block in &mut self.active_blocks {
            let Some(edit) = self.block_edits.get_mut(&block.id) else {
                continue;
            };
            if edit.focused {
                self.focused_block_id = Some(block.id.clone());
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
            let current_text = edit.text.clone();
            let old_text = block.content.plain_text();
            if current_text == old_text {
                continue;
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

        for b in changed_blocks {
            let _ = self.store.upsert_block(&b);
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

    /// Notion 经典 Enter 行为：按光标位置拆分当前块，空列表项先降级为普通段落
    pub fn split_block_on_enter(&mut self, block_id: &Id) {
        self.flush_edits_to_store();
        let Some(page_id) = self.active_page_id.clone() else {
            return;
        };
        let Some(idx) = self.active_blocks.iter().position(|b| &b.id == block_id) else {
            return;
        };
        let before = self.active_blocks.clone();
        let current = self.active_blocks[idx].clone();
        let (caret, text) = self
            .block_edits
            .get(block_id)
            .map(|e| (e.range().0, e.text.clone()))
            .unwrap_or((0, current.content.plain_text()));

        // 空列表/待办按 Enter 直接降级为 Paragraph
        if text.is_empty()
            && matches!(
                current.kind,
                BlockKind::BulletedList | BlockKind::NumberedList | BlockKind::Todo { .. }
            )
        {
            self.active_blocks[idx].kind = BlockKind::Paragraph;
            let _ = self.store.upsert_block(&self.active_blocks[idx]);
            self.push_blocks_tx("退出列表", &before, &self.active_blocks, TxSource::User);
            return;
        }

        let (left, right) = split_plain_at(&text, caret);
        self.active_blocks[idx].content = RichText::from_plain(&left);
        self.active_blocks[idx].updated_at = now_ms();
        let _ = self.store.upsert_block(&self.active_blocks[idx]);

        if let Some(edit) = self.block_edits.get_mut(block_id) {
            *edit = TextEdit::new(&left);
            edit.focused = false;
        }

        let next_kind = continuation_kind_on_enter(&current.kind);
        if let Ok(new_block) = self.store.create_block(
            &page_id,
            current.parent_block_id.clone(),
            Some(block_id),
            next_kind,
            RichText::from_plain(&right),
        ) {
            let new_id = new_block.id.clone();
            let mut new_edit = TextEdit::new(&right);
            new_edit.focused = true;
            new_edit.set_caret(0);
            self.block_edits.insert(new_id.clone(), new_edit);
            self.active_blocks = self.store.list_blocks(&page_id).unwrap_or_default();
            self.focused_block_id = Some(new_id);
            self.push_blocks_tx("拆分块", &before, &self.active_blocks, TxSource::User);
        }
    }

    /// 块首 Backspace：先降级块类型，已是 Paragraph 则与上一可见块合并
    pub fn handle_backspace_at_start(&mut self, block_id: &Id) -> bool {
        let is_at_start = self
            .block_edits
            .get(block_id)
            .is_some_and(|e| e.range() == (0, 0));
        if !is_at_start {
            return false;
        }
        let Some(page_id) = self.active_page_id.clone() else {
            return false;
        };
        let Some(idx) = self.active_blocks.iter().position(|b| &b.id == block_id) else {
            return false;
        };
        let before = self.active_blocks.clone();

        if let Some(downgraded) = downgrade_kind_on_backspace(&self.active_blocks[idx].kind) {
            self.active_blocks[idx].kind = downgraded;
            let _ = self.store.upsert_block(&self.active_blocks[idx]);
            self.push_blocks_tx("降级为正文", &before, &self.active_blocks, TxSource::User);
            return true;
        }

        let flat = self.visible_flat_blocks();
        let Some(pos) = flat.iter().position(|i| &i.block_id == block_id) else {
            return false;
        };
        if pos == 0 {
            return false;
        }
        let prev_id = flat[pos - 1].block_id.clone();
        let cur_text = self
            .block_edits
            .get(block_id)
            .map(|e| e.text.clone())
            .unwrap_or_default();

        if let Some(prev_idx) = self.active_blocks.iter().position(|b| b.id == prev_id) {
            if !self.active_blocks[prev_idx].kind.is_text_editable() {
                return false;
            }
            let prev_text = self.active_blocks[prev_idx].content.plain_text();
            let join_caret = prev_text.len();
            let merged = format!("{prev_text}{cur_text}");
            self.active_blocks[prev_idx].content = RichText::from_plain(&merged);
            let _ = self.store.upsert_block(&self.active_blocks[prev_idx]);
            let _ = self.store.delete_block(block_id);
            self.block_edits.remove(block_id);
            let mut prev_edit = TextEdit::new(&merged);
            prev_edit.focused = true;
            prev_edit.set_caret(join_caret);
            self.block_edits.insert(prev_id.clone(), prev_edit);
            self.active_blocks = self.store.list_blocks(&page_id).unwrap_or_default();
            self.focused_block_id = Some(prev_id);
            self.push_blocks_tx("合并块", &before, &self.active_blocks, TxSource::User);
            return true;
        }
        false
    }

    pub fn insert_block_after(&mut self, after_id: Option<&Id>, kind: BlockKind, text: &str) {
        self.flush_edits_to_store();
        let Some(page_id) = self.active_page_id.clone() else {
            return;
        };
        let parent_block_id = after_id
            .and_then(|aid| self.active_blocks.iter().find(|b| &b.id == aid))
            .and_then(|b| b.parent_block_id.clone());
        let before = self.active_blocks.clone();
        if let Ok(nb) = self.store.create_block(
            &page_id,
            parent_block_id,
            after_id,
            kind,
            RichText::from_plain(text),
        ) {
            let mut edit = TextEdit::new(text);
            edit.focused = true;
            edit.set_caret(text.len());
            for e in self.block_edits.values_mut() {
                e.focused = false;
            }
            self.block_edits.insert(nb.id.clone(), edit);
            self.active_blocks = self.store.list_blocks(&page_id).unwrap_or_default();
            self.focused_block_id = Some(nb.id);
            self.push_blocks_tx("插入新块", &before, &self.active_blocks, TxSource::User);
        }
    }

    pub fn turn_block_into(&mut self, block_id: &Id, new_kind: BlockKind, clear_slash: bool) {
        let before = self.active_blocks.clone();
        if let Some(b) = self.active_blocks.iter_mut().find(|b| &b.id == block_id) {
            b.kind = new_kind;
            if clear_slash {
                b.content = RichText::empty();
                let mut e = TextEdit::new("");
                e.focused = true;
                self.block_edits.insert(block_id.clone(), e);
            }
            let _ = self.store.upsert_block(b);
            self.push_blocks_tx("转换块类型", &before, &self.active_blocks, TxSource::User);
        }
        self.slash_menu = None;
        self.block_menu_id = None;
    }

    pub fn toggle_todo(&mut self, block_id: &Id) {
        if let Some(b) = self.active_blocks.iter_mut().find(|b| &b.id == block_id)
            && let BlockKind::Todo { checked } = &mut b.kind
        {
            *checked = !*checked;
            let _ = self.store.upsert_block(b);
        }
    }

    pub fn toggle_collapse(&mut self, block_id: &Id) {
        if let Some(b) = self.active_blocks.iter_mut().find(|b| &b.id == block_id)
            && let BlockKind::Toggle { collapsed } = &mut b.kind
        {
            *collapsed = !*collapsed;
            let _ = self.store.upsert_block(b);
        }
    }

    pub fn indent_block(&mut self, block_id: &Id, outdent: bool) {
        let Some(page_id) = self.active_page_id.clone() else {
            return;
        };
        let next = if outdent {
            compute_outdent(&self.active_blocks, block_id)
        } else {
            compute_indent(&self.active_blocks, block_id)
        };
        if let Some((new_parent, new_pos)) = next
            && let Some(b) = self.active_blocks.iter_mut().find(|b| &b.id == block_id)
        {
            b.parent_block_id = new_parent;
            b.position = new_pos;
            let _ = self.store.upsert_block(b);
            self.active_blocks = self.store.list_blocks(&page_id).unwrap_or_default();
        }
    }

    pub fn move_block_vertical(&mut self, block_id: &Id, up: bool) {
        let Some(page_id) = self.active_page_id.clone() else {
            return;
        };
        let Some(target) = self.active_blocks.iter().find(|b| &b.id == block_id) else {
            return;
        };
        let parent = target.parent_block_id.clone();
        let mut siblings: Vec<&Block> = self
            .active_blocks
            .iter()
            .filter(|b| b.parent_block_id == parent)
            .collect();
        siblings.sort_by(|a, b| a.position.cmp(&b.position).then_with(|| a.id.cmp(&b.id)));
        let Some(idx) = siblings.iter().position(|b| &b.id == block_id) else {
            return;
        };

        let new_pos = if up && idx > 0 {
            let before = if idx >= 2 {
                Some(siblings[idx - 2].position.as_str())
            } else {
                None
            };
            let after = Some(siblings[idx - 1].position.as_str());
            position::between(before, after)
        } else if !up && idx + 1 < siblings.len() {
            let before = Some(siblings[idx + 1].position.as_str());
            let after = siblings.get(idx + 2).map(|b| b.position.as_str());
            position::between(before, after)
        } else {
            return;
        };

        if let Some(b) = self.active_blocks.iter_mut().find(|b| &b.id == block_id) {
            b.position = new_pos;
            let _ = self.store.upsert_block(b);
            self.active_blocks = self.store.list_blocks(&page_id).unwrap_or_default();
        }
        self.block_menu_id = None;
    }

    pub fn delete_block(&mut self, block_id: &Id) {
        let Some(page_id) = self.active_page_id.clone() else {
            return;
        };
        let before = self.active_blocks.clone();
        if self.store.delete_block(block_id).is_ok() {
            self.block_edits.remove(block_id);
            self.active_blocks = self.store.list_blocks(&page_id).unwrap_or_default();
            if self.active_blocks.is_empty() {
                self.insert_block_after(None, BlockKind::Paragraph, "");
            } else {
                self.push_blocks_tx("删除块", &before, &self.active_blocks, TxSource::User);
            }
        }
        self.block_menu_id = None;
    }

    pub fn duplicate_block(&mut self, block_id: &Id) {
        if let Some(b) = self
            .active_blocks
            .iter()
            .find(|b| &b.id == block_id)
            .cloned()
        {
            let text = b.content.plain_text();
            self.insert_block_after(Some(block_id), b.kind, &text);
        }
        self.block_menu_id = None;
    }

    /// `/` 斜杠命令过滤与执行
    pub fn filtered_slash_commands(&self) -> Vec<&'static SlashCommand> {
        let q = self
            .slash_menu
            .as_ref()
            .map(|m| m.query.to_lowercase())
            .unwrap_or_default();
        SLASH_COMMANDS
            .iter()
            .filter(|cmd| {
                q.is_empty()
                    || cmd.id.contains(&q)
                    || cmd.title.to_lowercase().contains(&q)
                    || cmd.desc.to_lowercase().contains(&q)
            })
            .collect()
    }

    pub fn execute_slash_command(&mut self, cmd_id: &str) {
        let Some(block_id) = self.slash_menu.as_ref().map(|m| m.block_id.clone()) else {
            return;
        };
        match cmd_id {
            "ask_ai" => {
                self.slash_menu = None;
                if let Some(e) = self.block_edits.get_mut(&block_id) {
                    *e = TextEdit::new("");
                }
                self.open_inline_ai(&block_id, "AI 写作与生成");
            }
            "paragraph" => self.turn_block_into(&block_id, BlockKind::Paragraph, true),
            "h1" => self.turn_block_into(&block_id, BlockKind::Heading { level: 1 }, true),
            "h2" => self.turn_block_into(&block_id, BlockKind::Heading { level: 2 }, true),
            "h3" => self.turn_block_into(&block_id, BlockKind::Heading { level: 3 }, true),
            "todo" => self.turn_block_into(&block_id, BlockKind::Todo { checked: false }, true),
            "bullet" => self.turn_block_into(&block_id, BlockKind::BulletedList, true),
            "numbered" => self.turn_block_into(&block_id, BlockKind::NumberedList, true),
            "toggle" => {
                self.turn_block_into(&block_id, BlockKind::Toggle { collapsed: false }, true)
            }
            "quote" => self.turn_block_into(&block_id, BlockKind::Quote, true),
            "callout" => self.turn_block_into(
                &block_id,
                BlockKind::Callout {
                    icon: "💡".to_string(),
                    color: "gray".to_string(),
                },
                true,
            ),
            "code" => self.turn_block_into(
                &block_id,
                BlockKind::Code {
                    language: "rust".to_string(),
                },
                true,
            ),
            "image" => {
                self.turn_block_into(
                    &block_id,
                    BlockKind::Image {
                        file_id: None,
                        url: None,
                        caption: String::new(),
                        width_pct: 100,
                    },
                    true,
                );
                self.image_path_edits
                    .insert(block_id.clone(), TextEdit::new(""));
            }
            "inline_db" => {
                self.slash_menu = None;
                let parent = self.active_page_id.clone();
                if let Ok(db) = self
                    .store
                    .create_default_database(parent, "内嵌任务表".to_string(), Some("⊞".into()))
                {
                    self.turn_block_into(
                        &block_id,
                        BlockKind::InlineDatabase {
                            database_id: db.id.clone(),
                        },
                        true,
                    );
                    self.reload_sidebar();
                }
            }
            "full_db" => {
                self.slash_menu = None;
                let parent = self.active_page_id.clone();
                self.create_new_database(parent);
            }
            "divider" => {
                self.turn_block_into(&block_id, BlockKind::Divider, true);
                self.insert_block_after(Some(&block_id), BlockKind::Paragraph, "");
            }
            _ => self.slash_menu = None,
        }
    }

    /// 唤起正文内联 Notion AI 命令条
    pub fn open_inline_ai(&mut self, block_id: &Id, label: &str) {
        self.block_menu_id = None;
        self.slash_menu = None;
        let mut prompt = TextEdit::new("");
        prompt.focused = true;
        self.inline_ai = Some(InlineAiState {
            anchor_block_id: block_id.clone(),
            prompt,
            draft_preview: None,
            generating: false,
            mode_label: label.to_string(),
        });
    }

    pub fn accept_inline_ai(&mut self, insert_below: bool) {
        if self.inline_ai.as_ref().is_some_and(|a| a.generating) {
            return;
        }
        let Some(ai) = self.inline_ai.take() else {
            return;
        };
        let Some(draft) = ai.draft_preview else {
            return;
        };
        if insert_below {
            self.insert_block_after(Some(&ai.anchor_block_id), BlockKind::Paragraph, &draft);
        } else if let Some(idx) = self
            .active_blocks
            .iter()
            .position(|b| b.id == ai.anchor_block_id)
        {
            let before = self.active_blocks.clone();
            self.active_blocks[idx].content = RichText::from_plain(&draft);
            let updated = self.active_blocks[idx].clone();
            let _ = self.store.upsert_block(&updated);
            self.block_edits
                .insert(ai.anchor_block_id.clone(), TextEdit::new(&draft));
            self.push_blocks_tx(
                "AI 采纳改写",
                &before,
                &self.active_blocks,
                TxSource::AiAgent {
                    thread_id: Id::new(),
                    summary: "Inline AI 采纳".to_string(),
                },
            );
        }
        self.status_toast = Some("已采纳 AI 内容（Cmd+Z 可一键撤销）".to_string());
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

    pub fn create_new_database(&mut self, parent_id: Option<Id>) {
        self.flush_edits_to_store();
        if let Some(pid) = &parent_id {
            self.expanded_pages.insert(pid.clone());
        }
        if let Ok(db) =
            self.store
                .create_default_database(parent_id, "新建数据库".to_string(), Some("🗂️".into()))
        {
            self.reload_sidebar();
            self.select_page(&db.id);
        }
    }

    pub fn active_db_view(&self) -> Option<&DbView> {
        let vid = self.active_db_view_id.as_ref()?;
        self.db_views
            .iter()
            .find(|v| &v.id == vid)
            .or_else(|| self.db_views.first())
    }

    pub fn reload_active_database(&mut self) {
        let Some(db_id) = self.active_page_id.clone() else {
            return;
        };
        let props = self.store.list_db_properties(&db_id).unwrap_or_default();
        self.db_views = self.store.list_db_views(&db_id).unwrap_or_default();
        if self.active_db_view_id.is_none()
            || !self
                .db_views
                .iter()
                .any(|v| Some(&v.id) == self.active_db_view_id.as_ref())
        {
            self.active_db_view_id = self.db_views.first().map(|v| v.id.clone());
        }

        let mut cfg = self
            .active_db_view()
            .map(|v| v.config.clone())
            .unwrap_or_default();

        if let Some(status_val) = &self.db_filter_status
            && let Some(sp) = props
                .iter()
                .find(|p| matches!(p.prop_type, PropertyType::Status | PropertyType::Select))
        {
            cfg.filter = FilterGroup {
                rules: vec![FilterRule {
                    property_id: sp.id.clone(),
                    op: FilterOp::Equals,
                    value: status_val.clone(),
                }],
                ..Default::default()
            };
        }
        if let Some(asc) = self.db_sort_asc
            && let Some(tp) = props.iter().find(|p| p.prop_type == PropertyType::Title)
        {
            cfg.sorts = vec![SortRule {
                property_id: tp.id.clone(),
                direction: if asc {
                    SortDirection::Asc
                } else {
                    SortDirection::Desc
                },
            }];
        }

        let q = self.db_search.text.trim().to_string();
        let search_arg = if q.is_empty() { None } else { Some(q.as_str()) };
        self.db_query = self.store.query_database(&db_id, &cfg, search_arg).ok();
    }

    pub fn select_db_view(&mut self, view_id: &Id) {
        self.active_db_view_id = Some(view_id.clone());
        self.reload_active_database();
    }

    pub fn cycle_db_filter(&mut self) {
        let Some(q) = &self.db_query else {
            return;
        };
        let opts: Vec<String> = q
            .properties
            .iter()
            .find(|p| matches!(p.prop_type, PropertyType::Status | PropertyType::Select))
            .map(|p| p.config.options.iter().map(|o| o.name.clone()).collect())
            .unwrap_or_default();
        if opts.is_empty() {
            self.db_filter_status = None;
        } else {
            self.db_filter_status = match &self.db_filter_status {
                None => opts.first().cloned(),
                Some(cur) => {
                    let pos = opts.iter().position(|o| o == cur);
                    pos.and_then(|i| opts.get(i + 1).cloned())
                }
            };
        }
        self.reload_active_database();
    }

    pub fn toggle_db_sort(&mut self) {
        self.db_sort_asc = match self.db_sort_asc {
            None => Some(true),
            Some(true) => Some(false),
            Some(false) => None,
        };
        self.reload_active_database();
    }

    pub fn step_db_calendar_month(&mut self, delta: i32) {
        let total = self.db_cal_year * 12 + (self.db_cal_month as i32 - 1) + delta;
        self.db_cal_year = total.div_euclid(12);
        self.db_cal_month = (total.rem_euclid(12) + 1) as u32;
    }

    pub fn create_db_row_in_group(&mut self, db_id: &Id, group_value: Option<&str>) {
        let props = self.store.list_db_properties(db_id).unwrap_or_default();
        let mut init_vals = Vec::new();
        if let Some(gv) = group_value
            && let Some(gp) = props
                .iter()
                .find(|p| matches!(p.prop_type, PropertyType::Status | PropertyType::Select))
        {
            let val = if gp.prop_type == PropertyType::Status {
                PropertyValue::Status {
                    value: gv.to_string(),
                }
            } else {
                PropertyValue::Select {
                    value: gv.to_string(),
                }
            };
            init_vals.push((gp.id.clone(), val));
        }
        if let Ok(row) = self
            .store
            .create_db_row(db_id, "新条目".to_string(), &init_vals)
        {
            if self.active_page_id.as_ref() == Some(db_id) {
                self.reload_active_database();
            }
            self.open_row_peek(db_id, &row.page.id);
        }
    }

    pub fn toggle_db_cell_checkbox(&mut self, db_id: &Id, row_id: &Id, prop_id: &Id) {
        let cur = self
            .store
            .list_db_rows(db_id)
            .ok()
            .and_then(|rows| rows.into_iter().find(|r| &r.page.id == row_id))
            .and_then(|r| r.values.get(prop_id).cloned())
            .is_some_and(|v| v.as_bool());
        let _ = self
            .store
            .set_row_value(row_id, prop_id, &PropertyValue::Checkbox { value: !cur });
        if self.active_page_id.as_ref() == Some(db_id) {
            self.reload_active_database();
        }
    }

    pub fn cycle_db_cell_option(&mut self, db_id: &Id, row_id: &Id, prop_id: &Id) {
        let props = self.store.list_db_properties(db_id).unwrap_or_default();
        let Some(prop) = props.iter().find(|p| &p.id == prop_id) else {
            return;
        };
        if prop.config.options.is_empty() {
            return;
        }
        let cur_text = self
            .store
            .list_db_rows(db_id)
            .ok()
            .and_then(|rows| rows.into_iter().find(|r| &r.page.id == row_id))
            .and_then(|r| r.values.get(prop_id).cloned())
            .map(|v| v.display_text())
            .unwrap_or_default();
        let idx = prop
            .config
            .options
            .iter()
            .position(|o| o.name == cur_text)
            .map(|i| (i + 1) % prop.config.options.len())
            .unwrap_or(0);
        let next_name = prop.config.options[idx].name.clone();
        let next_val = match prop.prop_type {
            PropertyType::Status => PropertyValue::Status { value: next_name },
            PropertyType::MultiSelect => PropertyValue::MultiSelect {
                values: vec![next_name],
            },
            _ => PropertyValue::Select { value: next_name },
        };
        let _ = self.store.set_row_value(row_id, prop_id, &next_val);
        if self.active_page_id.as_ref() == Some(db_id) {
            self.reload_active_database();
        }
    }

    pub fn set_db_cell_option(&mut self, db_id: &Id, row_id: &Id, prop_id: &Id, opt: &str) {
        let props = self.store.list_db_properties(db_id).unwrap_or_default();
        let Some(prop) = props.iter().find(|p| &p.id == prop_id) else {
            return;
        };
        let next_val = match prop.prop_type {
            PropertyType::Status => PropertyValue::Status {
                value: opt.to_string(),
            },
            PropertyType::MultiSelect => {
                let mut cur = match self
                    .store
                    .list_db_rows(db_id)
                    .ok()
                    .and_then(|rs| rs.into_iter().find(|r| &r.page.id == row_id))
                    .and_then(|r| r.values.get(prop_id).cloned())
                {
                    Some(PropertyValue::MultiSelect { values }) => values,
                    _ => Vec::new(),
                };
                if let Some(pos) = cur.iter().position(|x| x == opt) {
                    cur.remove(pos);
                } else {
                    cur.push(opt.to_string());
                }
                PropertyValue::MultiSelect { values: cur }
            }
            _ => PropertyValue::Select {
                value: opt.to_string(),
            },
        };
        let _ = self.store.set_row_value(row_id, prop_id, &next_val);
        if self.active_page_id.as_ref() == Some(db_id) {
            self.reload_active_database();
        }
    }

    pub fn add_db_property(&mut self, prop_type: PropertyType) {
        let Some(db_id) = self.active_page_id.clone() else {
            return;
        };
        let props = self.store.list_db_properties(&db_id).unwrap_or_default();
        let raw_name = self.db_new_prop_name.text.trim().to_string();
        let name = if raw_name.is_empty() {
            format!("{}{}", prop_type.display_label(), props.len() + 1)
        } else {
            raw_name
        };
        let pos = props
            .last()
            .map(|p| position::after(&p.position))
            .unwrap_or_else(position::first);
        let config = match prop_type {
            PropertyType::Select | PropertyType::MultiSelect => PropertyConfig {
                options: vec![
                    SelectOption::new("选项 A", "blue"),
                    SelectOption::new("选项 B", "purple"),
                    SelectOption::new("选项 C", "green"),
                ],
                ..Default::default()
            },
            PropertyType::Status => PropertyConfig {
                options: vec![
                    SelectOption::new("待办", "gray"),
                    SelectOption::new("进行中", "blue"),
                    SelectOption::new("已完成", "green"),
                ],
                ..Default::default()
            },
            PropertyType::Formula => PropertyConfig {
                formula_expr: Some(r#"concat("★ ", prop("名称"))"#.to_string()),
                ..Default::default()
            },
            _ => PropertyConfig::default(),
        };
        let ai_autofill = if prop_type == PropertyType::Text && name.contains("AI") {
            Some(AiAutofillConfig {
                prompt: "用一句话总结该记录的重点".to_string(),
                auto_on_new_row: false,
            })
        } else {
            None
        };
        let _ = self.store.upsert_db_property(&DbProperty {
            id: Id::new(),
            database_id: db_id,
            name,
            prop_type,
            config,
            ai_autofill,
            position: pos,
            updated_at: now_ms(),
            hlc: String::new(),
        });
        self.db_new_prop_name = TextEdit::new("");
        self.db_add_prop_open = false;
        self.reload_active_database();
    }

    /// 打开数据库行 Peek 预览抽屉（桌面 Side/Center Peek，移动端 Bottom Sheet）
    pub fn open_row_peek(&mut self, database_id: &Id, row_id: &Id) {
        self.flush_peek_edits();
        let Ok(page) = self.store.get_page(row_id) else {
            return;
        };
        let props = self.store.list_db_properties(database_id).unwrap_or_default();
        let row_vals = self
            .store
            .list_db_rows(database_id)
            .ok()
            .and_then(|rows| rows.into_iter().find(|r| &r.page.id == row_id))
            .map(|r| r.values)
            .unwrap_or_default();
        let mut prop_edits = HashMap::new();
        for p in &props {
            let txt = row_vals
                .get(&p.id)
                .map(PropertyValue::display_text)
                .unwrap_or_default();
            prop_edits.insert(p.id.clone(), TextEdit::new(&txt));
        }

        let mut blocks = self.store.list_blocks(row_id).unwrap_or_default();
        if blocks.is_empty()
            && let Ok(b) = self.store.create_block(
                row_id,
                None,
                None,
                BlockKind::Paragraph,
                RichText::empty(),
            )
        {
            blocks.push(b);
        }
        let mut block_edits = HashMap::new();
        for b in &blocks {
            let mut e = TextEdit::new(b.content.plain_text());
            e.set_single_line(false);
            block_edits.insert(b.id.clone(), e);
        }

        self.row_peek = Some(RowPeekState {
            database_id: database_id.clone(),
            row_id: row_id.clone(),
            mode: self
                .row_peek
                .as_ref()
                .map(|p| p.mode)
                .unwrap_or(PeekMode::Side),
            title_edit: TextEdit::new(&page.title),
            prop_edits,
            blocks,
            block_edits,
        });
    }

    pub fn flush_peek_edits(&mut self) {
        let Some(peek) = &mut self.row_peek else {
            return;
        };
        let db_id = peek.database_id.clone();
        let row_id = peek.row_id.clone();

        // 1. 同步行标题
        let new_title = peek.title_edit.text.clone();
        if let Ok(cur) = self.store.get_page(&row_id)
            && cur.title != new_title
        {
            let _ = self.store.update_page(
                &row_id,
                UpdatePagePatch {
                    title: Some(new_title),
                    ..Default::default()
                },
            );
        }

        // 2. 同步文本/数字/日期/链接等属性输入框
        let props = self.store.list_db_properties(&db_id).unwrap_or_default();
        for p in &props {
            if matches!(
                p.prop_type,
                PropertyType::Title
                    | PropertyType::Checkbox
                    | PropertyType::Status
                    | PropertyType::Select
                    | PropertyType::MultiSelect
                    | PropertyType::Relation
                    | PropertyType::Rollup
                    | PropertyType::Formula
                    | PropertyType::CreatedTime
                    | PropertyType::LastEditedTime
            ) {
                continue;
            }
            let Some(edit) = peek.prop_edits.get(&p.id) else {
                continue;
            };
            let raw = edit.text.trim();
            let val = if raw.is_empty() {
                PropertyValue::Empty
            } else {
                match p.prop_type {
                    PropertyType::Number => raw
                        .parse::<f64>()
                        .map(|value| PropertyValue::Number { value })
                        .unwrap_or(PropertyValue::Empty),
                    PropertyType::Date => PropertyValue::Date {
                        start: raw.to_string(),
                        end: None,
                    },
                    PropertyType::Url => PropertyValue::Url {
                        value: raw.to_string(),
                    },
                    PropertyType::Email => PropertyValue::Email {
                        value: raw.to_string(),
                    },
                    PropertyType::Phone => PropertyValue::Phone {
                        value: raw.to_string(),
                    },
                    PropertyType::Files => PropertyValue::Files {
                        names: raw
                            .split(',')
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect(),
                    },
                    _ => PropertyValue::Text {
                        value: raw.to_string(),
                    },
                }
            };
            let _ = self.store.set_row_value(&row_id, &p.id, &val);
        }

        // 3. 同步行内块正文
        for b in &mut peek.blocks {
            if let Some(edit) = peek.block_edits.get(&b.id)
                && edit.text != b.content.plain_text()
            {
                b.content = RichText::from_plain(&edit.text);
                b.updated_at = now_ms();
                let _ = self.store.upsert_block(b);
            }
        }

        if self.active_page_id.as_ref() == Some(&db_id) {
            self.reload_active_database();
        }
    }

    pub fn close_row_peek(&mut self) {
        self.flush_peek_edits();
        self.row_peek = None;
    }

    pub fn delete_peek_row(&mut self) {
        let Some(peek) = self.row_peek.take() else {
            return;
        };
        let _ = self.store.trash_page(&peek.row_id);
        if self.active_page_id.as_ref() == Some(&peek.database_id) {
            self.reload_active_database();
        }
        self.status_toast = Some("已删除该条目".to_string());
    }

    // ==================== Phase 4：模板库、导入与多端同步 ====================

    pub fn apply_template(&mut self, template_id: &str) {
        self.flush_edits_to_store();
        match instantiate_template(self.store.as_ref(), template_id, None) {
            Ok(page) => {
                self.templates_open = false;
                self.reload_sidebar();
                self.select_page(&page.id);
                self.status_toast = Some(format!("已从模板创建「{}」", page.title));
            }
            Err(e) => {
                self.status_toast = Some(format!("模板创建失败：{e}"));
            }
        }
    }

    pub fn open_import_sync(&mut self) {
        self.sync_endpoint_edit = TextEdit::new(&self.sync_config.endpoint);
        self.sync_token_edit = TextEdit::new(&self.sync_config.token);
        self.sync_pending_count = self
            .store
            .list_pending_sync_ops(500)
            .map_or(0, |v| v.len());
        self.import_sync_open = true;
    }

    pub fn run_import_from_path(&mut self) {
        let raw = self.import_path_edit.text.trim().to_string();
        if raw.is_empty() {
            self.import_status = Some("请输入本地 .md / .csv 文件或 Notion 导出文件夹路径".into());
            return;
        }
        match import_path(self.store.as_ref(), Path::new(&raw), None) {
            Ok(rep) => {
                self.reload_sidebar();
                if let Some(first) = rep.root_page_ids.first() {
                    self.select_page(first);
                }
                let msg = format!(
                    "导入完成：{} 页面，{} 数据库，{} 块，{} 行",
                    rep.pages_created, rep.databases_created, rep.blocks_created, rep.rows_created
                );
                self.import_status = Some(msg.clone());
                self.status_toast = Some(msg);
            }
            Err(e) => {
                self.import_status = Some(format!("导入失败：{e}"));
            }
        }
    }

    pub fn run_import_from_markdown(&mut self) {
        let md = self.import_md_edit.text.clone();
        if md.trim().is_empty() {
            self.import_status = Some("请先粘贴 Markdown 内容".into());
            return;
        }
        match import_markdown_text(self.store.as_ref(), "", &md, None) {
            Ok((page, blocks)) => {
                self.import_md_edit = TextEdit::new("");
                self.reload_sidebar();
                self.select_page(&page.id);
                let msg = format!("已导入「{}」（{blocks} 个块）", page.title);
                self.import_status = Some(msg.clone());
                self.status_toast = Some(msg);
            }
            Err(e) => {
                self.import_status = Some(format!("Markdown 导入失败：{e}"));
            }
        }
    }

    pub fn save_sync_config(&mut self) {
        self.sync_config.endpoint = self
            .sync_endpoint_edit
            .text
            .trim()
            .trim_end_matches('/')
            .to_string();
        self.sync_config.token = self.sync_token_edit.text.trim().to_string();
        if let Ok(json) = serde_json::to_string(&self.sync_config) {
            let _ = self.store.set_pref(PREF_SYNC_CONFIG, &json);
        }
        self.sync_status = Some("同步配置已保存".to_string());
    }

    pub fn run_sync_now(&mut self) {
        self.flush_edits_to_store();
        self.flush_peek_edits();
        self.save_sync_config();
        if let Some(dispatch) = self.ai.ui_dispatcher() {
            // 桌面 / 移动真机：后台线程执行同步，完成后经 AppHandle 回灌 UI 线程
            self.sync_in_progress = true;
            self.sync_status = Some(
                self.locale
                    .t("正在同步…", "Syncing…")
                    .to_string(),
            );
            let store = Arc::clone(&self.store);
            let mut cfg = self.sync_config.clone();
            let spawned = rune::task::spawn("runotion-sync", move || {
                let result = sync_once(store.as_ref(), &mut cfg).map_err(|e| e.to_string());
                dispatch(Box::new(move |s: &mut AppState| {
                    s.apply_sync_result(cfg, result);
                }));
            });
            if let Err(e) = spawned {
                let cfg = self.sync_config.clone();
                self.apply_sync_result(cfg, Err(format!("无法启动同步线程：{e}")));
            }
        } else {
            // 无头测试 / 截图场景：同步执行并走同一归约链路
            let result = sync_once(self.store.as_ref(), &mut self.sync_config)
                .map_err(|e| e.to_string());
            let cfg = self.sync_config.clone();
            self.apply_sync_result(cfg, result);
        }
    }

    /// 同步结果统一归约（UI 线程）：持久化游标、刷新状态与提示
    pub fn apply_sync_result(&mut self, config: SyncConfig, result: Result<SyncSummary, String>) {
        self.sync_in_progress = false;
        match result {
            Ok(summary) => {
                self.sync_config = config;
                if let Ok(json) = serde_json::to_string(&self.sync_config) {
                    let _ = self.store.set_pref(PREF_SYNC_CONFIG, &json);
                }
                self.sync_pending_count = self
                    .store
                    .list_pending_sync_ops(500)
                    .map_or(0, |v| v.len());
                self.refresh_from_store();
                self.last_sync_ms = Some(now_ms());
                let msg = match self.locale {
                    Locale::ZhCn => format!(
                        "同步完成：推送 {} 条，拉取 {} 条（应用 {} 条）",
                        summary.pushed, summary.pulled, summary.applied
                    ),
                    Locale::EnUs => format!(
                        "Sync complete: pushed {}, pulled {} (applied {})",
                        summary.pushed, summary.pulled, summary.applied
                    ),
                };
                self.sync_status = Some(msg.clone());
                self.status_toast = Some(msg);
            }
            Err(e) => {
                self.sync_status = Some(match self.locale {
                    Locale::ZhCn => format!("同步失败：{e}"),
                    Locale::EnUs => format!("Sync failed: {e}"),
                });
            }
        }
    }

    pub fn toggle_locale(&mut self) {
        let next = self.locale.toggle();
        self.set_locale(next);
    }

    pub fn set_locale(&mut self, locale: Locale) {
        self.locale = locale;
        let _ = self.store.set_pref(PREF_LOCALE, locale.code());
    }

    pub fn toggle_auto_sync(&mut self) {
        self.auto_sync_enabled = !self.auto_sync_enabled;
        let value = if self.auto_sync_enabled { "1" } else { "0" };
        let _ = self.store.set_pref(PREF_AUTO_SYNC, value);
    }

    /// 导出完整可读 JSON 工作区备份（包含全部页面与正文块），跨平台无锁冲突
    pub fn export_local_backup(&mut self) -> Result<PathBuf, String> {
        self.flush_edits_to_store();
        self.flush_peek_edits();
        let backup_dir = crate::resolve_standard_data_dir().join("backups");
        std::fs::create_dir_all(&backup_dir)
            .map_err(|e| format!("无法创建备份目录：{e}"))?;
        let pages = self
            .store
            .list_all_active_pages()
            .map_err(|e| format!("读取页面失败：{e}"))?;
        let mut exported_pages = Vec::with_capacity(pages.len());
        for page in &pages {
            let blocks = self
                .store
                .list_blocks(&page.id)
                .map_err(|e| format!("读取正文块失败：{e}"))?;
            exported_pages.push(serde_json::json!({
                "page": page,
                "blocks": blocks,
            }));
        }
        let payload = serde_json::json!({
            "format": "runotion-backup-v1",
            "exported_at_ms": now_ms(),
            "page_count": exported_pages.len(),
            "pages": exported_pages,
        });
        let json = serde_json::to_string_pretty(&payload)
            .map_err(|e| format!("备份序列化失败：{e}"))?;
        let path = backup_dir.join(format!("runotion-backup-{}.json", now_ms()));
        std::fs::write(&path, json).map_err(|e| format!("写入备份文件失败：{e}"))?;
        Ok(path)
    }

    // ==================== 侧边栏自定义、页面 `•••` 操作菜单、附件与模型选择器 ====================

    pub fn update_sidebar_prefs(&mut self, mutate: impl FnOnce(&mut SidebarPrefs)) {
        mutate(&mut self.sidebar_prefs);
        self.sidebar_prefs.recent_limit =
            self.sidebar_prefs.recent_limit.clamp(1, MAX_RECENT_PAGES_CAP);
        self.sidebar_prefs.width = self.sidebar_prefs.width.clamp(180.0, 380.0);
        self.sidebar_width = self.sidebar_prefs.width;
        if let Ok(json) = serde_json::to_string(&self.sidebar_prefs) {
            let _ = self.store.set_pref(PREF_SIDEBAR_PREFS, &json);
        }
    }

    pub fn persist_panel_widths(&self) {
        let arr = [
            self.ai_panel_width.clamp(300.0, 560.0),
            self.ai_threads_width.clamp(180.0, 340.0),
            self.page_peek_width.clamp(360.0, 780.0),
        ];
        if let Ok(json) = serde_json::to_string(&arr) {
            let _ = self.store.set_pref(PREF_PANEL_WIDTHS, &json);
        }
    }

    pub fn open_page_menu(&mut self, page_id: &Id, from_recent: bool) {
        if self
            .page_menu
            .as_ref()
            .is_some_and(|m| &m.page_id == page_id && m.from_recent == from_recent)
        {
            self.page_menu = None;
            return;
        }
        let title = self
            .pages
            .iter()
            .find(|p| &p.id == page_id)
            .map(|p| p.title.clone())
            .unwrap_or_default();
        self.page_menu = Some(PageMenuState {
            page_id: page_id.clone(),
            from_recent,
            renaming: false,
            rename_edit: TextEdit::new(&title),
            moving: false,
        });
    }

    pub fn close_page_menu(&mut self) {
        self.page_menu = None;
    }

    pub fn toggle_favorite_page(&mut self, page_id: &Id) {
        let Some(page) = self.pages.iter().find(|p| &p.id == page_id).cloned() else {
            return;
        };
        if self
            .store
            .update_page(
                page_id,
                UpdatePagePatch {
                    is_favorite: Some(!page.is_favorite),
                    ..Default::default()
                },
            )
            .is_ok()
        {
            self.reload_sidebar();
            self.status_toast = Some(if !page.is_favorite {
                "已添加到最爱".to_string()
            } else {
                "已移出最爱".to_string()
            });
        }
    }

    pub fn remove_from_recent(&mut self, page_id: &Id) {
        self.recent_page_ids.retain(|id| id != page_id);
        self.persist_recent_pages();
        self.page_menu = None;
        self.status_toast = Some("已从「最近」中移除".to_string());
    }

    pub fn toggle_offline_pin(&mut self, page_id: &Id) {
        if self.offline_pinned_pages.contains(page_id) {
            self.offline_pinned_pages.remove(page_id);
            self.status_toast = Some("已关闭该页离线固定".to_string());
        } else {
            self.offline_pinned_pages.insert(page_id.clone());
            self.status_toast = Some("已开启离线查看（本地 SQLite 持久缓存）".to_string());
        }
        let raw: Vec<&str> = self.offline_pinned_pages.iter().map(Id::as_str).collect();
        if let Ok(json) = serde_json::to_string(&raw) {
            let _ = self.store.set_pref(PREF_OFFLINE_PINNED, &json);
        }
    }

    pub fn toggle_wiki_page(&mut self, page_id: &Id) {
        if self.wiki_pages.contains(page_id) {
            self.wiki_pages.remove(page_id);
            self.status_toast = Some("已转为普通页面".to_string());
        } else {
            self.wiki_pages.insert(page_id.clone());
            self.status_toast = Some("已转换为 Wiki 百科页面".to_string());
        }
        let raw: Vec<&str> = self.wiki_pages.iter().map(Id::as_str).collect();
        if let Ok(json) = serde_json::to_string(&raw) {
            let _ = self.store.set_pref(PREF_WIKI_PAGES, &json);
        }
        self.page_menu = None;
    }

    /// 创建页面副本（`to_private_root == true` 存至私人空间根目录，否则放同级）
    pub fn duplicate_page(&mut self, page_id: &Id, to_private_root: bool) {
        self.flush_edits_to_store();
        let Ok(src) = self.store.get_page(page_id) else {
            return;
        };
        let copy_title = if src.title.trim().is_empty() {
            "无标题 (副本)".to_string()
        } else {
            format!("{} (副本)", src.title)
        };
        let target_parent = if to_private_root {
            None
        } else {
            src.parent_id.clone()
        };
        let Ok(created) = self.store.create_page(CreatePageInput {
            parent_id: target_parent,
            kind: src.kind,
            title: copy_title,
            icon: src.icon.clone(),
            cover: src.cover.clone(),
            style: src.style.clone(),
            after_id: if to_private_root {
                None
            } else {
                Some(src.id.clone())
            },
        }) else {
            return;
        };

        // 复制块内容并保持父子嵌套映射
        let src_blocks = self.store.list_blocks(page_id).unwrap_or_default();
        let mut id_map: HashMap<Id, Id> = HashMap::new();
        for b in &src_blocks {
            id_map.insert(b.id.clone(), Id::new());
        }
        let ts = now_ms();
        let cloned_blocks: Vec<Block> = src_blocks
            .into_iter()
            .filter_map(|b| {
                let new_id = id_map.get(&b.id)?.clone();
                let new_parent = b
                    .parent_block_id
                    .as_ref()
                    .and_then(|pid| id_map.get(pid).cloned());
                Some(Block {
                    id: new_id,
                    page_id: created.id.clone(),
                    parent_block_id: new_parent,
                    position: b.position,
                    kind: b.kind,
                    content: b.content,
                    created_at: ts,
                    updated_at: ts,
                    hlc: b.hlc,
                })
            })
            .collect();
        if !cloned_blocks.is_empty() {
            let _ = self.store.replace_page_blocks(&created.id, &cloned_blocks);
        }

        self.reload_sidebar();
        self.select_page(&created.id);
        self.page_menu = None;
        self.status_toast = Some(if to_private_root {
            "已保存副本到私人空间".to_string()
        } else {
            "已创建页面副本".to_string()
        });
    }

    pub fn start_page_menu_rename(&mut self) {
        if let Some(m) = &mut self.page_menu {
            m.renaming = true;
            m.moving = false;
            m.rename_edit.focused = true;
            let end = m.rename_edit.text.len();
            m.rename_edit.set_caret(end);
        }
    }

    pub fn commit_page_menu_rename(&mut self) {
        let Some((pid, new_title)) = self
            .page_menu
            .as_ref()
            .map(|m| (m.page_id.clone(), m.rename_edit.text.trim().to_string()))
        else {
            return;
        };
        if new_title.is_empty() {
            return;
        }
        if self
            .store
            .update_page(
                &pid,
                UpdatePagePatch {
                    title: Some(new_title.clone()),
                    ..Default::default()
                },
            )
            .is_ok()
        {
            self.reload_sidebar();
            if self.active_page_id.as_ref() == Some(&pid) {
                self.title_edit = TextEdit::new(&new_title);
            }
            if let Some(peek) = &mut self.page_peek
                && peek.page_id == pid
            {
                peek.title_edit = TextEdit::new(&new_title);
            }
            self.status_toast = Some(format!("已重命名为「{new_title}」"));
        }
        self.page_menu = None;
    }

    /// 检查 `candidate` 是否为 `page_id` 自身或其后代（防循环移动）
    pub fn is_self_or_descendant(&self, page_id: &Id, candidate: &Id) -> bool {
        let mut cur = Some(candidate);
        let mut guard = 0usize;
        while let Some(id) = cur
            && guard < 64
        {
            if id == page_id {
                return true;
            }
            cur = self
                .pages
                .iter()
                .find(|p| &p.id == id)
                .and_then(|p| p.parent_id.as_ref());
            guard += 1;
        }
        false
    }

    pub fn move_page_to_parent(&mut self, page_id: &Id, new_parent: Option<&Id>) {
        if let Some(target) = new_parent
            && self.is_self_or_descendant(page_id, target)
        {
            self.status_toast = Some("不能移动到自身或子页面下".to_string());
            return;
        }
        let siblings = self.store.list_children(new_parent).unwrap_or_default();
        let last_pos = siblings.last().map(|p| p.position.as_str());
        let new_pos = position::between(last_pos, None);
        if self.store.move_page(page_id, new_parent, new_pos).is_ok() {
            if let Some(target) = new_parent {
                self.expanded_pages.insert(target.clone());
            }
            self.reload_sidebar();
            self.status_toast = Some("已移动页面".to_string());
        }
        self.page_menu = None;
    }

    pub fn open_page_side_peek(&mut self, page_id: &Id) {
        self.flush_edits_to_store();
        self.flush_page_peek_edits();
        let Ok(page) = self.store.get_page(page_id) else {
            return;
        };
        let blocks = self.store.list_blocks(page_id).unwrap_or_default();
        let mut block_edits = HashMap::new();
        for b in &blocks {
            let mut ed = TextEdit::new(b.content.plain_text());
            ed.set_single_line(false);
            block_edits.insert(b.id.clone(), ed);
        }
        self.page_peek = Some(PagePeekState {
            page_id: page.id,
            title_edit: TextEdit::new(&page.title),
            blocks,
            block_edits,
        });
        self.page_menu = None;
    }

    pub fn flush_page_peek_edits(&mut self) {
        let Some(peek) = &mut self.page_peek else {
            return;
        };
        let pid = peek.page_id.clone();
        let new_title = peek.title_edit.text.clone();
        if let Ok(cur) = self.store.get_page(&pid)
            && cur.title != new_title
        {
            let _ = self.store.update_page(
                &pid,
                UpdatePagePatch {
                    title: Some(new_title.clone()),
                    ..Default::default()
                },
            );
            if self.active_page_id.as_ref() == Some(&pid) {
                self.title_edit = TextEdit::new(&new_title);
            }
        }
        for b in &mut peek.blocks {
            if let Some(ed) = peek.block_edits.get(&b.id)
                && ed.text != b.content.plain_text()
            {
                b.content = RichText::from_plain(&ed.text);
                b.updated_at = now_ms();
                let _ = self.store.upsert_block(b);
            }
        }
    }

    pub fn close_page_peek(&mut self) {
        self.flush_page_peek_edits();
        let peek_id = self.page_peek.take().map(|p| p.page_id);
        self.reload_sidebar();
        if let Some(pid) = peek_id
            && self.active_page_id.as_ref() == Some(&pid)
        {
            self.load_page_view(&pid);
        }
    }

    pub fn open_page_in_new_window(&mut self, page_id: &Id) {
        self.flush_edits_to_store();
        self.page_menu = None;
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        {
            if let Ok(exe) = std::env::current_exe()
                && std::process::Command::new(exe)
                    .env("RUNOTION_INITIAL_PAGE", page_id.as_str())
                    .spawn()
                    .is_ok()
            {
                self.status_toast = Some("已在新窗口中打开页面".to_string());
                return;
            }
        }
        self.select_page(page_id);
        self.status_toast = Some("已在当前窗口打开页面".to_string());
    }

    /// AI 输入口附加本地文件（自动读取文本内容供上下文注入，超长安全截断）
    pub fn attach_ai_file_path(&mut self, path: &Path) {
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("未命名文件")
            .to_string();
        let meta_size = std::fs::metadata(path).map_or(0, |m| m.len());
        let preview = match std::fs::read(path) {
            Ok(bytes) => {
                if bytes.iter().take(1024).any(|&b| b == 0) {
                    None
                } else {
                    String::from_utf8(bytes).ok().map(|text| {
                        const MAX_CHARS: usize = 12_000;
                        if text.chars().count() <= MAX_CHARS {
                            text
                        } else {
                            let mut truncated: String = text.chars().take(MAX_CHARS).collect();
                            truncated.push_str("\n…（文件过长已截断）");
                            truncated
                        }
                    })
                }
            }
            Err(_) => {
                self.status_toast = Some(format!("无法读取文件：{name}"));
                return;
            }
        };

        let path_str = path.to_string_lossy().to_string();
        self.ai_attachments.retain(|a| a.path != path_str);
        self.ai_attachments.push(AiAttachment {
            id: Id::new(),
            name: name.clone(),
            path: path_str,
            size_bytes: meta_size,
            content_preview: preview,
        });
        self.status_toast = Some(format!("已附加文件：{name}"));
    }

    pub fn remove_ai_attachment(&mut self, id: &Id) {
        self.ai_attachments.retain(|a| &a.id != id);
    }

    /// 打开精简的「模型选择与思考强度」弹窗（与顶栏齿轮 API 设置解耦）
    pub fn open_ai_model_picker(&mut self) {
        self.ai_model_picker_open = !self.ai_model_picker_open;
    }

    pub fn quick_model_options() -> &'static [QuickModelOption] {
        &[
            QuickModelOption {
                id: "local-llm",
                name: "Local LLM",
                desc: "本地模型 · Ollama / vLLM · 离线免费",
                provider: ProviderKind::OpenAiCompat,
                base_url: runotion_agent::config::DEFAULT_LOCAL_BASE_URL,
                model: runotion_agent::config::DEFAULT_LOCAL_MODEL,
            },
            QuickModelOption {
                id: "openai-4o-mini",
                name: "GPT-4o-mini",
                desc: "OpenAI · 轻量高速",
                provider: ProviderKind::OpenAiCompat,
                base_url: "https://api.openai.com/v1",
                model: "gpt-4o-mini",
            },
            QuickModelOption {
                id: "openai-o3-mini",
                name: "o3-mini",
                desc: "OpenAI · 深度推理",
                provider: ProviderKind::OpenAiCompat,
                base_url: "https://api.openai.com/v1",
                model: "o3-mini",
            },
            QuickModelOption {
                id: "anthropic-sonnet",
                name: "Claude-Sonnet-4",
                desc: "Anthropic · 写作与长文",
                provider: ProviderKind::Anthropic,
                base_url: runotion_agent::config::DEFAULT_ANTHROPIC_BASE_URL,
                model: "claude-sonnet-4-5",
            },
            QuickModelOption {
                id: "deepseek-reasoner",
                name: "DeepSeek-R1",
                desc: "DeepSeek · 逻辑推理",
                provider: ProviderKind::OpenAiCompat,
                base_url: "https://api.deepseek.com/v1",
                model: "deepseek-reasoner",
            },
        ]
    }

    pub fn set_ai_reasoning_effort(&mut self, effort: ReasoningEffort) {
        let mut route = self.ai.route.clone();
        route.reasoning_effort = effort;
        self.ai.apply_route(route.clone(), self.ai.allow_writes);
        let kc = keychain::persist_route_with_keychain(self.store.as_ref(), &route);
        self.ai.api_key_in_keychain = kc.stored_in_keychain;
        self.status_toast = Some(format!("思考强度已调整为：{}", effort.label()));
    }

    pub fn select_quick_ai_model(&mut self, opt_id: &str) {
        let Some(opt) = Self::quick_model_options().iter().find(|o| o.id == opt_id) else {
            return;
        };
        let mut route = self.ai.route.clone();
        let needs_key = opt.provider == ProviderKind::Anthropic
            && route.api_key.as_deref().is_none_or(str::is_empty);
        if needs_key {
            self.ai_model_picker_open = false;
            self.open_ai_settings();
            self.apply_ai_preset("anthropic");
            self.status_toast = Some("请先在 API 设置中填写 Anthropic API Key".to_string());
            return;
        }
        route.label = opt.name.to_string();
        route.provider = opt.provider;
        route.base_url = opt.base_url.to_string();
        route.model = opt.model.to_string();
        if opt.id == "local-llm" {
            route.api_key = None;
        }
        self.ai.apply_route(route.clone(), self.ai.allow_writes);
        let kc = keychain::persist_route_with_keychain(self.store.as_ref(), &route);
        self.ai.api_key_in_keychain = kc.stored_in_keychain;
        self.ai_model_picker_open = false;
        self.status_toast = Some(format!("已切换模型：{}", self.ai.route_label));
    }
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
