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

/// 应用撤销/重做载荷，返回受影响页面 ID（UI 据此刷新侧栏与当前页）
pub fn apply_tx_payload(
    store: &dyn Store,
    payload_json: &str,
    fallback_page_id: Option<&Id>,
) -> AgentResult<Vec<Id>> {
    if let Ok(cs) = serde_json::from_str::<ChangesetPayload>(payload_json) {
        if cs.changeset_version != CHANGESET_VERSION {
            return Err(AgentError::Protocol(format!(
                "unsupported changeset version {}",
                cs.changeset_version
            )));
        }
        let mut affected = Vec::new();
        for id in &cs.restore_pages {
            if store.get_page(id)?.trashed_at.is_some() {
                store.restore_page(id)?;
            }
            affected.push(id.clone());
        }
        for snap in &cs.pages {
            let page = store.get_page(&snap.page_id)?;
            if page.title != snap.title {
                store.update_page(
                    &snap.page_id,
                    UpdatePagePatch {
                        title: Some(snap.title.clone()),
                        ..Default::default()
                    },
                )?;
            }
            store.replace_page_blocks(&snap.page_id, &snap.blocks)?;
            if !affected.contains(&snap.page_id) {
                affected.push(snap.page_id.clone());
            }
        }
        for id in &cs.trash_pages {
            if store.get_page(id)?.trashed_at.is_none() {
                store.trash_page(id)?;
            }
            if !affected.contains(id) {
                affected.push(id.clone());
            }
        }
        return Ok(affected);
    }
    let blocks: Vec<Block> = serde_json::from_str(payload_json)?;
    let page_id = blocks
        .first()
        .map(|b| b.page_id.clone())
        .or_else(|| fallback_page_id.cloned())
        .ok_or_else(|| AgentError::Protocol("legacy payload without page id".into()))?;
    store.replace_page_blocks(&page_id, &blocks)?;
    Ok(vec![page_id])
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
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
        let affected = apply_tx_payload(&store, "[]", Some(&a)).unwrap();
        assert_eq!(affected, vec![a]);
        assert!(apply_tx_payload(&store, "[]", None).is_err());
    }
}
