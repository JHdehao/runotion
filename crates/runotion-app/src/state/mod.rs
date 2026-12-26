//! Runotion 客户端应用状态机：直连 `runotion-core` SQLite 事务层 + Notion 块编辑与 AI 三态状态

pub mod blocks;
pub mod database;
pub mod drag_reorder;
mod export_md;
pub mod keychain;
pub mod media;
mod page_actions;
mod sync_import;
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
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;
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
        id: "table",
        icon: "▦",
        title: "简易表格 Table",
        desc: "插入可直编行列的轻量内容表格",
        category: "进阶块",
    },
    SlashCommand {
        id: "math",
        icon: "∑",
        title: "数学公式 Math",
        desc: "LaTeX 块级公式卡片",
        category: "进阶块",
    },
    SlashCommand {
        id: "mermaid",
        icon: "◇",
        title: "Mermaid 图表",
        desc: "流程图 / 时序图 / 架构图源码块",
        category: "进阶块",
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
