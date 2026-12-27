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
        // 沿用锚点块所在容器，避免嵌套块中的 AI 回复逃逸到页面根级末尾
        let reply_parent = anchor.as_ref().and_then(|aid| {
            self.active_blocks
                .iter()
                .find(|b| &b.id == aid)
                .and_then(|b| b.parent_block_id.clone())
        });

        let mut inserted = 0usize;
        for (kind, text) in parsed {
            if let Ok(blk) = self.store.create_block(
                &page_id,
                reply_parent.clone(),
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
            let prev = self.active_blocks[idx].clone();
            self.active_blocks[idx].kind = BlockKind::Paragraph;
            if self.store.upsert_block(&self.active_blocks[idx]).is_ok() {
                self.push_blocks_tx("退出列表", &before, &self.active_blocks, TxSource::User);
            } else {
                self.active_blocks[idx] = prev;
            }
            return;
        }

        let (left, right) = split_plain_at(&text, caret);
        // 先创建右半块，再写入左半块；任一步失败即回滚，避免右半文本永久丢失
        let next_kind = continuation_kind_on_enter(&current.kind);
        let new_block = match self.store.create_block(
            &page_id,
            current.parent_block_id.clone(),
            Some(block_id),
            next_kind,
            RichText::from_plain(&right),
        ) {
            Ok(b) => b,
            Err(e) => {
                self.status_toast = Some(match self.locale {
                    crate::i18n::Locale::ZhCn => format!("拆分块失败：{e}"),
                    crate::i18n::Locale::EnUs => format!("Failed to split block: {e}"),
                });
                return;
            }
        };
        let prev_block = self.active_blocks[idx].clone();
        self.active_blocks[idx].content = RichText::from_plain(&left);
        self.active_blocks[idx].updated_at = now_ms();
        if let Err(e) = self.store.upsert_block(&self.active_blocks[idx]) {
            self.active_blocks[idx] = prev_block;
            let _ = self.store.delete_block(&new_block.id);
            self.status_toast = Some(match self.locale {
                crate::i18n::Locale::ZhCn => format!("拆分块失败：{e}"),
                crate::i18n::Locale::EnUs => format!("Failed to split block: {e}"),
            });
            return;
        }

        if let Some(edit) = self.block_edits.get_mut(block_id) {
            *edit = TextEdit::new(&left);
            edit.focused = false;
        }

        let new_id = new_block.id.clone();
        let mut new_edit = TextEdit::new(&right);
        new_edit.focused = true;
        new_edit.set_caret(0);
        self.block_edits.insert(new_id.clone(), new_edit);
        self.active_blocks = self.store.list_blocks(&page_id).unwrap_or_else(|_| {
            let mut blocks = self.active_blocks.clone();
            blocks.push(new_block.clone());
            blocks.sort_by(|a, b| {
                a.position
                    .cmp(&b.position)
                    .then_with(|| a.id.as_str().cmp(b.id.as_str()))
            });
            blocks
        });
        self.focused_block_id = Some(new_id);
        self.push_blocks_tx("拆分块", &before, &self.active_blocks, TxSource::User);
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
        // 非文本可编辑块（分隔线/图片/附件/子页面/内联数据库等）不参与块首降级或合并
        if !self.active_blocks[idx].kind.is_text_editable() {
            return false;
        }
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
            // 先将其所有直接子块改挂到前一个块，避免 delete_block 外键级联静默删除整个子树
            let child_ids: Vec<Id> = self
                .active_blocks
                .iter()
                .filter(|b| b.parent_block_id.as_ref() == Some(block_id))
                .map(|b| b.id.clone())
                .collect();
            for child_id in child_ids {
                if let Some(child) = self.active_blocks.iter_mut().find(|b| b.id == child_id) {
                    child.parent_block_id = Some(prev_id.clone());
                    child.updated_at = now_ms();
                    if let Ok(hlc) = self.store.next_hlc() {
                        child.hlc = hlc;
                    }
                    let _ = self.store.upsert_block(child);
                }
            }
            self.active_blocks[prev_idx].content = RichText::from_plain(&merged);
            let _ = self.store.upsert_block(&self.active_blocks[prev_idx]);
            let _ = self.store.delete_block(block_id);
            self.block_edits.remove(block_id);
            self.image_path_edits.remove(block_id);
            self.table_cell_edits.retain(|(bid, _, _), _| bid != block_id);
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
        let before = self.active_blocks.clone();
        let mut changed = false;
        if let Some(b) = self.active_blocks.iter_mut().find(|b| &b.id == block_id)
            && let BlockKind::Todo { checked } = &mut b.kind
        {
            *checked = !*checked;
            b.updated_at = now_ms();
            changed = self.store.upsert_block(b).is_ok();
        }
        if changed {
            self.push_blocks_tx("切换待办", &before, &self.active_blocks, TxSource::User);
        }
    }

    pub fn toggle_collapse(&mut self, block_id: &Id) {
        let before = self.active_blocks.clone();
        let mut changed = false;
        if let Some(b) = self.active_blocks.iter_mut().find(|b| &b.id == block_id)
            && let BlockKind::Toggle { collapsed } = &mut b.kind
        {
            *collapsed = !*collapsed;
            b.updated_at = now_ms();
            changed = self.store.upsert_block(b).is_ok();
        }
        if changed {
            self.push_blocks_tx("折叠/展开块", &before, &self.active_blocks, TxSource::User);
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
        let before = self.active_blocks.clone();
        if let Some((new_parent, new_pos)) = next
            && let Some(b) = self.active_blocks.iter_mut().find(|b| &b.id == block_id)
        {
            b.parent_block_id = new_parent;
            b.position = new_pos;
            b.updated_at = now_ms();
            if self.store.upsert_block(b).is_ok() {
                self.active_blocks = self.store.list_blocks(&page_id).unwrap_or(before.clone());
                self.push_blocks_tx(
                    if outdent { "取消缩进块" } else { "缩进块" },
                    &before,
                    &self.active_blocks,
                    TxSource::User,
                );
            } else {
                self.active_blocks = before;
            }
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

        let before = self.active_blocks.clone();
        if let Some(b) = self.active_blocks.iter_mut().find(|b| &b.id == block_id) {
            b.position = new_pos;
            b.updated_at = now_ms();
            if self.store.upsert_block(b).is_ok() {
                self.active_blocks = self.store.list_blocks(&page_id).unwrap_or(before.clone());
                self.push_blocks_tx(
                    if up { "上移块" } else { "下移块" },
                    &before,
                    &self.active_blocks,
                    TxSource::User,
                );
            } else {
                self.active_blocks = before;
            }
        }
        self.block_menu_id = None;
    }

    pub fn delete_block(&mut self, block_id: &Id) {
        let Some(page_id) = self.active_page_id.clone() else {
            return;
        };
        let before = self.active_blocks.clone();
        let deleted_idx = self
            .active_blocks
            .iter()
            .position(|b| &b.id == block_id);
        if self.store.delete_block(block_id).is_ok() {
            self.block_edits.remove(block_id);
            self.image_path_edits.remove(block_id);
            self.table_cell_edits.retain(|(bid, _, _), _| bid != block_id);
            self.active_blocks = self.store.list_blocks(&page_id).unwrap_or_default();
            if self.active_blocks.is_empty() {
                self.focused_block_id = None;
                // 删除最后一个块与补建占位段落合并为同一条事务，Undo 才能恢复被删块
                if let Ok(nb) = self.store.create_block(
                    &page_id,
                    None,
                    None,
                    BlockKind::Paragraph,
                    RichText::empty(),
                ) {
                    let new_id = nb.id.clone();
                    for e in self.block_edits.values_mut() {
                        e.focused = false;
                    }
                    let mut edit = TextEdit::new("");
                    edit.focused = true;
                    self.block_edits.insert(new_id.clone(), edit);
                    self.focused_block_id = Some(new_id);
                    self.title_edit.focused = false;
                    self.active_blocks = self.store.list_blocks(&page_id).unwrap_or_else(|_| vec![nb]);
                }
                self.push_blocks_tx("删除块", &before, &self.active_blocks, TxSource::User);
                self.prune_image_cache();
            } else {
                if self
                    .focused_block_id
                    .as_ref()
                    .is_none_or(|fid| !self.active_blocks.iter().any(|b| &b.id == fid))
                {
                    let idx = deleted_idx
                        .unwrap_or(0)
                        .min(self.active_blocks.len().saturating_sub(1));
                    let fallback_id = self.active_blocks[idx].id.clone();
                    self.focused_block_id = Some(fallback_id.clone());
                    for (id, edit) in &mut self.block_edits {
                        edit.focused = id == &fallback_id;
                    }
                    self.title_edit.focused = false;
                }
                self.push_blocks_tx("删除块", &before, &self.active_blocks, TxSource::User);
                self.prune_image_cache();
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
                let before = self.active_blocks.clone();
                if let Some(idx) = self
                    .active_blocks
                    .iter()
                    .position(|b| b.id == block_id)
                {
                    self.active_blocks[idx].content = RichText::empty();
                    self.active_blocks[idx].updated_at = now_ms();
                    let updated = self.active_blocks[idx].clone();
                    if self.store.upsert_block(&updated).is_ok() {
                        self.push_blocks_tx(
                            "调用 AI 写作",
                            &before,
                            &self.active_blocks,
                            TxSource::User,
                        );
                    }
                }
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
                let Some(idx) = self.active_blocks.iter().position(|b| b.id == block_id) else {
                    return;
                };
                let original = self.active_blocks[idx].clone();
                let mut converted = original.clone();
                converted.kind = BlockKind::ColumnList;
                converted.content = RichText::empty();
                converted.updated_at = now_ms();
                if self.store.upsert_block(&converted).is_err() {
                    return;
                }
                let mut created_ids: Vec<Id> = Vec::new();
                let build = (|| -> Result<(), String> {
                    let col_l = self
                        .store
                        .create_block(
                            &page_id,
                            Some(block_id.clone()),
                            None,
                            BlockKind::Column { ratio: 0.5 },
                            RichText::empty(),
                        )
                        .map_err(|e| e.to_string())?;
                    created_ids.push(col_l.id.clone());
                    let col_r = self
                        .store
                        .create_block(
                            &page_id,
                            Some(block_id.clone()),
                            Some(&col_l.id),
                            BlockKind::Column { ratio: 0.5 },
                            RichText::empty(),
                        )
                        .map_err(|e| e.to_string())?;
                    created_ids.push(col_r.id.clone());
                    let p_l = self
                        .store
                        .create_block(
                            &page_id,
                            Some(col_l.id.clone()),
                            None,
                            BlockKind::Paragraph,
                            RichText::from_plain(self.locale.t("左栏内容…", "Left column…")),
                        )
                        .map_err(|e| e.to_string())?;
                    created_ids.push(p_l.id.clone());
                    let p_r = self
                        .store
                        .create_block(
                            &page_id,
                            Some(col_r.id.clone()),
                            None,
                            BlockKind::Paragraph,
                            RichText::from_plain(self.locale.t("右栏内容…", "Right column…")),
                        )
                        .map_err(|e| e.to_string())?;
                    created_ids.push(p_r.id.clone());
                    Ok(())
                })();
                if let Err(e) = build {
                    // 子块创建失败：逆序清理已建子块并恢复原块，不推送半成品事务
                    for id in created_ids.iter().rev() {
                        let _ = self.store.delete_block(id);
                    }
                    let _ = self.store.upsert_block(&original);
                    self.status_toast = Some(match self.locale {
                        crate::i18n::Locale::ZhCn => format!("插入双栏布局失败：{e}"),
                        crate::i18n::Locale::EnUs => format!("Failed to insert columns: {e}"),
                    });
                    return;
                }
                self.active_blocks[idx] = converted;
                let mut e = TextEdit::new("");
                e.focused = true;
                self.block_edits.insert(block_id.clone(), e);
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
                    self.rebuild_inline_db_cache();
                    self.reload_sidebar();
                }
            }
            "full_db" => {
                self.slash_menu = None;
                let parent = self.active_page_id.clone();
                // 先清空触发的 `/full_db` 文本并落库，再跳转到新数据库页，避免垃圾段落残留在原页面
                self.turn_block_into(&block_id, BlockKind::Paragraph, true);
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
        let paste_parent = self
            .active_blocks
            .iter()
            .find(|b| &b.id == block_id)
            .and_then(|b| b.parent_block_id.clone());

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
                paste_parent.clone(),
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::state::SlashMenuState;

    #[test]
    fn backspace_merge_reparents_children_before_delete() {
        let mut st = AppState::new_in_memory().unwrap();
        let page_id = st.active_page_id.clone().unwrap();
        let b0 = st.active_blocks[0].id.clone();
        let b1 = st
            .store
            .create_block(
                &page_id,
                None,
                Some(&b0),
                BlockKind::Paragraph,
                RichText::empty(),
            )
            .unwrap();
        let child = st
            .store
            .create_block(
                &page_id,
                Some(b1.id.clone()),
                None,
                BlockKind::Paragraph,
                RichText::from_plain("嵌套子块内容"),
            )
            .unwrap();
        st.load_page_view(&page_id);
        if let Some(ed) = st.block_edits.get_mut(&b1.id) {
            *ed = TextEdit::new("");
        }
        assert!(st.handle_backspace_at_start(&b1.id));

        let blocks = st.store.list_blocks(&page_id).unwrap();
        assert!(!blocks.iter().any(|b| b.id == b1.id));
        let surviving_child = blocks.iter().find(|b| b.id == child.id).unwrap();
        assert_eq!(surviving_child.parent_block_id.as_ref(), Some(&b0));
        assert_eq!(surviving_child.content.plain_text(), "嵌套子块内容");
    }


    #[test]
    fn toggle_todo_and_indent_have_undo_redo_roundtrip() {
        let mut st = AppState::new_in_memory().unwrap();
        let page_id = st.active_page_id.clone().unwrap();
        let b0 = st.active_blocks[0].id.clone();
        st.turn_block_into(&b0, BlockKind::Todo { checked: false }, true);
        st.toggle_todo(&b0);
        assert!(matches!(
            st.active_blocks.iter().find(|b| b.id == b0).unwrap().kind,
            BlockKind::Todo { checked: true }
        ));
        st.undo();
        let persisted = st
            .store
            .list_blocks(&page_id)
            .unwrap()
            .into_iter()
            .find(|b| b.id == b0)
            .unwrap();
        assert!(matches!(persisted.kind, BlockKind::Todo { checked: false }));
        st.redo();
        let persisted = st
            .store
            .list_blocks(&page_id)
            .unwrap()
            .into_iter()
            .find(|b| b.id == b0)
            .unwrap();
        assert!(matches!(persisted.kind, BlockKind::Todo { checked: true }));

        st.insert_block_after(Some(&b0), BlockKind::Paragraph, "缩进目标");
        let b1 = st.active_blocks.iter().find(|b| b.id != b0).unwrap().id.clone();
        st.indent_block(&b1, false);
        assert_eq!(
            st.active_blocks
                .iter()
                .find(|b| b.id == b1)
                .unwrap()
                .parent_block_id
                .as_ref(),
            Some(&b0)
        );
        st.undo();
        let restored = st
            .store
            .list_blocks(&page_id)
            .unwrap()
            .into_iter()
            .find(|b| b.id == b1)
            .unwrap();
        assert!(restored.parent_block_id.is_none());
    }

    #[test]
    fn columns_slash_command_parents_right_column_and_ask_ai_is_undoable() {
        let mut st = AppState::new_in_memory().unwrap();
        let page_id = st.active_page_id.clone().unwrap();
        let b0 = st.active_blocks[0].id.clone();
        st.slash_menu = Some(SlashMenuState {
            block_id: b0.clone(),
            query: "columns".into(),
            selected_idx: 0,
        });
        st.execute_slash_command("columns");
        let blocks = st.store.list_blocks(&page_id).unwrap();
        assert!(matches!(
            blocks.iter().find(|b| b.id == b0).unwrap().kind,
            BlockKind::ColumnList
        ));
        let cols: Vec<_> = blocks
            .iter()
            .filter(|b| {
                matches!(b.kind, BlockKind::Column { .. })
                    && b.parent_block_id.as_ref() == Some(&b0)
            })
            .collect();
        assert_eq!(cols.len(), 2);
        assert!(blocks.iter().any(|b| {
            matches!(b.kind, BlockKind::Paragraph)
                && b.parent_block_id.as_ref() == Some(&cols[1].id)
                && b.content.plain_text() == st.locale.t("右栏内容…", "Right column…")
        }));

        if let Some(b) = st.active_blocks.iter_mut().find(|b| b.id == b0) {
            b.kind = BlockKind::Paragraph;
            b.content = RichText::from_plain("待 AI 处理的旧内容");
            st.store.upsert_block(b).unwrap();
        }
        st.load_page_view(&page_id);
        st.slash_menu = Some(SlashMenuState {
            block_id: b0.clone(),
            query: "ask_ai".into(),
            selected_idx: 0,
        });
        st.execute_slash_command("ask_ai");
        assert!(st.inline_ai.is_some());
        let cleared = st
            .store
            .list_blocks(&page_id)
            .unwrap()
            .into_iter()
            .find(|b| b.id == b0)
            .unwrap();
        assert!(cleared.content.plain_text().is_empty());
        st.undo();
        let restored = st
            .store
            .list_blocks(&page_id)
            .unwrap()
            .into_iter()
            .find(|b| b.id == b0)
            .unwrap();
        assert_eq!(restored.content.plain_text(), "待 AI 处理的旧内容");
    }

    #[test]
    fn backspace_on_non_editable_block_is_noop() {
        let mut st = AppState::new_in_memory().unwrap();
        let b0 = st.active_blocks[0].id.clone();
        st.active_blocks[0].kind = BlockKind::Divider;
        let _ = st.store.upsert_block(&st.active_blocks[0]);
        st.block_edits.insert(b0.clone(), TextEdit::new(""));
        let tx_before = st.store.list_recent_tx(100).unwrap().len();
        assert!(!st.handle_backspace_at_start(&b0));
        assert!(matches!(st.active_blocks[0].kind, BlockKind::Divider));
        assert_eq!(st.store.list_recent_tx(100).unwrap().len(), tx_before);
    }
}
