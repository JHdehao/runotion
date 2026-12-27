//! 块树核心编辑算法（高危状态机，由架构师亲写并配全覆盖单测）
//!
//! 包含：
//! - Markdown 行首快捷瞬转（对齐 Notion 手感）
//! - 块树深度展平（处理 Toggle 折叠子树隐藏）
//! - Enter 拆分块 / Backspace 降级与向上合并
//! - Tab 缩进（挂入上一兄弟）与 Shift+Tab 反缩进（提级至父块之后）
//! - 块拖拽上下重排

use crate::id::{Id, now_ms, position};
use crate::model::{Block, BlockKind, RichText};
use std::collections::{HashMap, HashSet};

/// 扁平化后的可渲染块视图项（带嵌套缩进深度与编号信息）
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlatBlockItem {
    pub block_id: Id,
    pub depth: usize,
    /// 若为 `NumberedList`，给出同级连续序号（从 1 开始）
    pub list_index: Option<usize>,
    pub has_children: bool,
}

/// 检测行首 Markdown 快捷触发（如 `# `、`[] `、`- `、`1. `、`> `、`---`、```` ``` ````）
/// 返回 `(新块类型, 去除前缀后的剩余文本)`
pub fn detect_markdown_shortcut(raw: &str) -> Option<(BlockKind, String)> {
    if let Some(rest) = raw.strip_prefix("### ") {
        return Some((BlockKind::Heading { level: 3 }, rest.to_string()));
    }
    if let Some(rest) = raw.strip_prefix("## ") {
        return Some((BlockKind::Heading { level: 2 }, rest.to_string()));
    }
    if let Some(rest) = raw.strip_prefix("# ") {
        return Some((BlockKind::Heading { level: 1 }, rest.to_string()));
    }
    if let Some(rest) = raw
        .strip_prefix("[] ")
        .or_else(|| raw.strip_prefix("[ ] "))
    {
        return Some((BlockKind::Todo { checked: false }, rest.to_string()));
    }
    if let Some(rest) = raw
        .strip_prefix("[x] ")
        .or_else(|| raw.strip_prefix("[X] "))
    {
        return Some((BlockKind::Todo { checked: true }, rest.to_string()));
    }
    if let Some(rest) = raw.strip_prefix("- ").or_else(|| raw.strip_prefix("* ")) {
        return Some((BlockKind::BulletedList, rest.to_string()));
    }
    if let Some(rest) = raw.strip_prefix("1. ") {
        return Some((BlockKind::NumberedList, rest.to_string()));
    }
    if let Some(rest) = raw.strip_prefix("> ") {
        return Some((BlockKind::Quote, rest.to_string()));
    }
    if let Some(rest) = raw.strip_prefix(">> ") {
        return Some((BlockKind::Toggle { collapsed: false }, rest.to_string()));
    }
    if raw == "---" || raw == "***" {
        return Some((BlockKind::Divider, String::new()));
    }
    if let Some(lang) = raw.strip_prefix("```") {
        // 输入 ``` + 空格 或 ```lang + 空格 时触发代码块
        if lang.ends_with(' ') {
            let trimmed = lang.trim().to_string();
            return Some((BlockKind::Code { language: trimmed }, String::new()));
        }
    }
    None
}

/// 将无序/按 position 排序的块列表展平为树序可见列表（自动隐藏折叠 Toggle 的子孙）
pub fn flatten_visible_blocks(blocks: &[Block]) -> Vec<FlatBlockItem> {
    let mut by_parent: HashMap<Option<Id>, Vec<&Block>> = HashMap::new();
    for b in blocks {
        by_parent
            .entry(b.parent_block_id.clone())
            .or_default()
            .push(b);
    }
    for siblings in by_parent.values_mut() {
        siblings.sort_by(|a, b| a.position.cmp(&b.position).then_with(|| a.id.cmp(&b.id)));
    }

    let mut out = Vec::with_capacity(blocks.len());
    let mut claimed: HashSet<Id> = HashSet::with_capacity(blocks.len());
    visit_children(None, 0, &by_parent, &mut claimed, &mut out, false);

    // 父链成环或父块不在本页快照中的块不会从根可达：按排序顺序兜底作为根节点渲染，
    // 避免这些已持久化的块永久不可见；claimed 保证环路不会无限递归，折叠子树不误露。
    if claimed.len() < blocks.len() {
        let mut orphans: Vec<&Block> = blocks
            .iter()
            .filter(|b| !claimed.contains(&b.id))
            .collect();
        orphans.sort_by(|a, b| a.position.cmp(&b.position).then_with(|| a.id.cmp(&b.id)));
        for block in orphans {
            visit_block(block, 0, &by_parent, &mut claimed, &mut out);
        }
    }
    out
}

fn visit_children(
    parent: Option<&Id>,
    depth: usize,
    by_parent: &HashMap<Option<Id>, Vec<&Block>>,
    claimed: &mut HashSet<Id>,
    out: &mut Vec<FlatBlockItem>,
    hidden: bool,
) {
    let key = parent.cloned();
    let Some(siblings) = by_parent.get(&key) else {
        return;
    };

    let mut numbered_counter = 0usize;
    for block in siblings {
        if claimed.contains(&block.id) {
            continue;
        }
        let list_index = if matches!(block.kind, BlockKind::NumberedList) {
            numbered_counter += 1;
            Some(numbered_counter)
        } else {
            numbered_counter = 0;
            None
        };
        visit_block_with_index(
            block,
            depth,
            list_index,
            by_parent,
            claimed,
            out,
            hidden,
        );
    }
}

fn visit_block(
    block: &Block,
    depth: usize,
    by_parent: &HashMap<Option<Id>, Vec<&Block>>,
    claimed: &mut HashSet<Id>,
    out: &mut Vec<FlatBlockItem>,
) {
    if claimed.contains(&block.id) {
        return;
    }
    let list_index = if matches!(block.kind, BlockKind::NumberedList) {
        Some(1)
    } else {
        None
    };
    visit_block_with_index(block, depth, list_index, by_parent, claimed, out, false);
}

fn visit_block_with_index(
    block: &Block,
    depth: usize,
    list_index: Option<usize>,
    by_parent: &HashMap<Option<Id>, Vec<&Block>>,
    claimed: &mut HashSet<Id>,
    out: &mut Vec<FlatBlockItem>,
    hidden: bool,
) {
    if !claimed.insert(block.id.clone()) {
        return;
    }
    let children_key = Some(block.id.clone());
    let has_children = by_parent
        .get(&children_key)
        .is_some_and(|c| !c.is_empty());

    if !hidden {
        out.push(FlatBlockItem {
            block_id: block.id.clone(),
            depth,
            list_index,
            has_children,
        });
    }

    let collapsed = matches!(block.kind, BlockKind::Toggle { collapsed: true });
    if has_children && (hidden || collapsed) {
        // 折叠/隐藏子树仍需标记为已覆盖，避免孤儿兜底把它们误当成不可达块重新渲染
        visit_children(
            Some(&block.id),
            depth + 1,
            by_parent,
            claimed,
            out,
            true,
        );
    } else if has_children {
        visit_children(Some(&block.id), depth + 1, by_parent, claimed, out, false);
    }
}

/// Notion 规则：光标在块首按 Backspace 时
/// - 若当前块不是普通 Paragraph（且可文本编辑），先降级为 Paragraph（返回 `Some(Paragraph)`）
/// - 若已是 Paragraph，返回 `None`，由调用方执行与上一可见块合并
/// - 若当前块不可文本编辑（Divider / Image / File / SubPage / Database 等），返回原类型
///   （调用方据此不做合并与删除，避免误删非文本块及其子树）
pub fn downgrade_kind_on_backspace(kind: &BlockKind) -> Option<BlockKind> {
    match kind {
        BlockKind::Paragraph => None,
        k if k.is_text_editable() => Some(BlockKind::Paragraph),
        k => Some(k.clone()),
    }
}

/// Notion 规则：按 Enter 拆分块时，新块的延续类型
/// - Heading 拆出的下一块变回 Paragraph
/// - 列表 / 待办延续同类型（空列表项按 Enter 则降级为 Paragraph，由调用方先判空）
pub fn continuation_kind_on_enter(kind: &BlockKind) -> BlockKind {
    match kind {
        BlockKind::BulletedList => BlockKind::BulletedList,
        BlockKind::NumberedList => BlockKind::NumberedList,
        BlockKind::Todo { .. } => BlockKind::Todo { checked: false },
        _ => BlockKind::Paragraph,
    }
}

/// 按 UTF-8 安全字节索引拆分纯文本块，返回 `(留在原块的文本, 拆出到新块的文本)`
pub fn split_plain_at(text: &str, byte_offset: usize) -> (String, String) {
    let clamped = byte_offset.min(text.len());
    let mut split = clamped;
    while split > 0 && !text.is_char_boundary(split) {
        split -= 1;
    }
    let (left, right) = text.split_at(split);
    (left.to_string(), right.to_string())
}

/// 创建紧跟在 `after_block_id` 之后的新块（自动计算中间分数排序键）
pub fn make_block_after(
    blocks: &[Block],
    page_id: &Id,
    parent_block_id: Option<Id>,
    after_block_id: Option<&Id>,
    kind: BlockKind,
    content: RichText,
    hlc: String,
) -> Block {
    let mut siblings: Vec<&Block> = blocks
        .iter()
        .filter(|b| b.parent_block_id == parent_block_id)
        .collect();
    siblings.sort_by(|a, b| a.position.cmp(&b.position).then_with(|| a.id.cmp(&b.id)));

    let pos = match after_block_id {
        None => match siblings.first() {
            Some(first) => position::before(&first.position),
            None => position::first(),
        },
        Some(target_id) => {
            if let Some(idx) = siblings.iter().position(|b| &b.id == target_id) {
                let prev = Some(siblings[idx].position.as_str());
                let next = siblings.get(idx + 1).map(|b| b.position.as_str());
                position::between(prev, next)
            } else {
                match siblings.last() {
                    Some(last) => position::after(&last.position),
                    None => position::first(),
                }
            }
        }
    };

    let ts = now_ms();
    Block {
        id: Id::new(),
        page_id: page_id.clone(),
        parent_block_id,
        kind,
        content,
        position: pos,
        created_at: ts,
        updated_at: ts,
        hlc,
    }
}

/// 计算 `Tab` 缩进后的 `(新 parent_block_id, 新 position)`：把块挂为前一个兄弟的末尾子节点
pub fn compute_indent(blocks: &[Block], block_id: &Id) -> Option<(Option<Id>, String)> {
    let target = blocks.iter().find(|b| &b.id == block_id)?;
    let mut siblings: Vec<&Block> = blocks
        .iter()
        .filter(|b| b.parent_block_id == target.parent_block_id)
        .collect();
    siblings.sort_by(|a, b| a.position.cmp(&b.position).then_with(|| a.id.cmp(&b.id)));

    let idx = siblings.iter().position(|b| &b.id == block_id)?;
    if idx == 0 {
        return None;
    }
    let prev_sibling = siblings[idx - 1];
    let new_parent = Some(prev_sibling.id.clone());

    let mut prev_children: Vec<&Block> = blocks
        .iter()
        .filter(|b| b.parent_block_id == new_parent)
        .collect();
    prev_children.sort_by(|a, b| a.position.cmp(&b.position).then_with(|| a.id.cmp(&b.id)));

    let new_pos = match prev_children.last() {
        Some(last) => position::after(&last.position),
        None => position::first(),
    };
    Some((new_parent, new_pos))
}

/// 计算 `Shift+Tab` 反缩进后的 `(新 parent_block_id, 新 position)`：提到父块的紧邻后方
pub fn compute_outdent(blocks: &[Block], block_id: &Id) -> Option<(Option<Id>, String)> {
    let target = blocks.iter().find(|b| &b.id == block_id)?;
    let parent_id = target.parent_block_id.as_ref()?;
    let parent = blocks.iter().find(|b| &b.id == parent_id)?;
    let grand_parent = parent.parent_block_id.clone();

    let mut uncles: Vec<&Block> = blocks
        .iter()
        .filter(|b| b.parent_block_id == grand_parent)
        .collect();
    uncles.sort_by(|a, b| a.position.cmp(&b.position).then_with(|| a.id.cmp(&b.id)));

    let p_idx = uncles.iter().position(|b| &b.id == parent_id)?;
    let next_uncle = uncles.get(p_idx + 1).map(|b| b.position.as_str());
    let new_pos = position::between(Some(&parent.position), next_uncle);
    Some((grand_parent, new_pos))
}

/// 拖拽放置相对目标块的位置（上方 / 下方）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropPlacement {
    Before,
    After,
}

/// 判断 `candidate_id` 是否为 `ancestor_id` 的子孙块（防止拖拽形成循环嵌套）
pub fn is_descendant_block(blocks: &[Block], ancestor_id: &Id, candidate_id: &Id) -> bool {
    let mut cursor = blocks
        .iter()
        .find(|b| &b.id == candidate_id)
        .and_then(|b| b.parent_block_id.clone());
    let mut hops = 0usize;
    while let Some(pid) = cursor {
        if &pid == ancestor_id {
            return true;
        }
        hops += 1;
        if hops > blocks.len() {
            break;
        }
        cursor = blocks
            .iter()
            .find(|b| b.id == pid)
            .and_then(|b| b.parent_block_id.clone());
    }
    false
}

/// 计算拖拽重排后的 `(新 parent_block_id, 新 position)`；
/// 拖到自身、拖入自身子孙、或相对顺序未变化时返回 `None`。
pub fn compute_reorder_block(
    blocks: &[Block],
    dragged_id: &Id,
    target_id: &Id,
    placement: DropPlacement,
) -> Option<(Option<Id>, String)> {
    if dragged_id == target_id || is_descendant_block(blocks, dragged_id, target_id) {
        return None;
    }
    let dragged = blocks.iter().find(|b| &b.id == dragged_id)?;
    let target = blocks.iter().find(|b| &b.id == target_id)?;
    let new_parent = target.parent_block_id.clone();

    // 同一父级下如果已经在目标紧邻位置，跳过无意义写入
    if dragged.parent_block_id == new_parent {
        let mut all_siblings: Vec<&Block> = blocks
            .iter()
            .filter(|b| b.parent_block_id == new_parent)
            .collect();
        all_siblings.sort_by(|a, b| a.position.cmp(&b.position).then_with(|| a.id.cmp(&b.id)));
        if let (Some(d_idx), Some(t_idx)) = (
            all_siblings.iter().position(|b| &b.id == dragged_id),
            all_siblings.iter().position(|b| &b.id == target_id),
        ) {
            let already_there = match placement {
                DropPlacement::Before => d_idx + 1 == t_idx,
                DropPlacement::After => t_idx + 1 == d_idx,
            };
            if already_there {
                return None;
            }
        }
    }

    let mut siblings: Vec<&Block> = blocks
        .iter()
        .filter(|b| b.parent_block_id == new_parent && &b.id != dragged_id)
        .collect();
    siblings.sort_by(|a, b| a.position.cmp(&b.position).then_with(|| a.id.cmp(&b.id)));

    let t_idx = siblings.iter().position(|b| &b.id == target_id)?;
    let new_pos = match placement {
        DropPlacement::Before => {
            let prev = if t_idx > 0 {
                Some(siblings[t_idx - 1].position.as_str())
            } else {
                None
            };
            let next = Some(siblings[t_idx].position.as_str());
            position::between(prev, next)
        }
        DropPlacement::After => {
            let prev = Some(siblings[t_idx].position.as_str());
            let next = siblings.get(t_idx + 1).map(|b| b.position.as_str());
            position::between(prev, next)
        }
    };

    Some((new_parent, new_pos))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn mk(id: &str, parent: Option<&str>, kind: BlockKind, pos: &str) -> Block {
        Block {
            id: Id::from_raw(id),
            page_id: Id::from_raw("p1"),
            parent_block_id: parent.map(Id::from_raw),
            kind,
            content: RichText::from_plain(id),
            position: pos.to_string(),
            created_at: 0,
            updated_at: 0,
            hlc: "0".to_string(),
        }
    }

    #[test]
    fn markdown_shortcuts_cover_notion_basics() {
        assert_eq!(
            detect_markdown_shortcut("# 标题"),
            Some((BlockKind::Heading { level: 1 }, "标题".to_string()))
        );
        assert_eq!(
            detect_markdown_shortcut("[] 买牛奶"),
            Some((BlockKind::Todo { checked: false }, "买牛奶".to_string()))
        );
        assert_eq!(
            detect_markdown_shortcut("[x] 完成"),
            Some((BlockKind::Todo { checked: true }, "完成".to_string()))
        );
        assert_eq!(
            detect_markdown_shortcut("---"),
            Some((BlockKind::Divider, String::new()))
        );
        assert_eq!(
            detect_markdown_shortcut("```rust "),
            Some((
                BlockKind::Code {
                    language: "rust".to_string()
                },
                String::new()
            ))
        );
    }

    #[test]
    fn flatten_respects_toggle_collapse_and_numbering() {
        let blocks = vec![
            mk("n1", None, BlockKind::NumberedList, "a"),
            mk("n2", None, BlockKind::NumberedList, "b"),
            mk("t1", None, BlockKind::Toggle { collapsed: true }, "c"),
            mk("c1", Some("t1"), BlockKind::Paragraph, "a"),
            mk("n3", None, BlockKind::NumberedList, "d"),
        ];
        let flat = flatten_visible_blocks(&blocks);
        let ids: Vec<&str> = flat.iter().map(|i| i.block_id.as_str()).collect();
        assert_eq!(ids, vec!["n1", "n2", "t1", "n3"]);
        assert_eq!(flat[0].list_index, Some(1));
        assert_eq!(flat[1].list_index, Some(2));
        assert!(flat[2].has_children);
        assert_eq!(flat[3].list_index, Some(1));
    }

    #[test]
    fn indent_and_outdent_roundtrip() {
        let mut blocks = vec![
            mk("b1", None, BlockKind::Paragraph, "M"),
            mk("b2", None, BlockKind::Paragraph, "V"),
            mk("b3", None, BlockKind::Paragraph, "Z"),
        ];
        let (new_p, new_pos) = compute_indent(&blocks, &Id::from_raw("b2")).unwrap();
        assert_eq!(new_p, Some(Id::from_raw("b1")));
        blocks[1].parent_block_id = new_p;
        blocks[1].position = new_pos;

        let (out_p, out_pos) = compute_outdent(&blocks, &Id::from_raw("b2")).unwrap();
        assert_eq!(out_p, None);
        assert!(out_pos.as_str() > "M" && out_pos.as_str() < "Z");
    }

    #[test]
    fn split_utf8_safe_with_cjk() {
        let (l, r) = split_plain_at("你好世界", 4); // 4 落在 '好' 中间，自动安全回退到 3
        assert_eq!(l, "你");
        assert_eq!(r, "好世界");
    }

    #[test]
    fn backspace_downgrade_only_affects_text_editable_kinds() {
        assert_eq!(downgrade_kind_on_backspace(&BlockKind::Paragraph), None);
        assert_eq!(
            downgrade_kind_on_backspace(&BlockKind::Heading { level: 1 }),
            Some(BlockKind::Paragraph)
        );
        assert_eq!(
            downgrade_kind_on_backspace(&BlockKind::Code {
                language: "rust".into()
            }),
            Some(BlockKind::Paragraph)
        );
        // 非文本可编辑块必须返回原类型（非 None），调用方不应合并/删除它们
        let image = BlockKind::Image {
            file_id: None,
            url: Some("media/a.png".into()),
            caption: "图".into(),
            width_pct: 100,
        };
        assert_eq!(downgrade_kind_on_backspace(&image), Some(image.clone()));
        assert_eq!(
            downgrade_kind_on_backspace(&BlockKind::Divider),
            Some(BlockKind::Divider)
        );
        assert_eq!(
            downgrade_kind_on_backspace(&BlockKind::SubPage {
                target_page_id: Id::from_raw("p2")
            }),
            Some(BlockKind::SubPage {
                target_page_id: Id::from_raw("p2")
            })
        );
    }

    #[test]
    fn drag_reorder_moves_blocks_and_blocks_cycles() {
        let mut blocks = vec![
            mk("b1", None, BlockKind::Paragraph, "M"),
            mk("b2", None, BlockKind::Paragraph, "V"),
            mk("b3", None, BlockKind::Paragraph, "Z"),
            mk("c1", Some("b1"), BlockKind::Paragraph, "M"),
        ];

        // b3 拖到 b1 之前
        let (p, pos) = compute_reorder_block(
            &blocks,
            &Id::from_raw("b3"),
            &Id::from_raw("b1"),
            DropPlacement::Before,
        )
        .unwrap();
        assert_eq!(p, None);
        assert!(pos.as_str() < "M");
        blocks[2].position = pos;

        // 展平顺序应为 b3, b1, c1, b2
        let flat = flatten_visible_blocks(&blocks);
        let ids: Vec<&str> = flat.iter().map(|i| i.block_id.as_str()).collect();
        assert_eq!(ids, vec!["b3", "b1", "c1", "b2"]);

        // 禁止把父块 b1 拖到自身子块 c1 附近形成循环
        assert_eq!(
            compute_reorder_block(
                &blocks,
                &Id::from_raw("b1"),
                &Id::from_raw("c1"),
                DropPlacement::After,
            ),
            None
        );

        // b3 已经在 b1 正前方：再次拖到 b1 Before 返回 None（无意义操作）
        assert_eq!(
            compute_reorder_block(
                &blocks,
                &Id::from_raw("b3"),
                &Id::from_raw("b1"),
                DropPlacement::Before,
            ),
            None
        );
    }

    #[test]
    fn flatten_visible_blocks_renders_cycles_and_orphans_once() {
        let blocks = vec![
            mk("a", Some("b"), BlockKind::Paragraph, "a0"),
            mk("b", Some("a"), BlockKind::Paragraph, "a1"),
            mk("orphan", Some("missing-parent"), BlockKind::Paragraph, "a2"),
        ];
        let flat = flatten_visible_blocks(&blocks);
        let mut ids: Vec<&str> = flat.iter().map(|i| i.block_id.as_str()).collect();
        ids.sort_unstable();
        assert_eq!(ids, vec!["a", "b", "orphan"]);
        assert_eq!(flat.len(), 3);
    }
}
