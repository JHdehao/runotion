//! Runotion 中英双语国际化（仅 `zh-CN` / `en-US`）

use serde::{Deserialize, Serialize};

/// 界面语言
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Locale {
    #[default]
    ZhCn,
    EnUs,
}

impl Locale {
    /// 在中英之间切换
    pub fn toggle(self) -> Self {
        match self {
            Self::ZhCn => Self::EnUs,
            Self::EnUs => Self::ZhCn,
        }
    }

    /// 标准语言代码
    pub fn code(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::EnUs => "en-US",
        }
    }

    /// 语言自称标签
    pub fn label(self) -> &'static str {
        match self {
            Self::ZhCn => "中文",
            Self::EnUs => "English",
        }
    }

    /// 根据当前语言选择对应文案
    pub fn t(self, zh: &'static str, en: &'static str) -> &'static str {
        match self {
            Self::ZhCn => zh,
            Self::EnUs => en,
        }
    }

    /// 从持久化文本解析语言（兼容语言代码与 serde 变体名）
    pub fn from_pref(raw: &str) -> Option<Self> {
        let cleaned = raw.trim().trim_matches('"');
        match cleaned {
            "zh-CN" | "ZhCn" | "zh_cn" | "zh" => Some(Self::ZhCn),
            "en-US" | "EnUs" | "en_us" | "en" => Some(Self::EnUs),
            _ => None,
        }
    }
}
