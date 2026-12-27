//! 编辑器块操作、Markdown 快捷键、斜杠命令与内联 AI 状态流转

use super::{AppState, InlineAiState, SLASH_COMMANDS, SlashCommand};
use crate::i18n::Locale;
use rune::TextEdit;
use runotion_core::editor_ops::{
    compute_indent, compute_outdent, continuation_kind_on_enter, downgrade_kind_on_backspace,
    split_plain_at,
};
use runotion_core::import::parse_markdown_to_blocks;
use runotion_core::{Block, BlockKind, Id, RichText, Store, TxSource, now_ms, position};

/// 对整段纯文本切换对称行内 Markdown 标记（如 `**`、`*`、`` ` ``、`~~`）
pub fn toggle_markdown_wrap(text: &str, marker: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return format!("{marker}{marker}");
    }
    if trimmed.starts_with(marker)
        && trimmed.ends_with(marker)
        && trimmed.len() >= marker.len() * 2
    {
        let inner = &trimmed[marker.len()..trimmed.len() - marker.len()];
        return inner.to_string();
    }
    format!("{marker}{trimmed}{marker}")
}

/// 从 Markdown 文本中提取首个围栏代码块正文（供 AI 回复「复制代码」按钮使用）
pub fn extract_first_code_block(markdown: &str) -> Option<String> {
    let mut in_fence = false;
    let mut buf = Vec::new();
    for raw in markdown.lines() {
        let line = raw.trim_end_matches('\r');
        if line.trim_start().starts_with("```") {
            if in_fence {
                let code = buf.join("\n");
                return (!code.trim().is_empty()).then_some(code);
            }
            in_fence = true;
            continue;
        }
        if in_fence {
            buf.push(line);
        }
    }
    None
}

impl AppState {
    /// 对当前聚焦块应用/取消行内 Markdown 富文本样式（`**` / `*` / `` ` `` / `~~`），支持单步撤销
    pub fn toggle_inline_format(&mut self, marker: &str) -> bool {
        let Some(bid) = self.focused_block_id.clone() else {
            return false;
        };
        let Some(block) = self.active_blocks.iter().find(|b| b.id == bid) else {
            return false;
        };
        if !block.kind.is_text_editable() {
            return false;
        }
        let Some(edit) = self.block_edits.get_mut(&bid) else {
            return false;
        };
        let raw = edit.text.clone();
        let next = toggle_markdown_wrap(&raw, marker);
        if next == raw {
            return false;
        }
        let before = self.active_blocks.clone();
        *edit = TextEdit::new(&next);
        edit.set_single_line(false);
        edit.focused = true;
        edit.set_caret(next.len());
        if let Some(b) = self.active_blocks.iter_mut().find(|b| b.id == bid) {
            b.content = RichText::from_plain(&next);
            b.updated_at = now_ms();
            let _ = self.store.upsert_block(b);
        }
        self.push_blocks_tx("行内样式格式化", &before, &self.active_blocks, TxSource::User);
        true
    }

    /// 将 AI 助手的 Markdown 回复解析为结构化块插入当前页面（支持单步 `⌘Z` 撤销）
    pub fn insert_markdown_reply_to_active_page(&mut self, markdown: &str) -> usize {
        self.flush_edits_to_store();
        let Some(page_id) = self.active_page_id.clone() else {
            return 0;
        };
        let parsed = parse_markdown_to_blocks(markdown);
        if parsed.is_empty() {
            return 0;
        }
        let before = self.active_blocks.clone();
        let mut anchor = self
            .focused_block_id
            .clone()
            .filter(|fid| self.active_blocks.iter().any(|b| &b.id == fid))
            .or_else(|| self.active_blocks.last().map(|b| b.id.clone()));

        let mut inserted = 0usize;
        for (kind, text) in parsed {
            if let Ok(blk) = self.store.create_block(
                &page_id,
                None,
                anchor.as_ref(),
                kind,
                RichText::from_plain(&text),
            ) {
                let mut edit = TextEdit::new(&text);
                edit.set_single_line(false);
                self.block_edits.insert(blk.id.clone(), edit);
                anchor = Some(blk.id);
                inserted += 1;
            }
        }
        if inserted > 0 {
            self.active_blocks = self.store.list_blocks(&page_id).unwrap_or_default();
            self.push_blocks_tx("插入 AI 回复", &before, &self.active_blocks, TxSource::User);
            self.promote_ephemeral_if_edited();
            self.status_toast = Some(match self.locale {
                Locale::ZhCn => format!("已将 AI 回复拆为 {inserted} 个块插入当前页（⌘Z 可撤销）"),
                Locale::EnUs => format!("Inserted {inserted} block(s) into page (⌘Z to undo)"),
            });
        }
        inserted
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
            "file" => {
                self.turn_block_into(
                    &block_id,
                    BlockKind::File {
                        file_id: None,
                        name: String::new(),
                    },
                    true,
                );
            }
            "columns" => {
                self.slash_menu = None;
                let Some(page_id) = self.active_page_id.clone() else {
                    return;
                };
                let before = self.active_blocks.clone();
                self.turn_block_into(&block_id, BlockKind::ColumnList, true);
                if let (Ok(col_l), Ok(col_r)) = (
                    self.store.create_block(
                        &page_id,
                        Some(block_id.clone()),
                        None,
                        BlockKind::Column { ratio: 0.5 },
                        RichText::empty(),
                    ),
                    self.store.create_block(
                        &page_id,
                        Some(block_id.clone()),
                        None,
                        BlockKind::Column { ratio: 0.5 },
                        RichText::empty(),
                    ),
                ) {
                    let _ = self.store.create_block(
                        &page_id,
                        Some(col_l.id.clone()),
                        None,
                        BlockKind::Paragraph,
                        RichText::from_plain(self.locale.t("左栏内容…", "Left column…")),
                    );
                    let _ = self.store.create_block(
                        &page_id,
                        Some(col_r.id.clone()),
                        None,
                        BlockKind::Paragraph,
                        RichText::from_plain(self.locale.t("右栏内容…", "Right column…")),
                    );
                }
                self.load_page_view(&page_id);
                self.push_blocks_tx("插入双栏布局", &before, &self.active_blocks, TxSource::User);
            }
            "table" => {
                let default_rows = vec![
                    vec!["列 1".to_string(), "列 2".to_string(), "列 3".to_string()],
                    vec![String::new(), String::new(), String::new()],
                    vec![String::new(), String::new(), String::new()],
                ];
                self.turn_block_into(
                    &block_id,
                    BlockKind::SimpleTable {
                        has_header_row: true,
                        rows: default_rows.clone(),
                    },
                    true,
                );
                self.sync_table_cell_edits(&block_id, &default_rows);
            }
            "math" => {
                self.turn_block_into(
                    &block_id,
                    BlockKind::Math {
                        expression: String::new(),
                    },
                    true,
                );
            }
            "mermaid" => {
                let starter = "flowchart TD\n  A[Start] --> B[Runotion]".to_string();
                self.turn_block_into(
                    &block_id,
                    BlockKind::Mermaid {
                        source: starter.clone(),
                    },
                    true,
                );
                let mut ed = TextEdit::new(&starter);
                ed.set_single_line(false);
                self.block_edits.insert(block_id.clone(), ed);
            }
            "toc" => {
                self.turn_block_into(&block_id, BlockKind::TableOfContents, true);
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

    /// 粘贴多行 Markdown 时自动拆分为对应块序列（单行或无结构文本返回 `false` 交由原生粘贴处理）
    pub fn paste_markdown_into_block(&mut self, block_id: &Id, pasted: &str) -> bool {
        let normalized = pasted.replace("\r\n", "\n");
        if !normalized.contains('\n') {
            return false;
        }
        let parsed = runotion_core::import::parse_markdown_to_blocks(&normalized);
        if parsed.len() < 2 {
            let has_rich_single = parsed.first().is_some_and(|(k, _)| {
                !matches!(k, BlockKind::Paragraph)
            });
            if !has_rich_single {
                return false;
            }
        }
        let Some(page_id) = self.active_page_id.clone() else {
            return false;
        };
        self.flush_edits_to_store();
        let before = self.active_blocks.clone();
        let current_empty = self
            .active_blocks
            .iter()
            .find(|b| &b.id == block_id)
            .is_some_and(|b| b.content.is_empty() && matches!(b.kind, BlockKind::Paragraph));

        let mut iter = parsed.into_iter();
        let mut anchor = block_id.clone();
        let mut count = 0usize;

        if current_empty
            && let Some((first_kind, first_text)) = iter.next()
            && let Some(cur) = self.active_blocks.iter().find(|b| &b.id == block_id).cloned()
        {
            let mut updated = cur;
            updated.kind = first_kind;
            updated.content = RichText::from_plain(first_text);
            updated.updated_at = now_ms();
            if self.store.upsert_block(&updated).is_ok() {
                count += 1;
            }
        }

        for (kind, txt) in iter {
            if let Ok(new_b) = self.store.create_block(
                &page_id,
                None,
                Some(&anchor),
                kind,
                RichText::from_plain(txt),
            ) {
                anchor = new_b.id;
                count += 1;
            }
        }

        if count == 0 {
            return false;
        }
        self.load_page_view(&page_id);
        self.focused_block_id = Some(anchor.clone());
        if let Some(ed) = self.block_edits.get_mut(&anchor) {
            ed.focused = true;
        }
        self.push_blocks_tx(
            "粘贴 Markdown 拆块",
            &before,
            &self.active_blocks,
            TxSource::User,
        );
        self.status_toast = Some(match self.locale {
            crate::i18n::Locale::ZhCn => format!("已粘贴并自动拆分为 {count} 个块"),
            crate::i18n::Locale::EnUs => format!("Pasted & split into {count} blocks"),
        });
        true
    }

    /// 同步某简易表格块的单元格编辑缓冲
    pub fn sync_table_cell_edits(&mut self, block_id: &Id, rows: &[Vec<String>]) {
        self.table_cell_edits.retain(|(bid, _, _), _| bid != block_id);
        for (r_idx, r) in rows.iter().enumerate() {
            for (c_idx, cell) in r.iter().enumerate() {
                let mut te = TextEdit::new(cell);
                te.set_single_line(true);
                self.table_cell_edits
                    .insert((block_id.clone(), r_idx, c_idx), te);
            }
        }
    }

    pub fn table_add_row(&mut self, block_id: &Id) {
        self.flush_edits_to_store();
        let before = self.active_blocks.clone();
        let mut updated_rows = None;
        if let Some(b) = self.active_blocks.iter_mut().find(|b| &b.id == block_id)
            && let BlockKind::SimpleTable { ref mut rows, .. } = b.kind
        {
            let cols = rows.iter().map(Vec::len).max().unwrap_or(2).max(1);
            rows.push(vec![String::new(); cols]);
            updated_rows = Some(rows.clone());
            let _ = self.store.upsert_block(b);
        }
        if let Some(rows) = updated_rows {
            self.sync_table_cell_edits(block_id, &rows);
            self.push_blocks_tx("表格新增行", &before, &self.active_blocks, TxSource::User);
        }
    }

    pub fn table_add_col(&mut self, block_id: &Id) {
        self.flush_edits_to_store();
        let before = self.active_blocks.clone();
        let mut updated_rows = None;
        if let Some(b) = self.active_blocks.iter_mut().find(|b| &b.id == block_id)
            && let BlockKind::SimpleTable { ref mut rows, .. } = b.kind
        {
            let next_col_idx = rows.iter().map(Vec::len).max().unwrap_or(0) + 1;
            for (r_idx, r) in rows.iter_mut().enumerate() {
                if r_idx == 0 {
                    r.push(format!("列 {next_col_idx}"));
                } else {
                    r.push(String::new());
                }
            }
            updated_rows = Some(rows.clone());
            let _ = self.store.upsert_block(b);
        }
        if let Some(rows) = updated_rows {
            self.sync_table_cell_edits(block_id, &rows);
            self.push_blocks_tx("表格新增列", &before, &self.active_blocks, TxSource::User);
        }
    }

    pub fn table_remove_last_row(&mut self, block_id: &Id) {
        self.flush_edits_to_store();
        let before = self.active_blocks.clone();
        let mut updated_rows = None;
        if let Some(b) = self.active_blocks.iter_mut().find(|b| &b.id == block_id)
            && let BlockKind::SimpleTable { ref mut rows, .. } = b.kind
            && rows.len() > 1
        {
            rows.pop();
            updated_rows = Some(rows.clone());
            let _ = self.store.upsert_block(b);
        }
        if let Some(rows) = updated_rows {
            self.sync_table_cell_edits(block_id, &rows);
            self.push_blocks_tx("表格删除末行", &before, &self.active_blocks, TxSource::User);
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

}
