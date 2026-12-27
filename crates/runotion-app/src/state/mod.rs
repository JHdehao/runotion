//! Runotion 客户端应用状态机：直连 `runotion-core` SQLite 事务层 + Notion 块编辑与 AI 三态状态

mod ai_settings;
pub mod blocks;
pub mod database;
pub mod drag_reorder;
mod editor;
mod export_md;
mod history;
pub mod keychain;
mod lifecycle;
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;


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
    /// 反向链接倒排索引缓存（页面切换 / 外部改库后失效重建）
    pub backlink_index: Option<wikilinks::BacklinkIndex>,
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
    /// 回收站中等待二次确认永久删除的页面 ID
    pub trash_confirm_id: Option<Id>,
    pub history_open: bool,
    pub recent_tx_records: Vec<(runotion_core::TxRecord, bool)>,
    /// 已确认永久不可应用的撤销/重做事务 ID（本会话内跳过，避免坏载荷卡死栈顶）
    pub discarded_tx_ids: HashSet<Id>,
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
    /// 内嵌数据库块查询结果缓存（按 database_id 索引，写入后失效重建）
    pub inline_db_queries: HashMap<Id, DatabaseQueryResult>,
    /// 表格视图单页渲染行数上限（超长数据库按窗口分批渲染，避免每帧构建上万节点）
    pub db_table_row_limit: usize,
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
    /// 同步 Token / AI Key 输入框是否临时明文显示（默认掩码）
    pub sync_token_revealed: bool,
    pub ai_key_revealed: bool,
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
    pub fn active_page(&self) -> Option<&Page> {
        let id = self.active_page_id.as_ref()?;
        self.pages.iter().find(|p| &p.id == id)
    }

    pub fn visible_flat_blocks(&self) -> Vec<FlatBlockItem> {
        flatten_visible_blocks(&self.active_blocks)
    }

    pub fn trash_page(&mut self, id: &Id) {
        if self.store.trash_page(id).is_ok() {
            if self.ephemeral_blank_page_id.as_ref() == Some(id) {
                self.ephemeral_blank_page_id = None;
            }
            let was_active = self.active_page_id.as_ref() == Some(id);
            self.reload_sidebar();
            if was_active {
                if let Some(next_pid) = self.pages.first().map(|p| p.id.clone()) {
                    // 优先激活已打开该页面的标签，否则新建标签，避免把 Home/AiHome 等无关标签篡改成页面标签
                    if let Some(tid) = self
                        .tabs
                        .iter()
                        .find(|t| t.target == TabTarget::Page(next_pid.clone()))
                        .map(|t| t.id.clone())
                    {
                        self.active_tab_id = Some(tid);
                        self.apply_tab_target(TabTarget::Page(next_pid), true);
                    } else {
                        self.open_in_new_tab(TabTarget::Page(next_pid));
                    }
                } else {
                    self.active_page_id = None;
                    self.title_edit = TextEdit::new("");
                    self.active_blocks.clear();
                    self.block_edits.clear();
                    self.image_path_edits.clear();
                    self.table_cell_edits.clear();
                    self.focused_block_id = None;
                    self.active_backlinks.clear();
                    self.nav_view = NavView::Home;
                    if let Some(tid) = self
                        .tabs
                        .iter()
                        .find(|t| t.target == TabTarget::Home)
                        .map(|t| t.id.clone())
                    {
                        self.active_tab_id = Some(tid);
                        self.apply_tab_target(TabTarget::Home, true);
                    } else {
                        self.open_in_new_tab(TabTarget::Home);
                    }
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
            self.trash_confirm_id = None;
            self.status_toast = Some("已恢复页面".to_string());
        }
    }

    pub fn purge_page(&mut self, id: &Id) {
        if self.store.purge_page(id).is_ok() {
            self.reload_sidebar();
            self.trash_confirm_id = None;
            self.status_toast = Some("已永久删除".to_string());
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
        } else {
            // 最后一个页面也被外部移除：清理残留编辑状态并回退主页，避免继续持有已不存在页面
            self.active_page_id = None;
            self.title_edit = TextEdit::new("");
            self.active_blocks.clear();
            self.block_edits.clear();
            self.image_path_edits.clear();
            self.table_cell_edits.clear();
            self.focused_block_id = None;
            self.active_backlinks.clear();
            self.nav_view = NavView::Home;
            if let Some(tid) = self
                .tabs
                .iter()
                .find(|t| t.target == TabTarget::Home)
                .map(|t| t.id.clone())
            {
                self.active_tab_id = Some(tid);
                self.apply_tab_target(TabTarget::Home, true);
            } else {
                self.open_in_new_tab(TabTarget::Home);
            }
        }
    }

    /// MCP 等外部写入后的轻量刷新：保留当前导航视图、焦点/光标、编辑缓冲与各类弹出菜单，
    /// 仅重载侧栏与当前页块内容（用户脏输入优先保留），避免把正在输入的用户打断。
    pub fn refresh_after_external_write(&mut self) {
        // 记录刷新前标题，用于判断标题输入框是否干净（未改动）以便跟随外部更新
        let old_title = self.active_page().map(|p| p.title.clone());
        self.reload_sidebar();
        let Some(pid) = self
            .active_page_id
            .clone()
            .filter(|id| self.pages.iter().any(|p| &p.id == id))
        else {
            // 当前页已被外部移入回收站/删除：回退到剩余首个页面或主页并清空缓冲
            if let Some(first) = self.pages.first().map(|p| p.id.clone()) {
                self.load_page_view(&first);
            } else {
                self.active_page_id = None;
                self.title_edit = TextEdit::new("");
                self.active_blocks.clear();
                self.block_edits.clear();
                self.image_path_edits.clear();
                self.table_cell_edits.clear();
                self.focused_block_id = None;
                self.active_backlinks.clear();
                self.nav_view = NavView::Home;
            }
            return;
        };
        if self
            .active_page()
            .is_some_and(|p| p.kind == PageKind::Database)
        {
            self.reload_active_database();
            self.refresh_row_peek_values();
            self.rebuild_inline_db_cache();
            return;
        }
        if let Ok(page) = self.store.get_page(&pid) {
            let clean = old_title.as_deref() == Some(self.title_edit.text.as_str());
            if clean && page.title != self.title_edit.text {
                let was_focused = self.title_edit.focused;
                let caret = self.title_edit.range().0;
                self.title_edit = TextEdit::new(&page.title);
                self.title_edit.focused = was_focused;
                let end = self.title_edit.text.len();
                self.title_edit.set_caret(caret.min(end));
            }
        }
        let Ok(blocks) = self.store.list_blocks(&pid) else {
            return;
        };
        let old_by_id: HashMap<Id, Block> = self
            .active_blocks
            .iter()
            .cloned()
            .map(|b| (b.id.clone(), b))
            .collect();
        let ids: HashSet<Id> = blocks.iter().map(|b| b.id.clone()).collect();
        self.image_path_edits.retain(|id, _| ids.contains(id));
        self.table_cell_edits
            .retain(|(id, _, _), _| ids.contains(id));
        let mut next_edits: HashMap<Id, TextEdit> = HashMap::new();
        for b in &blocks {
            if let Some(existing) = self.block_edits.get(&b.id) {
                let old_text = old_by_id
                    .get(&b.id)
                    .map(block_editable_text)
                    .unwrap_or_default();
                let mut edit = existing.clone();
                // 用户未改动的编辑缓冲（即使当前聚焦）也跟随外部新内容刷新；脏输入保持原样
                if edit.text == old_text {
                    let new_text = block_editable_text(b);
                    if new_text != old_text {
                        let was_focused = edit.focused;
                        let caret = edit.range().0;
                        edit = TextEdit::new(&new_text);
                        edit.set_single_line(false);
                        edit.focused = was_focused;
                        let end = edit.text.len();
                        edit.set_caret(caret.min(end));
                    }
                }
                // 已存在的 SimpleTable 块也要刷新单元格编辑缓冲（此前 continue 会跳过导致外部改动不可见）
                if let BlockKind::SimpleTable { rows, .. } = &b.kind {
                    let old_rows = old_by_id.get(&b.id).and_then(|old| match &old.kind {
                        BlockKind::SimpleTable { rows, .. } => Some(rows.as_slice()),
                        _ => None,
                    });
                    let valid: HashSet<(usize, usize)> = rows
                        .iter()
                        .enumerate()
                        .flat_map(|(r, row)| (0..row.len()).map(move |c| (r, c)))
                        .collect();
                    self.table_cell_edits
                        .retain(|(bid, r, c), _| bid != &b.id || valid.contains(&(*r, *c)));
                    for (r_idx, row) in rows.iter().enumerate() {
                        for (c_idx, cell) in row.iter().enumerate() {
                            let old_cell = old_rows
                                .and_then(|rs| rs.get(r_idx))
                                .and_then(|r| r.get(c_idx))
                                .map(String::as_str)
                                .unwrap_or("");
                            let key = (b.id.clone(), r_idx, c_idx);
                            match self.table_cell_edits.get_mut(&key) {
                                Some(te) => {
                                    if !te.focused && te.text == old_cell && te.text != *cell {
                                        te.text = cell.clone();
                                    }
                                }
                                None => {
                                    let mut te = TextEdit::new(cell);
                                    te.set_single_line(true);
                                    self.table_cell_edits.insert(key, te);
                                }
                            }
                        }
                    }
                }
                next_edits.insert(b.id.clone(), edit);
                continue;
            }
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
                    next_edits.insert(b.id.clone(), edit);
                }
                _ => {
                    let mut edit = TextEdit::new(block_editable_text(b));
                    edit.set_single_line(false);
                    next_edits.insert(b.id.clone(), edit);
                }
            }
        }
        self.block_edits = next_edits;
        if self
            .focused_block_id
            .as_ref()
            .is_none_or(|fid| !ids.contains(fid))
        {
            let fallback = blocks.first().map(|b| b.id.clone());
            if let Some(fb) = &fallback
                && let Some(edit) = self.block_edits.get_mut(fb)
            {
                edit.focused = true;
            }
            self.focused_block_id = fallback;
        }
        if let Some(menu) = &self.slash_menu
            && !ids.contains(&menu.block_id)
        {
            self.slash_menu = None;
        }
        if let Some(menu) = &self.wikilink_menu
            && !ids.contains(&menu.block_id)
        {
            self.wikilink_menu = None;
        }
        if self
            .block_menu_id
            .as_ref()
            .is_some_and(|id| !ids.contains(id))
        {
            self.block_menu_id = None;
        }
        if let Some(ai) = &self.inline_ai
            && !ids.contains(&ai.anchor_block_id)
        {
            self.inline_ai = None;
        }
        self.active_blocks = blocks;
        self.rebuild_inline_db_cache();
        self.preload_active_page_images();
        self.refresh_active_backlinks();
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
        self.open_palette_with_focus(true);
    }

    /// 移动端打开全屏搜索页：默认不抢焦点，避免进入搜索页或收起键盘时循环拉起输入法
    pub fn open_palette_mobile(&mut self) {
        self.open_palette_with_focus(false);
    }

    fn open_palette_with_focus(&mut self, auto_focus: bool) {
        self.mobile_drawer_open = false;
        self.palette_open = true;
        self.palette_query = TextEdit::new("");
        self.palette_query.focused = auto_focus;
        self.palette_idx = 0;
        self.refresh_palette_search();
    }

    pub fn close_palette(&mut self) {
        self.palette_open = false;
        self.palette_query.focused = false;
    }

    pub fn cycle_active_font(&mut self, font: FontFamily) {
        self.update_active_style(|s| s.font = font);
    }

}

/// 块当前真正渲染的可编辑文本（与主编辑器/预览侧栏保持一致）
fn block_editable_text(block: &Block) -> String {
    match &block.kind {
        BlockKind::Math { expression } => expression.clone(),
        BlockKind::Mermaid { source } => source.clone(),
        BlockKind::Image { caption, .. } => caption.clone(),
        _ => block.content.plain_text(),
    }
}
