//! Runotion 1:1 Notion 视觉设计系统（全仓唯一色值与排版来源）
//!
//! - 严格对标 Notion 纸白（Light）与深炭（Dark）极度克制的明度层次
//! - 附带 Notion 10 色 Callout 柔彩语义盘与 Notion AI 紫光语义层
//! - 支持单页三字体（Default / Serif / Mono）与 Small Text 动态字阶

use rune::color::hex;
use rune::{Color, Shadow, TextStyle};
use runotion_core::{FontFamily, PageStyle};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeMode {
    #[default]
    Light,
    Dark,
    /// OLED 纯黑 + 液态玻璃层次的极致黑夜主题
    GlassMidnight,
    System,
}

impl ThemeMode {
    pub fn resolve_dark(self, system_dark: bool) -> bool {
        match self {
            Self::Light => false,
            Self::Dark | Self::GlassMidnight => true,
            Self::System => system_dark,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::GlassMidnight => "glass_midnight",
            Self::System => "system",
        }
    }

    pub fn from_code(raw: &str) -> Option<Self> {
        match raw.trim() {
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            "glass_midnight" => Some(Self::GlassMidnight),
            "system" => Some(Self::System),
            _ => None,
        }
    }

    pub fn toggle(self, system_dark: bool) -> Self {
        if self.resolve_dark(system_dark) {
            Self::Light
        } else {
            Self::Dark
        }
    }

    pub fn icon(self, system_dark: bool) -> &'static str {
        if self.resolve_dark(system_dark) {
            "☀"
        } else {
            "☾"
        }
    }
}

pub mod radius {
    pub const XS: f32 = 3.0;
    pub const SM: f32 = 4.0;
    pub const MD: f32 = 6.0;
    pub const LG: f32 = 10.0;
    pub const XL: f32 = 14.0;
    pub const PILL: f32 = 999.0;
}

/// 全仓语义调色板（严禁在其他文件直接写 hex/rgb/rgba）
#[derive(Clone, Copy, Debug)]
pub struct NotionTheme {
    pub dark: bool,
    pub glass: bool,
    // 画布与层级表面
    pub canvas: Color,
    pub sidebar: Color,
    pub surface: Color,
    pub surface_subtle: Color,
    pub hover: Color,
    pub active: Color,
    pub selection_bg: Color,
    // 文字层级
    pub ink: Color,
    pub ink_secondary: Color,
    pub ink_muted: Color,
    pub ink_placeholder: Color,
    pub ink_inverse: Color,
    // 线条与分割
    pub border: Color,
    pub border_strong: Color,
    pub divider: Color,
    // 品牌交互色
    pub blue: Color,
    pub blue_hover: Color,
    pub blue_soft: Color,
    pub danger: Color,
    pub danger_soft: Color,
    pub star_gold: Color,
    // 冷静单色强调语义层（取代彩色紫光，严格融入纸白 / 深炭主题）
    pub ai_accent: Color,
    pub ai_accent_hover: Color,
    pub ai_on_accent: Color,
    pub ai_soft: Color,
    pub ai_border: Color,
    pub ai_diff_bg: Color,
    pub ai_badge_bg: Color,
    // 代码块与封面
    pub code_bg: Color,
    pub quote_bar: Color,
    pub backdrop: Color,
    pub cover_warm_a: Color,
    pub cover_warm_b: Color,
}

fn c(code: &str) -> Color {
    hex(code).unwrap_or(Color::TRANSPARENT)
}

impl NotionTheme {
    pub fn resolve(dark: bool) -> Self {
        if dark { Self::dark() } else { Self::light() }
    }

    pub fn resolve_mode(mode: ThemeMode, system_dark: bool) -> Self {
        match mode {
            ThemeMode::Light => Self::light(),
            ThemeMode::Dark => Self::dark(),
            ThemeMode::GlassMidnight => Self::glass_midnight(),
            ThemeMode::System => Self::resolve(system_dark),
        }
    }

    /// Notion 经典纸白主题
    pub fn light() -> Self {
        let ink = c("#37352F");
        Self {
            dark: false,
            glass: false,
            canvas: c("#FFFFFF"),
            sidebar: c("#F7F7F5"),
            surface: c("#FFFFFF"),
            surface_subtle: c("#F1F1EF"),
            hover: ink.alpha(0.055),
            active: ink.alpha(0.085),
            selection_bg: c("#2383E2").alpha(0.18),
            ink,
            ink_secondary: c("#5F5E5B"),
            ink_muted: c("#787774"),
            ink_placeholder: ink.alpha(0.32),
            ink_inverse: c("#FFFFFF"),
            border: ink.alpha(0.09),
            border_strong: ink.alpha(0.16),
            divider: ink.alpha(0.09),
            blue: c("#2383E2"),
            blue_hover: c("#0077D4"),
            blue_soft: c("#2383E2").alpha(0.10),
            danger: c("#EB5757"),
            danger_soft: c("#EB5757").alpha(0.10),
            star_gold: c("#EAB308"),
            ai_accent: c("#2F3437"),
            ai_accent_hover: c("#1F2326"),
            ai_on_accent: c("#FFFFFF"),
            ai_soft: ink.alpha(0.045),
            ai_border: ink.alpha(0.14),
            ai_diff_bg: c("#F7F7F5"),
            ai_badge_bg: c("#ECECE9"),
            code_bg: c("#F7F6F3"),
            quote_bar: ink.alpha(0.85),
            backdrop: c("#0F0F0F").alpha(0.35),
            cover_warm_a: c("#EFECE8"),
            cover_warm_b: c("#E6E9EC"),
        }
    }

    /// Notion 经典深炭主题
    pub fn dark() -> Self {
        let white = c("#FFFFFF");
        Self {
            dark: true,
            glass: false,
            canvas: c("#191919"),
            sidebar: c("#202020"),
            surface: c("#252525"),
            surface_subtle: c("#2C2C2C"),
            hover: white.alpha(0.055),
            active: white.alpha(0.09),
            selection_bg: c("#2383E2").alpha(0.32),
            ink: white.alpha(0.84),
            ink_secondary: white.alpha(0.62),
            ink_muted: white.alpha(0.45),
            ink_placeholder: white.alpha(0.28),
            ink_inverse: c("#FFFFFF"),
            border: white.alpha(0.09),
            border_strong: white.alpha(0.16),
            divider: white.alpha(0.09),
            blue: c("#2383E2"),
            blue_hover: c("#3C94EC"),
            blue_soft: c("#2383E2").alpha(0.18),
            danger: c("#FF7369"),
            danger_soft: c("#FF7369").alpha(0.15),
            star_gold: c("#FACC15"),
            ai_accent: c("#E3E5E8"),
            ai_accent_hover: c("#FFFFFF"),
            ai_on_accent: c("#191919"),
            ai_soft: white.alpha(0.065),
            ai_border: white.alpha(0.16),
            ai_diff_bg: c("#232324"),
            ai_badge_bg: c("#2D2E30"),
            code_bg: c("#222222"),
            quote_bar: white.alpha(0.75),
            backdrop: c("#000000").alpha(0.58),
            cover_warm_a: c("#242527"),
            cover_warm_b: c("#1F2429"),
        }
    }

    /// 玻璃感极致黑夜主题：OLED 纯黑画布 + 半透明液态深墨玻璃层 + 冰白微光描边
    pub fn glass_midnight() -> Self {
        let white = c("#FFFFFF");
        Self {
            dark: true,
            glass: true,
            canvas: c("#000000"),
            sidebar: c("#07090E"),
            surface: c("#141821").alpha(0.80),
            surface_subtle: c("#1D2330").alpha(0.62),
            hover: white.alpha(0.08),
            active: white.alpha(0.14),
            selection_bg: c("#4C9AFF").alpha(0.30),
            ink: c("#F5F7FA"),
            ink_secondary: white.alpha(0.70),
            ink_muted: white.alpha(0.48),
            ink_placeholder: white.alpha(0.30),
            ink_inverse: c("#FFFFFF"),
            border: white.alpha(0.12),
            border_strong: white.alpha(0.22),
            divider: white.alpha(0.10),
            blue: c("#4C9AFF"),
            blue_hover: c("#74B2FF"),
            blue_soft: c("#4C9AFF").alpha(0.18),
            danger: c("#FF6B6B"),
            danger_soft: c("#FF6B6B").alpha(0.16),
            star_gold: c("#FACC15"),
            ai_accent: c("#F2F5FA"),
            ai_accent_hover: c("#FFFFFF"),
            ai_on_accent: c("#05070B"),
            ai_soft: white.alpha(0.075),
            ai_border: white.alpha(0.20),
            ai_diff_bg: c("#0D1017").alpha(0.90),
            ai_badge_bg: c("#1B212E").alpha(0.78),
            code_bg: c("#0E1117").alpha(0.90),
            quote_bar: white.alpha(0.72),
            backdrop: c("#000000").alpha(0.72),
            cover_warm_a: c("#0F131C"),
            cover_warm_b: c("#131A26"),
        }
    }

    /// Notion 10 色 Callout 背景色
    pub fn callout_bg(&self, token: &str) -> Color {
        if self.dark {
            match token {
                "blue" => c("#1D282E"),
                "purple" => c("#272133"),
                "green" => c("#1F2A24"),
                "yellow" => c("#2E281B"),
                "orange" => c("#30251C"),
                "red" => c("#332020"),
                "pink" => c("#31202B"),
                "brown" => c("#2A231E"),
                _ => c("#252525"),
            }
        } else {
            match token {
                "blue" => c("#E7F3F8"),
                "purple" => c("#F4F0F7"),
                "green" => c("#EDF3EC"),
                "yellow" => c("#FBF3DB"),
                "orange" => c("#FAEBDD"),
                "red" => c("#FDEBEC"),
                "pink" => c("#FAF1F5"),
                "brown" => c("#F4EEEE"),
                _ => c("#F1F1EF"),
            }
        }
    }

    /// Notion 数据库 Status / Select / MultiSelect 胶囊背景色
    pub fn tag_bg(&self, token: &str) -> Color {
        if self.dark {
            match token {
                "blue" => c("#1D3347"),
                "purple" => c("#342449"),
                "green" => c("#1E3829"),
                "yellow" => c("#423518"),
                "orange" => c("#472C19"),
                "red" => c("#4B2323"),
                "pink" => c("#442236"),
                "brown" => c("#3A2B22"),
                _ => c("#323232"),
            }
        } else {
            match token {
                "blue" => c("#D3E5EF"),
                "purple" => c("#E8DEEE"),
                "green" => c("#DBEDDB"),
                "yellow" => c("#FDECC8"),
                "orange" => c("#FADEC9"),
                "red" => c("#FFE2DD"),
                "pink" => c("#F5E0E9"),
                "brown" => c("#EEE0DA"),
                _ => c("#E3E2E0"),
            }
        }
    }

    /// Notion 数据库胶囊前景色
    pub fn tag_fg(&self, token: &str) -> Color {
        if self.dark {
            match token {
                "blue" => c("#8AC4F8"),
                "purple" => c("#C9A8F9"),
                "green" => c("#83D4A5"),
                "yellow" => c("#F3D27A"),
                "orange" => c("#F6B47B"),
                "red" => c("#FA9E98"),
                "pink" => c("#F29EC8"),
                "brown" => c("#D8B8A6"),
                _ => self.ink,
            }
        } else {
            match token {
                "blue" => c("#183347"),
                "purple" => c("#412454"),
                "green" => c("#1C3829"),
                "yellow" => c("#402C1B"),
                "orange" => c("#49290E"),
                "red" => c("#5D1715"),
                "pink" => c("#4C2337"),
                "brown" => c("#442A1E"),
                _ => self.ink,
            }
        }
    }

    /// 封面预设色
    pub fn cover_fill(&self, preset: &str) -> Color {
        match preset {
            "notion-lavender" => self.ai_badge_bg,
            "notion-slate" => self.surface_subtle,
            "notion-sky" => self.callout_bg("blue"),
            _ => self.cover_warm_a,
        }
    }

    pub fn popover_shadow(&self) -> Shadow {
        if self.dark {
            Shadow::core_animation(0.0, 8.0, 22.0, c("#000000").alpha(0.55))
        } else {
            Shadow::core_animation(0.0, 6.0, 18.0, c("#0F0F0F").alpha(0.12))
        }
    }

    pub fn ai_glow_shadow(&self) -> Shadow {
        if self.dark {
            Shadow::core_animation(0.0, 6.0, 18.0, c("#000000").alpha(0.45))
        } else {
            Shadow::core_animation(0.0, 4.0, 14.0, c("#0F0F0F").alpha(0.09))
        }
    }
}

/// Notion UI 固定字阶（侧栏 / 顶栏 / 菜单 / AI 界面）
pub mod ui_ty {
    use rune::TextStyle;

    pub const WORKSPACE: TextStyle = TextStyle::new(14.0, 600.0).lh(20.0).tracking(-0.15);
    pub const SIDEBAR_ITEM: TextStyle = TextStyle::new(13.5, 450.0).lh(18.0);
    pub const SIDEBAR_ACTIVE: TextStyle = TextStyle::new(13.5, 600.0).lh(18.0);
    pub const SIDEBAR_SECTION: TextStyle = TextStyle::new(11.5, 600.0).lh(15.0).tracking(0.2);
    pub const BREADCRUMB: TextStyle = TextStyle::new(13.5, 450.0).lh(18.0);
    pub const BTN: TextStyle = TextStyle::new(13.0, 500.0).lh(18.0);
    pub const CAPTION: TextStyle = TextStyle::new(12.0, 400.0).lh(16.0);
    pub const MICRO: TextStyle = TextStyle::new(11.0, 500.0).lh(14.0);
    pub const CODE_LANG: TextStyle = TextStyle::new(11.5, 500.0).lh(15.0).mono();
    pub const AI_HERO: TextStyle = TextStyle::new(26.0, 650.0).lh(34.0).tracking(-0.4);
    pub const MD_H1: TextStyle = TextStyle::new(17.5, 680.0).lh(25.0).tracking(-0.2);
    pub const MD_H2: TextStyle = TextStyle::new(15.5, 650.0).lh(23.0).tracking(-0.15);
    pub const MD_H3: TextStyle = TextStyle::new(14.0, 620.0).lh(21.0);
    pub const MD_BODY: TextStyle = TextStyle::new(13.5, 420.0).lh(21.0);
    pub const MD_CODE: TextStyle = TextStyle::new(12.5, 400.0).lh(19.0).mono();
}

/// 页面正文动态字阶（响应 Notion 单页 Default/Serif/Mono + Small Text 设置）
#[derive(Clone, Copy, Debug)]
pub struct PageTypography {
    pub title: TextStyle,
    pub h1: TextStyle,
    pub h2: TextStyle,
    pub h3: TextStyle,
    pub body: TextStyle,
    pub body_strike: TextStyle,
    pub quote: TextStyle,
    pub code: TextStyle,
}

impl PageTypography {
    pub fn from_style(style: &PageStyle) -> Self {
        let scale = if style.small_text { 0.875 } else { 1.0 };
        let apply_font = |ts: TextStyle| -> TextStyle {
            match style.font {
                FontFamily::Default => ts,
                FontFamily::Serif => ts.family(rune::Family::Named("Georgia")),
                FontFamily::Mono => ts.mono(),
            }
        };

        Self {
            title: apply_font(
                TextStyle::new(38.0 * scale, 700.0)
                    .lh(46.0 * scale)
                    .tracking(-0.7),
            ),
            h1: apply_font(
                TextStyle::new(28.0 * scale, 680.0)
                    .lh(36.0 * scale)
                    .tracking(-0.45),
            ),
            h2: apply_font(
                TextStyle::new(22.0 * scale, 650.0)
                    .lh(30.0 * scale)
                    .tracking(-0.3),
            ),
            h3: apply_font(
                TextStyle::new(18.0 * scale, 620.0)
                    .lh(26.0 * scale)
                    .tracking(-0.2),
            ),
            body: apply_font(TextStyle::new(15.5 * scale, 400.0).lh(24.0 * scale)),
            // rune::TextStyle 暂不暴露删除线属性；已完成待办通过勾选框与弱化色区分，
            // 不再误用斜体（斜体与删除线语义不同，会误导用户）
            body_strike: apply_font(
                TextStyle::new(15.5 * scale, 400.0).lh(24.0 * scale),
            ),
            quote: apply_font(TextStyle::new(15.5 * scale, 420.0).lh(24.0 * scale)),
            code: TextStyle::new(13.5 * scale, 400.0).lh(21.0 * scale).mono(),
        }
    }
}
