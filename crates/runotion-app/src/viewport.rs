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
            class: ViewportClass::from_width(w),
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

    /// 正文区水平内边距
    pub fn content_h_pad(&self, full_width: bool) -> f32 {
        if self.is_mobile() {
            18.0
        } else if full_width {
            48.0
        } else {
            64.0
        }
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
