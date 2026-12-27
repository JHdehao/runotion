//! 桌面 + 移动端（iOS / Android）响应式三断点引擎
//!
//! 严禁把桌面布局硬缩放到手机：
//! - `Compact`  (< 640dp)  ：手机原生形态（底部 Tab Bar + 左缘抽屉 + 软键盘工具条 + Bottom Sheet）
//! - `Medium`   (640..1024)：平板/半屏分栏形态
//! - `Expanded` (>= 1024)  ：桌面宽屏形态（可折左侧栏 + 居中 720px 画布 + 右侧 AI 面板）

use rune::Cx;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewportClass {
    Compact,
    Medium,
    Expanded,
}

impl ViewportClass {
    pub fn from_width(width: f32) -> Self {
        if width < 640.0 {
            Self::Compact
        } else if width < 1024.0 {
            Self::Medium
        } else {
            Self::Expanded
        }
    }

    /// 结合设备平台与窗口宽高分类：移动端横竖屏切换时以短边判定手机形态，
    /// 避免手机横屏（如 844×390）跨过 640 阈值后错误落入桌面/平板布局。
    pub fn from_dimensions(width: f32, height: f32) -> Self {
        Self::from_dimensions_for(
            width,
            height,
            cfg!(any(target_os = "ios", target_os = "android")),
        )
    }

    pub fn from_dimensions_for(width: f32, height: f32, mobile_platform: bool) -> Self {
        if mobile_platform && width.min(height) < 640.0 {
            Self::Compact
        } else {
            Self::from_width(width)
        }
    }

    pub fn is_mobile(self) -> bool {
        matches!(self, Self::Compact)
    }
}

/// 当前帧布局几何参数（合并安全区与移动端软键盘避让高度）
#[derive(Clone, Copy, Debug)]
pub struct LayoutMetrics {
    pub width: f32,
    pub height: f32,
    pub class: ViewportClass,
    pub safe_top: f32,
    pub safe_right: f32,
    pub safe_bottom: f32,
    pub safe_left: f32,
    pub keyboard_inset: f32,
}

impl LayoutMetrics {
    pub fn from_cx<S>(cx: &Cx<S>) -> Self {
        let (w, h) = cx.window_size();
        let [top, right, bottom, left] = cx.safe_area();
        let kb = cx.keyboard_inset();
        Self {
            width: w,
            height: h,
            class: ViewportClass::from_dimensions(w, h),
            safe_top: top,
            safe_right: right,
            safe_bottom: bottom,
            safe_left: left,
            keyboard_inset: kb,
        }
    }

    pub fn is_mobile(&self) -> bool {
        self.class.is_mobile()
    }

    /// 底部内容需避让的高度（取系统 Home Bar 与软键盘两者较大值）
    pub fn bottom_clearance(&self) -> f32 {
        self.safe_bottom.max(self.keyboard_inset)
    }

    /// 横屏刘海/挖孔安全区需要避让的水平边距（取左右安全区较大值）
    pub fn horizontal_clearance(&self) -> f32 {
        self.safe_left.max(self.safe_right).max(0.0)
    }

    /// 正文区水平内边距（叠加左右安全区避让，防止横屏内容落入刘海/挖孔下方）
    pub fn content_h_pad(&self, full_width: bool) -> f32 {
        let base = if self.is_mobile() {
            18.0
        } else if full_width {
            48.0
        } else {
            64.0
        };
        base + self.horizontal_clearance()
    }

    /// 居中正文列最大宽（对齐 Notion 经典 720px 阅读列）
    pub fn content_max_w(&self, full_width: bool) -> f32 {
        if self.is_mobile() || full_width {
            self.width
        } else {
            720.0
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn mobile_landscape_keeps_compact_layout() {
        assert_eq!(
            ViewportClass::from_dimensions_for(844.0, 390.0, true),
            ViewportClass::Compact
        );
        assert_eq!(
            ViewportClass::from_dimensions_for(390.0, 844.0, true),
            ViewportClass::Compact
        );
        // 平板横屏仍按宽度断点走 Medium/Expanded
        assert_eq!(
            ViewportClass::from_dimensions_for(1180.0, 820.0, true),
            ViewportClass::Expanded
        );
        // 桌面端小高度窗口不受短边影响
        assert_eq!(
            ViewportClass::from_dimensions_for(1280.0, 400.0, false),
            ViewportClass::Expanded
        );
    }

    #[test]
    fn horizontal_safe_area_clearance_is_added_to_content_padding() {
        let mobile = LayoutMetrics {
            width: 844.0,
            height: 390.0,
            class: ViewportClass::Compact,
            safe_top: 0.0,
            safe_right: 0.0,
            safe_bottom: 21.0,
            safe_left: 44.0,
            keyboard_inset: 0.0,
        };
        assert_eq!(mobile.horizontal_clearance(), 44.0);
        assert_eq!(mobile.content_h_pad(false), 18.0 + 44.0);
        let desktop = LayoutMetrics {
            class: ViewportClass::Expanded,
            width: 1280.0,
            height: 860.0,
            safe_top: 0.0,
            safe_right: 0.0,
            safe_bottom: 0.0,
            safe_left: 0.0,
            keyboard_inset: 0.0,
        };
        assert_eq!(desktop.content_h_pad(true), 48.0);
    }
}
