//! 应用状态共享数据类型、常量键名与 `/` 斜杠命令目录

use rune::TextEdit;
use runotion_agent::{ModelRoute, ProviderKind};
use runotion_core::{Block, DbProperty, Id, PropertyValue};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const PREF_SYNC_CONFIG: &str = "sync.config";
pub const PREF_LOCALE: &str = "ui.locale";
pub const PREF_THEME_MODE: &str = "ui.theme_mode";
pub const PREF_AUTO_SYNC: &str = "sync.auto_enabled";
pub const PREF_RECENT_PAGES: &str = "ui.recent_pages";
pub const PREF_SIDEBAR_PREFS: &str = "ui.sidebar_prefs";
pub const PREF_PANEL_WIDTHS: &str = "ui.panel_widths";
pub const PREF_OFFLINE_PINNED: &str = "ui.offline_pinned_pages";
pub const PREF_WIKI_PAGES: &str = "ui.wiki_pages";
pub(super) const MAX_RECENT_PAGES_CAP: usize = 8;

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
#[serde(default)]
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
    Trash,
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
    /// 打开预览时的原始标题快照，用于判断标题是否真的被编辑，避免未改动的旧值覆盖主编辑器
    pub original_title: String,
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
            // 不在界面输入框预填已持久化的真实密钥，留空表示沿用当前已存密钥
            api_key: TextEdit::new(""),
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
    /// 打开 Peek / 上次成功落盘时的标题基线，用于判断用户是否实际改过标题
    pub title_baseline: String,
    pub prop_edits: HashMap<Id, TextEdit>,
    /// 打开 Peek / 上次落盘时各属性输入框的基线文本，用于判断用户是否实际改动（避免覆盖外部新值）
    pub prop_baselines: HashMap<Id, String>,
    /// 打开 Peek 时一次性缓存的列定义与当前行值（避免每帧重建时全库查询）
    pub properties: Vec<DbProperty>,
    pub row_values: HashMap<Id, PropertyValue>,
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
        id: "file",
        icon: "📎",
        title: "文件附件 File",
        desc: "附加 PDF / ZIP / 代码等本地文件（支持拖入与同步）",
        category: "媒体块",
    },
    SlashCommand {
        id: "columns",
        icon: "▯▯",
        title: "双栏排版 2 Columns",
        desc: "左右并排两栏内容块",
        category: "进阶块",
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
        id: "toc",
        icon: "☰",
        title: "目录大纲 TOC",
        desc: "自动汇总当前页 H1–H3 标题并点击跳转",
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

