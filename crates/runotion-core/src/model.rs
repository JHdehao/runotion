use crate::id::Id;
use serde::{Deserialize, Serialize};

/// 统一节点类型：与 Notion 一致，数据库行本身也是完整页面
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PageKind {
    Page,
    Database,
    Row,
}

impl PageKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Page => "page",
            Self::Database => "database",
            Self::Row => "row",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "page" => Some(Self::Page),
            "database" => Some(Self::Database),
            "row" => Some(Self::Row),
            _ => None,
        }
    }
}

/// Notion 三字体风格
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FontFamily {
    #[default]
    Default,
    Serif,
    Mono,
}

/// 单页排版偏好（对齐 Notion 右上角 `•••` 面板）
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageStyle {
    pub font: FontFamily,
    pub small_text: bool,
    pub full_width: bool,
}

/// 页面封面
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PageCover {
    Gradient { id: String },
    Color { token: String },
    File { file_id: Id, position_y: f32 },
}

/// 页面/数据库/行核心记录
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub id: Id,
    pub parent_id: Option<Id>,
    pub kind: PageKind,
    pub title: String,
    pub icon: Option<String>,
    pub cover: Option<PageCover>,
    pub style: PageStyle,
    pub position: String,
    pub is_favorite: bool,
    pub trashed_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub hlc: String,
}

/// 行内富文本样式（对应 Notion 划词工具条）
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InlineMark {
    Bold,
    Italic,
    Underline,
    Strike,
    Code,
    Link { url: String },
    Color { token: String },
    BgColor { token: String },
}

/// `@` 提及胶囊目标（对应 `rune::TextEdit` 的 `PillStyle`）
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PillTarget {
    Page { page_id: Id },
    Date { iso: String },
    AiRef { label: String },
}

/// 行内片段：普通带样式文本 或 嵌入式胶囊
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InlineSegment {
    Text {
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        marks: Vec<InlineMark>,
    },
    Pill {
        target: PillTarget,
        label: String,
    },
}

/// 块内富文本序列
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RichText(pub Vec<InlineSegment>);

impl RichText {
    pub fn empty() -> Self {
        Self(Vec::new())
    }

    pub fn from_plain(text: impl Into<String>) -> Self {
        let s = text.into();
        if s.is_empty() {
            Self(Vec::new())
        } else {
            Self(vec![InlineSegment::Text {
                text: s,
                marks: Vec::new(),
            }])
        }
    }

    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        for seg in &self.0 {
            match seg {
                InlineSegment::Text { text, .. } => out.push_str(text),
                InlineSegment::Pill { label, .. } => out.push_str(label),
            }
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|seg| match seg {
            InlineSegment::Text { text, .. } => text.is_empty(),
            InlineSegment::Pill { .. } => false,
        })
    }
}

/// Notion 16+ 原生块类型
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BlockKind {
    Paragraph,
    Heading {
        level: u8,
    },
    BulletedList,
    NumberedList,
    Todo {
        checked: bool,
    },
    Toggle {
        collapsed: bool,
    },
    Quote,
    Callout {
        icon: String,
        color: String,
    },
    Divider,
    Code {
        language: String,
    },
    Image {
        file_id: Option<Id>,
        url: Option<String>,
        caption: String,
        width_pct: u8,
    },
    File {
        file_id: Option<Id>,
        name: String,
    },
    SimpleTable {
        has_header_row: bool,
        rows: Vec<Vec<String>>,
    },
    Math {
        expression: String,
    },
    Mermaid {
        source: String,
    },
    SubPage {
        target_page_id: Id,
    },
    InlineDatabase {
        database_id: Id,
    },
    ColumnList,
    Column {
        ratio: f32,
    },
    TableOfContents,
}

impl BlockKind {
    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::Paragraph => "paragraph",
            Self::Heading { .. } => "heading",
            Self::BulletedList => "bulleted_list",
            Self::NumberedList => "numbered_list",
            Self::Todo { .. } => "todo",
            Self::Toggle { .. } => "toggle",
            Self::Quote => "quote",
            Self::Callout { .. } => "callout",
            Self::Divider => "divider",
            Self::Code { .. } => "code",
            Self::Image { .. } => "image",
            Self::File { .. } => "file",
            Self::SimpleTable { .. } => "simple_table",
            Self::Math { .. } => "math",
            Self::Mermaid { .. } => "mermaid",
            Self::SubPage { .. } => "sub_page",
            Self::InlineDatabase { .. } => "inline_database",
            Self::ColumnList => "column_list",
            Self::Column { .. } => "column",
            Self::TableOfContents => "table_of_contents",
        }
    }

    pub fn is_text_editable(&self) -> bool {
        !matches!(
            self,
            Self::Divider
                | Self::Image { .. }
                | Self::File { .. }
                | Self::SubPage { .. }
                | Self::InlineDatabase { .. }
                | Self::ColumnList
                | Self::Column { .. }
                | Self::TableOfContents
        )
    }
}

/// 块实体（支持树形嵌套与分数排序）
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub id: Id,
    pub page_id: Id,
    pub parent_block_id: Option<Id>,
    pub kind: BlockKind,
    pub content: RichText,
    pub position: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub hlc: String,
}

/// FTS5 全文检索命中结果
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SearchHit {
    pub page_id: Id,
    pub block_id: Option<Id>,
    pub page_kind: PageKind,
    pub title: String,
    pub icon: Option<String>,
    pub snippet: String,
    pub rank: f64,
}

/// 变更来源（支撑用户 Undo/Redo 与 AI 变更一键回滚）
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TxSource {
    User,
    AiAgent { thread_id: Id, summary: String },
    Sync { device_id: String },
}

/// 事务历史记录（JSON 快照载荷便于任意复合操作原子撤销）
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TxRecord {
    pub id: Id,
    pub source: TxSource,
    pub summary: String,
    pub undo_payload_json: String,
    pub redo_payload_json: String,
    pub created_at: i64,
}

/// 多端同步操作类型
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncOpKind {
    Upsert,
    Delete,
}

impl SyncOpKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Upsert => "upsert",
            Self::Delete => "delete",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "upsert" => Some(Self::Upsert),
            "delete" => Some(Self::Delete),
            _ => None,
        }
    }
}

/// 本地待同步操作日志条目（Phase 4 Tailscale 增量同步直接消费）
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncOp {
    pub id: Id,
    pub entity_type: String,
    pub entity_id: Id,
    pub op_kind: SyncOpKind,
    pub payload_json: String,
    pub hlc: String,
    pub created_at: i64,
    pub synced: bool,
}

/// Phase 2 内置 AI 持久化会话线程
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiThread {
    pub id: Id,
    pub title: String,
    pub scope_json: String,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Phase 2 内置 AI 持久化消息记录
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiMessageRecord {
    pub id: Id,
    pub thread_id: Id,
    /// `"user"` | `"assistant"` | `"tool"`
    pub role: String,
    pub content: String,
    /// 扩展元数据 JSON（工具轨迹、Citations 页面列表等）
    pub meta_json: String,
    pub tx_id: Option<Id>,
    pub created_at: i64,
}
