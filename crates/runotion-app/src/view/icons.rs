//! Runotion 统一矢量 SVG 图标库（24×24 网格，对齐 Notion / Lucide 冷静线性美学）
//!
//! - 彻底取代不同字体间高度飘忽、视觉过小的 Unicode 符号（`⌕`/`⌂`/`⚙`/`▤`/`⤢` 等）
//! - 所有图标使用 `stroke="currentColor"` 自动响应主题前景色与悬停态
//! - 桌面端与移动端分别提供清晰一致的黄金比例尺寸阶梯

use rune::{Color, El, Icon, icon};
use runotion_core::PageKind;

/// 渲染标准矢量图标（正方形盒，精确按 `size` 光栅化）
#[inline]
pub fn ic(glyph: &'static Icon, size: f32, color: Color) -> El {
    icon(glyph, size).color(color)
}

/// 根据页面类型返回单色线性图标
#[inline]
pub fn page_kind(kind: PageKind) -> &'static Icon {
    if kind == PageKind::Database {
        &TABLE
    } else {
        &FILE_TEXT
    }
}

/// 折叠尖角图标（收起 `>` / 展开 `∨`）
#[inline]
pub fn chevron_toggle(collapsed: bool) -> &'static Icon {
    if collapsed {
        &CHEVRON_RIGHT
    } else {
        &CHEVRON_DOWN
    }
}

/// 主题切换图标（暗色显示太阳，浅色显示月亮）
#[inline]
pub fn theme_icon(is_dark: bool) -> &'static Icon {
    if is_dark { &SUN } else { &MOON }
}

/// 全端图标尺寸规范（桌面端对齐 Notion Desktop；移动端对齐 Apple HIG / Notion iOS）
pub mod sz {
    // ── 桌面端 ──
    /// 侧栏主导航图标（搜索 / AI / 主页 / 模板库）
    pub const DESK_NAV: f32 = 17.0;
    /// 顶栏 / 侧栏 / AI 面板主操作按钮图标（收起侧栏 / 新建 / 星标 / 更多 / 设置 / 回收站 / 主题）
    pub const DESK_ACTION: f32 = 17.0;
    /// 侧栏页面行文档图标、标签页图标、编辑器块操作
    pub const DESK_ITEM: f32 = 16.0;
    /// 行尾悬停次操作（`+` / `•••` / 关闭 `×` / 前进后退 / 附件芯片）
    pub const DESK_SM: f32 = 15.0;
    /// 极轻量装饰尖角（折叠 `>`/`∨`、下拉三角）
    pub const DESK_CHEVRON: f32 = 14.0;
    /// AI 悬浮气泡图标
    pub const DESK_FAB: f32 = 22.0;

    // ── 移动端（390pt 真机触控比例）──
    /// 底部 4 键 Tab Bar 图标（主页 / 搜索 / AI / 新建）
    pub const MOB_TAB: f32 = 22.0;
    /// 顶部导航栏主操作图标（返回 / 主题 / 回收站 / 设置 / 星标 / 更多 / AI 新建）
    pub const MOB_NAV: f32 = 22.0;
    /// 首页「最近」大卡片图标、Bottom Sheet 三联动作大图标
    pub const MOB_CARD: f32 = 22.0;
    /// 首页列表项文档图标、搜索栏放大镜、输入框主按钮
    pub const MOB_ITEM: f32 = 19.0;
    /// 移动端次级行操作（列表右侧 `+`/`•••`、分组栏 `⊞`/`+`）
    pub const MOB_ACTION: f32 = 18.0;
    /// 移动端分组折叠尖角
    pub const MOB_CHEVRON: f32 = 16.0;
}

pub static SEARCH: Icon = Icon {
    name: "rn-search",
    view: 24.0,
    body: r#"<circle cx="11" cy="11" r="7.2" stroke="currentColor" stroke-width="1.9" fill="none"/><path d="M20.5 20.5L16.2 16.2" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" fill="none"/>"#,
};

pub static SPARKLE: Icon = Icon {
    name: "rn-sparkle",
    view: 24.0,
    body: r#"<path d="M12 2.5C13.1 7.6 16.4 10.9 21.5 12C16.4 13.1 13.1 16.4 12 21.5C10.9 16.4 7.6 13.1 2.5 12C7.6 10.9 10.9 7.6 12 2.5Z" fill="currentColor"/>"#,
};

pub static SPARKLE_OUTLINE: Icon = Icon {
    name: "rn-sparkle-outline",
    view: 24.0,
    body: r#"<path d="M12 3C13 7.8 16.2 11 21 12C16.2 13 13 16.2 12 21C11 16.2 7.8 13 3 12C7.8 11 11 7.8 12 3Z" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" fill="none"/>"#,
};

pub static HOME: Icon = Icon {
    name: "rn-home",
    view: 24.0,
    body: r#"<path d="M3.5 10.5L12 3.5L20.5 10.5V19.5C20.5 20.1 20.1 20.5 19.5 20.5H14.8V14.5H9.2V20.5H4.5C3.9 20.5 3.5 20.1 3.5 19.5V10.5Z" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

pub static LAYOUT_GRID: Icon = Icon {
    name: "rn-layout-grid",
    view: 24.0,
    body: r#"<rect x="3.5" y="3.5" width="7" height="7" rx="1.6" stroke="currentColor" stroke-width="1.85" fill="none"/><rect x="13.5" y="3.5" width="7" height="7" rx="1.6" stroke="currentColor" stroke-width="1.85" fill="none"/><rect x="3.5" y="13.5" width="7" height="7" rx="1.6" stroke="currentColor" stroke-width="1.85" fill="none"/><rect x="13.5" y="13.5" width="7" height="7" rx="1.6" stroke="currentColor" stroke-width="1.85" fill="none"/>"#,
};

pub static SQUARE_PEN: Icon = Icon {
    name: "rn-square-pen",
    view: 24.0,
    body: r#"<path d="M12.5 4H6C4.9 4 4 4.9 4 6V18C4 19.1 4.9 20 6 20H18C19.1 20 20 19.1 20 18V11.5" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round" fill="none"/><path d="M18.2 3.8C19 3 20.3 3 21.1 3.8C21.9 4.6 21.9 5.9 21.1 6.7L12.5 15.3L8.8 16.2L9.7 12.5L18.2 3.8Z" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

pub static FILE_TEXT: Icon = Icon {
    name: "rn-file-text",
    view: 24.0,
    body: r#"<path d="M6 3H14.5L19 7.5V20C19 20.6 18.6 21 18 21H6C5.4 21 5 20.6 5 20V4C5 3.4 5.4 3 6 3Z" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" fill="none"/><path d="M14 3.2V8H18.8M8.5 12H15.5M8.5 16H13.5" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

pub static TABLE: Icon = Icon {
    name: "rn-table",
    view: 24.0,
    body: r#"<rect x="3.5" y="4" width="17" height="16" rx="2" stroke="currentColor" stroke-width="1.85" fill="none"/><path d="M3.5 9.5H20.5M3.5 14.8H20.5M10 9.5V20" stroke="currentColor" stroke-width="1.8" fill="none"/>"#,
};

pub static SETTINGS: Icon = Icon {
    name: "rn-settings",
    view: 24.0,
    body: r#"<circle cx="12" cy="12" r="3.2" stroke="currentColor" stroke-width="1.85" fill="none"/><path d="M19.4 15A1.65 1.65 0 0 0 19.73 16.82L19.79 16.88A2 2 0 0 1 16.96 19.71L16.9 19.65A1.65 1.65 0 0 0 15.08 19.32A1.65 1.65 0 0 0 14.08 20.83V21A2 2 0 0 1 10.08 21V20.91A1.65 1.65 0 0 0 9 19.4A1.65 1.65 0 0 0 7.18 19.73L7.12 19.79A2 2 0 0 1 4.29 16.96L4.35 16.9A1.65 1.65 0 0 0 4.68 15.08A1.65 1.65 0 0 0 3.17 14.08H3A2 2 0 0 1 3 10.08H3.09A1.65 1.65 0 0 0 4.6 9A1.65 1.65 0 0 0 4.27 7.18L4.21 7.12A2 2 0 0 1 7.04 4.29L7.1 4.35A1.65 1.65 0 0 0 8.92 4.68H9A1.65 1.65 0 0 0 10 3.17V3A2 2 0 0 1 14 3V3.09A1.65 1.65 0 0 0 15 4.6A1.65 1.65 0 0 0 16.82 4.27L16.88 4.21A2 2 0 0 1 19.71 7.04L19.65 7.1A1.65 1.65 0 0 0 19.32 8.92V9A1.65 1.65 0 0 0 20.83 10H21A2 2 0 0 1 21 14H20.91A1.65 1.65 0 0 0 19.4 15Z" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

pub static TRASH: Icon = Icon {
    name: "rn-trash",
    view: 24.0,
    body: r#"<path d="M4 6.5H20M9 6.5V4.5C9 3.9 9.4 3.5 10 3.5H14C14.6 3.5 15 3.9 15 4.5V6.5M6.2 6.5L7.1 19.2C7.2 20 7.8 20.5 8.6 20.5H15.4C16.2 20.5 16.8 20 16.9 19.2L17.8 6.5M10 10.5V16.5M14 10.5V16.5" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

pub static SUN: Icon = Icon {
    name: "rn-sun",
    view: 24.0,
    body: r#"<circle cx="12" cy="12" r="4.2" stroke="currentColor" stroke-width="1.85" fill="none"/><path d="M12 2.8V5M12 19V21.2M4.8 4.8L6.4 6.4M17.6 17.6L19.2 19.2M2.8 12H5M19 12H21.2M4.8 19.2L6.4 17.6M17.6 6.4L19.2 4.8" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" fill="none"/>"#,
};

pub static MOON: Icon = Icon {
    name: "rn-moon",
    view: 24.0,
    body: r#"<path d="M20.2 14.5A8.2 8.2 0 1 1 9.5 3.8A6.6 6.6 0 0 0 20.2 14.5Z" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

pub static STAR: Icon = Icon {
    name: "rn-star",
    view: 24.0,
    body: r#"<path d="M12 3.2L14.7 8.7L20.8 9.6L16.4 13.9L17.4 20L12 17.1L6.6 20L7.6 13.9L3.2 9.6L9.3 8.7L12 3.2Z" stroke="currentColor" stroke-width="1.85" stroke-linejoin="round" fill="none"/>"#,
};

pub static STAR_FILLED: Icon = Icon {
    name: "rn-star-filled",
    view: 24.0,
    body: r#"<path d="M12 3.2L14.7 8.7L20.8 9.6L16.4 13.9L17.4 20L12 17.1L6.6 20L7.6 13.9L3.2 9.6L9.3 8.7L12 3.2Z" fill="currentColor" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/>"#,
};

pub static MORE_HORIZONTAL: Icon = Icon {
    name: "rn-more-horizontal",
    view: 24.0,
    body: r#"<circle cx="5.5" cy="12" r="1.8" fill="currentColor"/><circle cx="12" cy="12" r="1.8" fill="currentColor"/><circle cx="18.5" cy="12" r="1.8" fill="currentColor"/>"#,
};

pub static PLUS: Icon = Icon {
    name: "rn-plus",
    view: 24.0,
    body: r#"<path d="M12 5V19M5 12H19" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" fill="none"/>"#,
};

pub static CLOSE: Icon = Icon {
    name: "rn-close",
    view: 24.0,
    body: r#"<path d="M6.5 6.5L17.5 17.5M17.5 6.5L6.5 17.5" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" fill="none"/>"#,
};

pub static CHEVRON_LEFT: Icon = Icon {
    name: "rn-chevron-left",
    view: 24.0,
    body: r#"<path d="M15 5.5L8.5 12L15 18.5" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

pub static CHEVRON_RIGHT: Icon = Icon {
    name: "rn-chevron-right",
    view: 24.0,
    body: r#"<path d="M9 5.5L15.5 12L9 18.5" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

pub static CHEVRON_DOWN: Icon = Icon {
    name: "rn-chevron-down",
    view: 24.0,
    body: r#"<path d="M5.5 9L12 15.5L18.5 9" stroke="currentColor" stroke-width="2.0" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

pub static SIDEBAR_LEFT: Icon = Icon {
    name: "rn-sidebar-left",
    view: 24.0,
    body: r#"<rect x="3" y="4" width="18" height="16" rx="2.5" stroke="currentColor" stroke-width="1.8" fill="none"/><path d="M9 4V20" stroke="currentColor" stroke-width="1.8" fill="none"/>"#,
};

pub static SIDEBAR_RIGHT: Icon = Icon {
    name: "rn-sidebar-right",
    view: 24.0,
    body: r#"<rect x="3" y="4" width="18" height="16" rx="2.5" stroke="currentColor" stroke-width="1.8" fill="none"/><path d="M15 4V20" stroke="currentColor" stroke-width="1.8" fill="none"/>"#,
};

pub static CLOCK: Icon = Icon {
    name: "rn-clock",
    view: 24.0,
    body: r#"<circle cx="12" cy="12" r="8.5" stroke="currentColor" stroke-width="1.85" fill="none"/><path d="M12 7.5V12L15.2 14" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

pub static FLOAT_WINDOW: Icon = Icon {
    name: "rn-float-window",
    view: 24.0,
    body: r#"<rect x="4" y="8" width="12" height="12" rx="2" stroke="currentColor" stroke-width="1.85" fill="none"/><path d="M8.5 8V5.8C8.5 4.8 9.3 4 10.3 4H18.2C19.2 4 20 4.8 20 5.8V13.7C20 14.7 19.2 15.5 18.2 15.5H16" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" fill="none"/>"#,
};

pub static MAXIMIZE: Icon = Icon {
    name: "rn-maximize",
    view: 24.0,
    body: r#"<path d="M14.5 4H20V9.5M9.5 20H4V14.5M20 4L13.8 10.2M4 20L10.2 13.8" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

pub static ARROW_UP: Icon = Icon {
    name: "rn-arrow-up",
    view: 24.0,
    body: r#"<path d="M12 19V5.5M6.5 11L12 5.5L17.5 11" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

pub static STOP_SQUARE: Icon = Icon {
    name: "rn-stop-square",
    view: 24.0,
    body: r#"<rect x="6" y="6" width="12" height="12" rx="2.5" fill="currentColor"/>"#,
};

pub static SMILE: Icon = Icon {
    name: "rn-smile",
    view: 24.0,
    body: r#"<circle cx="12" cy="12" r="8.5" stroke="currentColor" stroke-width="1.85" fill="none"/><path d="M8.5 14.5C9.4 16 10.6 16.7 12 16.7C13.4 16.7 14.6 16 15.5 14.5" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" fill="none"/><circle cx="9.2" cy="9.8" r="1.15" fill="currentColor"/><circle cx="14.8" cy="9.8" r="1.15" fill="currentColor"/>"#,
};

pub static IMAGE: Icon = Icon {
    name: "rn-image",
    view: 24.0,
    body: r#"<rect x="3.5" y="4.5" width="17" height="15" rx="2.2" stroke="currentColor" stroke-width="1.85" fill="none"/><circle cx="8.8" cy="9.5" r="1.5" fill="currentColor"/><path d="M20.2 15.8L15.6 11.4L8 19.5" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

pub static GRIP_VERTICAL: Icon = Icon {
    name: "rn-grip-vertical",
    view: 24.0,
    body: r#"<circle cx="9" cy="6.5" r="1.5" fill="currentColor"/><circle cx="15" cy="6.5" r="1.5" fill="currentColor"/><circle cx="9" cy="12" r="1.5" fill="currentColor"/><circle cx="15" cy="12" r="1.5" fill="currentColor"/><circle cx="9" cy="17.5" r="1.5" fill="currentColor"/><circle cx="15" cy="17.5" r="1.5" fill="currentColor"/>"#,
};

pub static PEN_LINE: Icon = Icon {
    name: "rn-pen-line",
    view: 24.0,
    body: r#"<path d="M12 20H20.5M16.5 3.8C17.3 3 18.6 3 19.4 3.8C20.2 4.6 20.2 5.9 19.4 6.7L7.5 18.6L3.8 19.5L4.7 15.8L16.5 3.8Z" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

pub static EYE: Icon = Icon {
    name: "rn-eye",
    view: 24.0,
    body: r#"<path d="M2.5 12C4.5 7.5 8 5.5 12 5.5C16 5.5 19.5 7.5 21.5 12C19.5 16.5 16 18.5 12 18.5C8 18.5 4.5 16.5 2.5 12Z" stroke="currentColor" stroke-width="1.85" stroke-linejoin="round" fill="none"/><circle cx="12" cy="12" r="2.8" stroke="currentColor" stroke-width="1.85" fill="none"/>"#,
};
