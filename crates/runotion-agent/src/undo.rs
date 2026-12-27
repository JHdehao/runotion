//! AI 变更原子 Undo 桥接：Agent 一次运行内对多页的全部写操作折叠为**一条** `tx_journal` 记录，
//! 用户 `Cmd+Z` 一键整体回滚（含 AI 新建页面进回收站、改名还原）。
//!
//! 载荷兼容：`apply_tx_payload` 同时识别本模块的 `ChangesetPayload`（v1）与 Phase 1 用户编辑的
//! 旧格式 `Vec<Block>`（需传 `fallback_page_id`）。

use crate::error::{AgentError, AgentResult};
use runotion_core::{Block, Id, Store, UpdatePagePatch};
use serde::{Deserialize, Serialize};

pub const CHANGESET_VERSION: u8 = 1;

/// 单页快照：标题 + 整页块列表
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PageSnapshot {
    pub page_id: Id,
    pub title: String,
    pub blocks: Vec<Block>,
}

/// 撤销/重做载荷
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChangesetPayload {
    pub changeset_version: u8,
    /// 需恢复到此快照的页面
    pub pages: Vec<PageSnapshot>,
    /// 应用前先从回收站恢复的页面（redo AI 新建页）
    #[serde(default)]
    pub restore_pages: Vec<Id>,
    /// 应用后移入回收站的页面（undo AI 新建页）
    #[serde(default)]
    pub trash_pages: Vec<Id>,
}

/// UI 侧提示用：本次 AI 变更摘要
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChangesetNotice {
    pub tx_id: Id,
    pub summary: String,
    pub touched_pages: Vec<Id>,
    pub created_pages: Vec<Id>,
}

/// 运行期变更记录器：每个页面首次被写前抓取 before 快照
#[derive(Clone, Debug, Default)]
pub struct ChangesetRecorder {
    before: Vec<PageSnapshot>,
    created: Vec<Id>,
    actions: Vec<String>,
}

fn snapshot(store: &dyn Store, page_id: &Id) -> AgentResult<PageSnapshot> {
    let page = store.get_page(page_id)?;
    let blocks = store.list_blocks(page_id)?;
    Ok(PageSnapshot {
        page_id: page_id.clone(),
        title: page.title,
        blocks,
    })
}

impl ChangesetRecorder {
    pub fn new() -> Self {
        Self::default()
    }

    /// 写某页之前必须调用（幂等；AI 新建页无需 touch）
    pub fn touch_page(&mut self, store: &dyn Store, page_id: &Id) -> AgentResult<()> {
        if self.created.contains(page_id) || self.before.iter().any(|s| &s.page_id == page_id) {
            return Ok(());
        }
        self.before.push(snapshot(store, page_id)?);
        Ok(())
    }

    pub fn record_created(&mut self, page_id: &Id) {
        if !self.created.contains(page_id) {
            self.created.push(page_id.clone());
        }
    }

    /// 追加一条人类可读动作描述（汇总为 tx summary）
    pub fn note(&mut self, action: impl Into<String>) {
        self.actions.push(action.into());
    }

    pub fn is_empty(&self) -> bool {
        self.before.is_empty() && self.created.is_empty()
    }

    pub fn touched_pages(&self) -> Vec<Id> {
        self.before.iter().map(|s| s.page_id.clone()).collect()
    }

    pub fn created_pages(&self) -> &[Id] {
        &self.created
    }

    pub fn summary(&self) -> String {
        match self.actions.len() {
            0 => "AI 编辑".to_string(),
            1..=3 => format!("AI：{}", self.actions.join("；")),
            n => format!("AI：{} 等 {n} 项操作", self.actions[..2].join("；")),
        }
    }

    /// 生成 (undo_json, redo_json)；无变更返回 None
    pub fn build_payloads(&self, store: &dyn Store) -> AgentResult<Option<(String, String)>> {
        if self.is_empty() {
            return Ok(None);
        }
        let undo = ChangesetPayload {
            changeset_version: CHANGESET_VERSION,
            pages: self.before.clone(),
            restore_pages: Vec::new(),
            trash_pages: self.created.clone(),
        };
        let mut after = Vec::with_capacity(self.before.len() + self.created.len());
        for id in self
            .before
            .iter()
            .map(|s| &s.page_id)
            .chain(self.created.iter())
        {
            after.push(snapshot(store, id)?);
        }
        let redo = ChangesetPayload {
            changeset_version: CHANGESET_VERSION,
            pages: after,
            restore_pages: self.created.clone(),
            trash_pages: Vec::new(),
        };
        Ok(Some((
            serde_json::to_string(&undo)?,
            serde_json::to_string(&redo)?,
        )))
    }
}

/// 应用撤销/重做载荷，返回受影响页面 ID（UI 据此刷新侧栏与当前页）。
///
/// `_fallback_page_id` 仅为兼容既有调用方保留：旧版 `Vec<Block>` 载荷的页面归属完全取自
/// 载荷内块自身的 `page_id`，不再回落到 UI 当前页（避免空载荷误清空无关页面）。
pub fn apply_tx_payload(
    store: &dyn Store,
    payload_json: &str,
    _fallback_page_id: Option<&Id>,
) -> AgentResult<Vec<Id>> {
    let value: serde_json::Value = serde_json::from_str(payload_json)?;
    if value.is_object() {
        if value.get("changeset_version").is_none() {
            return Err(AgentError::Protocol(
                "unsupported changeset payload: missing changeset_version".into(),
            ));
        }
        let cs: ChangesetPayload = serde_json::from_value(value)?;
        if cs.changeset_version != CHANGESET_VERSION {
            return Err(AgentError::Protocol(format!(
                "unsupported changeset version {}",
                cs.changeset_version
            )));
        }
        return apply_changeset(store, &cs);
    }
    let blocks: Vec<Block> = serde_json::from_value(value)?;
    let Some(first) = blocks.first() else {
        return Err(AgentError::Protocol(
            "legacy payload has no blocks; refusing to clear an arbitrary page".into(),
        ));
    };
    let page_id = first.page_id.clone();
    if blocks.iter().any(|b| b.page_id != page_id) {
        return Err(AgentError::Protocol(
            "legacy payload mixes blocks from multiple pages".into(),
        ));
    }
    if store.list_blocks(&page_id)? != blocks {
        store.replace_page_blocks(&page_id, &blocks)?;
    }
    Ok(vec![page_id])
}

/// 失败补偿动作（逆序执行，尽力恢复应用前的存储状态）
#[derive(Debug)]
enum Compensate {
    /// 原本在回收站、被 `restore_pages` 恢复的页面 → 重新移入回收站
    Retrash(Id),
    /// 原本活跃、被 `trash_pages` 移入回收站的页面 → 恢复
    RestorePage(Id),
    /// 被 `pages` 改写的页面 → 恢复原标题与块列表
    RestoreSnapshot {
        page_id: Id,
        title: String,
        blocks: Vec<Block>,
    },
}

fn validate_snapshot(snap: &PageSnapshot) -> AgentResult<()> {
    let mut ids = std::collections::HashSet::with_capacity(snap.blocks.len());
    for block in &snap.blocks {
        if block.page_id != snap.page_id {
            return Err(AgentError::Protocol(format!(
                "changeset block {} belongs to page {}, expected {}",
                block.id.as_str(),
                block.page_id.as_str(),
                snap.page_id.as_str()
            )));
        }
        if !ids.insert(block.id.as_str()) {
            return Err(AgentError::Protocol(format!(
                "changeset has duplicate block id {}",
                block.id.as_str()
            )));
        }
    }
    for block in &snap.blocks {
        if let Some(parent) = &block.parent_block_id
            && !ids.contains(parent.as_str())
        {
            return Err(AgentError::Protocol(format!(
                "changeset block {} references missing parent {}",
                block.id.as_str(),
                parent.as_str()
            )));
        }
    }
    Ok(())
}

/// 应用一组 ChangesetPayload：先全量前置校验，再执行；任何一步失败则补偿回滚，避免半回滚状态。
fn apply_changeset(store: &dyn Store, cs: &ChangesetPayload) -> AgentResult<Vec<Id>> {
    for id in &cs.restore_pages {
        store.get_page(id)?;
    }
    for snap in &cs.pages {
        store.get_page(&snap.page_id)?;
        validate_snapshot(snap)?;
    }
    for id in &cs.trash_pages {
        store.get_page(id)?;
    }

    let mut affected = Vec::new();
    let mut undo_stack: Vec<Compensate> = Vec::new();
    let apply = (|| -> AgentResult<()> {
        for id in &cs.restore_pages {
            if store.get_page(id)?.trashed_at.is_some() {
                store.restore_page(id)?;
                undo_stack.push(Compensate::Retrash(id.clone()));
            }
            affected.push(id.clone());
        }
        for snap in &cs.pages {
            let page = store.get_page(&snap.page_id)?;
            let before_blocks = store.list_blocks(&snap.page_id)?;
            let title_changed = page.title != snap.title;
            let blocks_changed = before_blocks != snap.blocks;
            if title_changed || blocks_changed {
                undo_stack.push(Compensate::RestoreSnapshot {
                    page_id: snap.page_id.clone(),
                    title: page.title.clone(),
                    blocks: before_blocks,
                });
                if title_changed {
                    store.update_page(
                        &snap.page_id,
                        UpdatePagePatch {
                            title: Some(snap.title.clone()),
                            ..Default::default()
                        },
                    )?;
                }
                if blocks_changed {
                    store.replace_page_blocks(&snap.page_id, &snap.blocks)?;
                }
            }
            if !affected.contains(&snap.page_id) {
                affected.push(snap.page_id.clone());
            }
        }
        for id in &cs.trash_pages {
            if store.get_page(id)?.trashed_at.is_none() {
                store.trash_page(id)?;
                undo_stack.push(Compensate::RestorePage(id.clone()));
            }
            if !affected.contains(id) {
                affected.push(id.clone());
            }
        }
        Ok(())
    })();

    if let Err(err) = apply {
        if let Err(rollback_err) = compensate(store, undo_stack) {
            return Err(AgentError::Protocol(format!(
                "changeset apply failed: {err}; rollback failed: {rollback_err}"
            )));
        }
        return Err(err);
    }
    Ok(affected)
}

fn compensate(store: &dyn Store, undo_stack: Vec<Compensate>) -> AgentResult<()> {
    let mut first_err: Option<AgentError> = None;
    for action in undo_stack.into_iter().rev() {
        if let Err(err) = compensate_one(store, action)
            && first_err.is_none()
        {
            // 记录首个错误但继续尝试剩余补偿，避免一次失败让其余已应用变更悬空
            first_err = Some(err);
        }
    }
    match first_err {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

fn compensate_one(store: &dyn Store, action: Compensate) -> AgentResult<()> {
    match action {
        Compensate::RestoreSnapshot {
            page_id,
            title,
            blocks,
        } => {
            let page = store.get_page(&page_id)?;
            if page.title != title {
                store.update_page(
                    &page_id,
                    UpdatePagePatch {
                        title: Some(title),
                        ..Default::default()
                    },
                )?;
            }
            store.replace_page_blocks(&page_id, &blocks)?;
        }
        Compensate::Retrash(id) => {
            if store.get_page(&id)?.trashed_at.is_none() {
                store.trash_page(&id)?;
            }
        }
        Compensate::RestorePage(id) => {
            if store.get_page(&id)?.trashed_at.is_some() {
                store.restore_page(&id)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use runotion_core::{BlockKind, CreatePageInput, PageKind, PageStyle, RichText, SqliteStore};

    fn page(store: &SqliteStore, title: &str) -> Id {
        store
            .create_page(CreatePageInput {
                parent_id: None,
                kind: PageKind::Page,
                title: title.into(),
                icon: None,
                cover: None,
                style: PageStyle::default(),
                after_id: None,
            })
            .unwrap()
            .id
    }

    #[test]
    fn multi_page_changeset_round_trips() {
        let store = SqliteStore::open_in_memory("t").unwrap();
        let a = page(&store, "A");
        store
            .create_block(
                &a,
                None,
                None,
                BlockKind::Paragraph,
                RichText::from_plain("old"),
            )
            .unwrap();

        let mut rec = ChangesetRecorder::new();
        rec.touch_page(&store, &a).unwrap();
        store
            .create_block(
                &a,
                None,
                None,
                BlockKind::Paragraph,
                RichText::from_plain("ai"),
            )
            .unwrap();
        store
            .update_page(
                &a,
                UpdatePagePatch {
                    title: Some("A2".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        let b = page(&store, "AI 新页");
        rec.record_created(&b);
        rec.note("追加段落");

        let (undo, redo) = rec.build_payloads(&store).unwrap().unwrap();
        apply_tx_payload(&store, &undo, None).unwrap();
        assert_eq!(store.get_page(&a).unwrap().title, "A");
        assert_eq!(store.list_blocks(&a).unwrap().len(), 1);
        assert!(store.get_page(&b).unwrap().trashed_at.is_some());

        apply_tx_payload(&store, &redo, None).unwrap();
        assert_eq!(store.get_page(&a).unwrap().title, "A2");
        assert_eq!(store.list_blocks(&a).unwrap().len(), 2);
        assert!(store.get_page(&b).unwrap().trashed_at.is_none());
    }

    #[test]
    fn legacy_vec_block_payload_still_applies() {
        let store = SqliteStore::open_in_memory("t").unwrap();
        let a = page(&store, "A");
        let block = store
            .create_block(
                &a,
                None,
                None,
                BlockKind::Paragraph,
                RichText::from_plain("legacy"),
            )
            .unwrap();
        let payload = serde_json::to_string(&vec![block]).unwrap();
        // 载荷自带 page_id 时才应用；fallback 参数不再参与页面归属判断
        let affected = apply_tx_payload(&store, &payload, None).unwrap();
        assert_eq!(affected, vec![a.clone()]);
        assert_eq!(store.list_blocks(&a).unwrap().len(), 1);
    }

    #[test]
    fn empty_legacy_payload_never_clears_fallback_page() {
        let store = SqliteStore::open_in_memory("t").unwrap();
        let a = page(&store, "A");
        let active = page(&store, "B");
        store
            .create_block(
                &a,
                None,
                None,
                BlockKind::Paragraph,
                RichText::from_plain("keep-a"),
            )
            .unwrap();
        store
            .create_block(
                &active,
                None,
                None,
                BlockKind::Paragraph,
                RichText::from_plain("keep-active"),
            )
            .unwrap();

        // 空旧版载荷（新建页首条编辑的 undo 快照）不得回落到当前页清空其块
        assert!(apply_tx_payload(&store, "[]", Some(&active)).is_err());
        assert!(apply_tx_payload(&store, "[]", None).is_err());
        assert_eq!(store.list_blocks(&a).unwrap().len(), 1);
        assert_eq!(store.list_blocks(&active).unwrap().len(), 1);
    }

    #[test]
    fn changeset_missing_page_is_rejected_before_any_mutation() {
        let store = SqliteStore::open_in_memory("t").unwrap();
        let a = page(&store, "A");
        store
            .create_block(
                &a,
                None,
                None,
                BlockKind::Paragraph,
                RichText::from_plain("old"),
            )
            .unwrap();
        let payload = ChangesetPayload {
            changeset_version: CHANGESET_VERSION,
            pages: vec![
                PageSnapshot {
                    page_id: a.clone(),
                    title: "A2".into(),
                    blocks: Vec::new(),
                },
                PageSnapshot {
                    page_id: Id::new(),
                    title: "missing".into(),
                    blocks: Vec::new(),
                },
            ],
            restore_pages: Vec::new(),
            trash_pages: Vec::new(),
        };
        let raw = serde_json::to_string(&payload).unwrap();
        assert!(apply_tx_payload(&store, &raw, None).is_err());
        // 前面的页面也不能被部分应用
        assert_eq!(store.get_page(&a).unwrap().title, "A");
        assert_eq!(store.list_blocks(&a).unwrap().len(), 1);
    }

    #[test]
    fn mid_apply_failure_rolls_back_previous_mutations() {
        let store = SqliteStore::open_in_memory("t").unwrap();
        let a = page(&store, "A");
        let old = store
            .create_block(
                &a,
                None,
                None,
                BlockKind::Paragraph,
                RichText::from_plain("old"),
            )
            .unwrap();
        // 通过前置验证（id 唯一、父块都在快照内），但互为父子形成外键插入失败
        let mut b1 = old.clone();
        let mut b2 = old.clone();
        b1.id = Id::new();
        b2.id = Id::new();
        b1.parent_block_id = Some(b2.id.clone());
        b2.parent_block_id = Some(b1.id.clone());
        let payload = ChangesetPayload {
            changeset_version: CHANGESET_VERSION,
            pages: vec![PageSnapshot {
                page_id: a.clone(),
                title: "A2".into(),
                blocks: vec![b1, b2],
            }],
            restore_pages: Vec::new(),
            trash_pages: Vec::new(),
        };
        let raw = serde_json::to_string(&payload).unwrap();
        assert!(apply_tx_payload(&store, &raw, None).is_err());
        // 失败前已改写的标题/块必须被补偿回滚（写入时存储层会刷新 updated_at/hlc，不比较这两个字段）
        let after = store.get_page(&a).unwrap();
        assert_eq!(after.title, "A");
        let restored = store.list_blocks(&a).unwrap();
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].id, old.id);
        assert_eq!(restored[0].page_id, old.page_id);
        assert_eq!(restored[0].kind, old.kind);
        assert_eq!(restored[0].content, old.content);
        assert_eq!(restored[0].position, old.position);
    }

    #[test]
    fn future_or_corrupt_changeset_reports_changeset_error_not_legacy_sequence() {
        let store = SqliteStore::open_in_memory("t").unwrap();
        let err = apply_tx_payload(
            &store,
            r#"{"changeset_version":99,"pages":[]}"#,
            None,
        )
        .unwrap_err();
        assert!(matches!(err, AgentError::Protocol(m) if m.contains("unsupported changeset version")));

        let err = apply_tx_payload(&store, r#"{"pages":[]}"#, None).unwrap_err();
        assert!(matches!(err, AgentError::Protocol(m) if m.contains("missing changeset_version")));

        let err = apply_tx_payload(&store, r#"{"changeset_version":1}"#, None).unwrap_err();
        let message = err.to_string();
        assert!(!message.contains("expected a sequence"), "{message}");
    }

    #[test]
    fn compensate_continues_after_first_failure() {
        let store = SqliteStore::open_in_memory("t").unwrap();
        let trashed = page(&store, "T");
        store.trash_page(&trashed).unwrap();
        // 逆序执行：先尝试恢复不存在的页面快照（失败），仍须继续把 T 恢复为活跃页
        let stack = vec![
            Compensate::RestorePage(trashed.clone()),
            Compensate::RestoreSnapshot {
                page_id: Id::new(),
                title: "missing".into(),
                blocks: Vec::new(),
            },
        ];
        assert!(compensate(&store, stack).is_err());
        assert!(store.get_page(&trashed).unwrap().trashed_at.is_none());
    }

    #[test]
    fn noop_snapshot_restore_does_not_rewrite_blocks() {
        let store = SqliteStore::open_in_memory("t").unwrap();
        let a = page(&store, "A");
        let block = store
            .create_block(
                &a,
                None,
                None,
                BlockKind::Paragraph,
                RichText::from_plain("same"),
            )
            .unwrap();
        let payload = ChangesetPayload {
            changeset_version: CHANGESET_VERSION,
            pages: vec![PageSnapshot {
                page_id: a.clone(),
                title: "A".into(),
                blocks: vec![block],
            }],
            restore_pages: Vec::new(),
            trash_pages: Vec::new(),
        };
        let raw = serde_json::to_string(&payload).unwrap();
        let before_ops = store.list_pending_sync_ops(1000).unwrap().len();
        let affected = apply_tx_payload(&store, &raw, None).unwrap();
        assert_eq!(affected, vec![a]);
        let after_ops = store.list_pending_sync_ops(1000).unwrap().len();
        assert_eq!(before_ops, after_ops);
    }
}
