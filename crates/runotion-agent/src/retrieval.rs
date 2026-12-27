//! 混合检索 Citations：FTS5（`Store::search`，含 LIKE 兜底）多路召回 + 可选向量重排，RRF 融合。
//!
//! 【P2-2 施工区】本文件签名为 AGY 契约，函数体由 CC 实现，禁止改签名。

use crate::agent::RunScope;
use crate::error::AgentResult;
use runotion_core::{Id, SearchHit, Store};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// 一条溯源引用（UI 渲染为可点击跳页的 Citation 卡片）
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Citation {
    pub page_id: Id,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_id: Option<Id>,
    pub title: String,
    pub snippet: String,
    /// 融合后得分（越大越相关）
    pub score: f64,
}

/// 文本向量化（OpenAI 兼容 `/embeddings`；本机无 embedding 模型时为 None 即纯词法）
pub trait Embedder: Send + Sync {
    fn embed(&self, texts: &[String]) -> AgentResult<Vec<Vec<f32>>>;
}

pub trait Retriever: Send + Sync {
    fn retrieve(
        &self,
        store: &dyn Store,
        query: &str,
        scope: &RunScope,
        limit: usize,
    ) -> AgentResult<Vec<Citation>>;
}

/// 默认混合检索器
pub struct HybridRetriever {
    pub embedder: Option<Arc<dyn Embedder>>,
    /// RRF 常数 k（默认 60）
    pub rrf_k: f64,
}

impl Default for HybridRetriever {
    fn default() -> Self {
        Self {
            embedder: None,
            rrf_k: 60.0,
        }
    }
}

/// 从自然语言提问中抽取检索关键词：
/// - 拉丁/数字按非字母数字切分，转小写，丢弃长度 < 2 的词与常见英文停用词；
/// - 连续 CJK 字符段：长度 ≤ 4 整段保留，更长的段切为重叠二元组（bigram）；
/// - 丢弃中文虚词/指令词（如「的」「一下」「帮我」「总结」「请」「什么」）；
/// - 去重并保持首次出现顺序，最多 8 个。
pub fn extract_keywords(query: &str) -> Vec<String> {
    const MAX_KEYWORDS: usize = 8;
    let mut out: Vec<String> = Vec::new();
    let chars: Vec<char> = query.chars().collect();
    let mut i = 0usize;
    while i < chars.len() && out.len() < MAX_KEYWORDS {
        let c = chars[i];
        if is_cjk(c) {
            let start = i;
            while i < chars.len() && is_cjk(chars[i]) {
                i += 1;
            }
            let segment: String = chars[start..i].iter().collect();
            collect_cjk_keywords(&segment, &mut out, MAX_KEYWORDS);
        } else if c.is_ascii_alphanumeric() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_alphanumeric() {
                i += 1;
            }
            let word: String = chars[start..i]
                .iter()
                .collect::<String>()
                .to_ascii_lowercase();
            if word.chars().count() >= 2 && !EN_STOPWORDS.contains(&word.as_str()) {
                push_keyword(&mut out, word, MAX_KEYWORDS);
            }
        } else {
            i += 1;
        }
    }
    out
}

const EN_STOPWORDS: &[&str] = &[
    "the",
    "and",
    "for",
    "with",
    "that",
    "this",
    "these",
    "those",
    "from",
    "into",
    "about",
    "what",
    "how",
    "why",
    "when",
    "where",
    "which",
    "who",
    "are",
    "was",
    "were",
    "been",
    "is",
    "be",
    "it",
    "as",
    "by",
    "on",
    "at",
    "to",
    "of",
    "in",
    "an",
    "or",
    "can",
    "could",
    "should",
    "would",
    "will",
    "do",
    "does",
    "did",
    "have",
    "has",
    "had",
    "you",
    "we",
    "they",
    "me",
    "my",
    "your",
    "our",
    "their",
    "please",
    "tell",
    "explain",
    "summarize",
    "summary",
    "give",
    "show",
];

const CN_STOPWORDS_MULTI: &[&str] = &[
    "为什么",
    "有哪些",
    "是多少",
    "告诉我",
    "帮我",
    "总结",
    "一下",
    "什么",
    "怎么",
    "如何",
    "哪些",
    "这个",
    "那个",
    "一个",
    "关于",
    "请帮",
    "告诉",
    "我们",
    "你们",
    "他们",
    "可以",
    "需要",
    "进行",
    "以及",
    "或者",
    "但是",
    "因为",
    "所以",
    "如果",
    "然后",
    "就是",
    "还是",
    "已经",
    "没有",
    "不是",
    "应该",
    "能够",
    "一些",
    "这些",
    "那些",
    "请",
];

const CN_STOPWORD_CHARS: &[char] = &[
    '的', '了', '吗', '呢', '吧', '啊', '请', '我', '你', '他', '她', '它', '是', '在', '和', '与',
    '及', '或', '把', '被', '给', '让', '就', '都', '也', '很', '这', '那', '哪', '么', '呀', '哦',
];

fn push_keyword(out: &mut Vec<String>, kw: String, max: usize) {
    if kw.is_empty() || out.len() >= max || out.iter().any(|k| k == &kw) {
        return;
    }
    out.push(kw);
}

fn is_cjk(c: char) -> bool {
    matches!(
        c as u32,
        0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0x20000..=0x2A6DF
            | 0x2A700..=0x2EBEF
    )
}

fn collect_cjk_keywords(segment: &str, out: &mut Vec<String>, max: usize) {
    let chars: Vec<char> = segment.chars().collect();
    let mut piece_start = 0usize;
    let mut pos = 0usize;
    while pos < chars.len() {
        if let Some(len) = match_stopword(&chars[pos..]) {
            collect_cjk_piece(&chars[piece_start..pos], out, max);
            pos += len;
            piece_start = pos;
        } else {
            pos += 1;
        }
    }
    if piece_start < chars.len() {
        collect_cjk_piece(&chars[piece_start..], out, max);
    }
}

fn match_stopword(rest: &[char]) -> Option<usize> {
    let mut best: Option<usize> = None;
    for sw in CN_STOPWORDS_MULTI {
        let sw_chars: Vec<char> = sw.chars().collect();
        if rest.len() >= sw_chars.len() && rest[..sw_chars.len()] == sw_chars[..] {
            let len = sw_chars.len();
            if best.is_none_or(|b| len > b) {
                best = Some(len);
            }
        }
    }
    best
}

fn collect_cjk_piece(piece: &[char], out: &mut Vec<String>, max: usize) {
    let mut start = 0usize;
    let mut end = piece.len();
    while start < end && CN_STOPWORD_CHARS.contains(&piece[start]) {
        start += 1;
    }
    while end > start && CN_STOPWORD_CHARS.contains(&piece[end - 1]) {
        end -= 1;
    }
    let trimmed = &piece[start..end];
    if trimmed.is_empty() || out.len() >= max {
        return;
    }
    if trimmed.len() <= 4 {
        let word: String = trimmed.iter().collect();
        if !CN_STOPWORDS_MULTI.contains(&word.as_str()) {
            push_keyword(out, word, max);
        }
        return;
    }
    for pair in trimmed.windows(2) {
        if out.len() >= max {
            return;
        }
        if CN_STOPWORD_CHARS.contains(&pair[0]) || CN_STOPWORD_CHARS.contains(&pair[1]) {
            continue;
        }
        let word: String = pair.iter().collect();
        if !CN_STOPWORDS_MULTI.contains(&word.as_str()) {
            push_keyword(out, word, max);
        }
    }
}

/// Reciprocal Rank Fusion：按 (page_id, block_id) 去重，score = Σ 1/(k + rank_i)，rank 从 1 起；
/// 同键保留首个出现的 title/snippet；按 score 降序、同分按首次出现顺序，截断到 `limit`。
pub fn rrf_fuse(lists: &[Vec<Citation>], k: f64, limit: usize) -> Vec<Citation> {
    if limit == 0 {
        return Vec::new();
    }
    let mut index_by_key: HashMap<(Id, Option<Id>), usize> = HashMap::new();
    let mut entries: Vec<(Citation, f64)> = Vec::new();
    for list in lists {
        for (rank0, cite) in list.iter().enumerate() {
            let rank = (rank0 + 1) as f64;
            let contribution = 1.0 / (k + rank);
            let key = (cite.page_id.clone(), cite.block_id.clone());
            if let Some(&idx) = index_by_key.get(&key) {
                if let Some(entry) = entries.get_mut(idx) {
                    entry.1 += contribution;
                }
            } else {
                let idx = entries.len();
                index_by_key.insert(key, idx);
                entries.push((cite.clone(), contribution));
            }
        }
    }
    entries.sort_by(|a, b| b.1.total_cmp(&a.1));
    entries.truncate(limit);
    entries
        .into_iter()
        .map(|(mut cite, score)| {
            cite.score = score;
            cite
        })
        .collect()
}

/// 余弦相似度；任一向量为零或维度不一致返回 0.0
pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    let mut dot = 0.0f32;
    let mut norm_a = 0.0f32;
    let mut norm_b = 0.0f32;
    for (x, y) in a.iter().zip(b.iter()) {
        dot += x * y;
        norm_a += x * x;
        norm_b += y * y;
    }
    if norm_a <= 0.0 || norm_b <= 0.0 || !norm_a.is_finite() || !norm_b.is_finite() {
        return 0.0;
    }
    dot / (norm_a.sqrt() * norm_b.sqrt())
}

fn truncate_chars(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

fn hit_to_citation(hit: SearchHit) -> Citation {
    Citation {
        page_id: hit.page_id,
        block_id: hit.block_id,
        title: hit.title,
        snippet: truncate_chars(&hit.snippet, 160),
        score: 0.0,
    }
}

fn embed_rerank(
    embedder: &Arc<dyn Embedder>,
    query: &str,
    lists: &[Vec<Citation>],
) -> Option<Vec<Citation>> {
    let mut seen: HashSet<(Id, Option<Id>)> = HashSet::new();
    let mut candidates: Vec<Citation> = Vec::new();
    for list in lists {
        for cite in list {
            let key = (cite.page_id.clone(), cite.block_id.clone());
            if seen.insert(key) {
                candidates.push(cite.clone());
            }
        }
    }
    if candidates.is_empty() {
        return None;
    }
    let mut texts = Vec::with_capacity(candidates.len() + 1);
    texts.push(query.to_string());
    for cite in &candidates {
        texts.push(format!("{}\n{}", cite.title, cite.snippet));
    }
    let vectors = embedder.embed(&texts).ok()?;
    if vectors.len() != texts.len() {
        return None;
    }
    let query_vec = vectors.first()?;
    let mut scored: Vec<(usize, f32)> = candidates
        .iter()
        .enumerate()
        .map(|(i, _)| {
            let sim = vectors
                .get(i + 1)
                .map(|v| cosine(query_vec, v))
                .unwrap_or(0.0);
            (i, sim)
        })
        .collect();
    scored.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut out = Vec::with_capacity(candidates.len());
    for (i, sim) in scored {
        let mut cite = candidates.get(i)?.clone();
        cite.score = f64::from(sim);
        out.push(cite);
    }
    Some(out)
}

impl Retriever for HybridRetriever {
    /// 实现要求：
    /// 1. 召回路 A：`store.search(query, limit*2)`；召回路 B：每个 `extract_keywords` 关键词各 `store.search(kw, limit)`；
    /// 2. `RunScope::CurrentPage(page_id)` 时额外加一路：该页前 12 个非空文本块（block_id 填块 ID，snippet 截 160 字符），
    ///    融合后仍为本页保留至少 `min(本页块数, ceil(limit/2))` 个槽位，保证当前页上下文必然入选；
    /// 3. 有 embedder 时对融合候选的 `title + snippet` 做向量相似度重排作为额外一路再 RRF；embedder 出错静默降级为纯词法；
    /// 4. 返回 `rrf_fuse(..., self.rrf_k, limit)`；snippet 统一按字符（非字节）截断到 160。
    fn retrieve(
        &self,
        store: &dyn Store,
        query: &str,
        scope: &RunScope,
        limit: usize,
    ) -> AgentResult<Vec<Citation>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut lists: Vec<Vec<Citation>> = Vec::new();
        let mut current_page_list: Option<Vec<Citation>> = None;

        if let RunScope::CurrentPage(page_id) = scope
            && let Ok(page) = store.get_page(page_id)
            && page.trashed_at.is_none()
        {
            let blocks = store.list_blocks(page_id)?;
            let mut page_list = Vec::new();
            for block in blocks
                .iter()
                .filter(|b| !b.content.plain_text().trim().is_empty())
                .take(12)
            {
                let text = block.content.plain_text();
                page_list.push(Citation {
                    page_id: page_id.clone(),
                    block_id: Some(block.id.clone()),
                    title: page.title.clone(),
                    snippet: truncate_chars(&text, 160),
                    score: 0.0,
                });
            }
            lists.push(page_list.clone());
            current_page_list = Some(page_list);
        }

        let hits = store.search(query, limit.saturating_mul(2))?;
        lists.push(hits.into_iter().map(hit_to_citation).collect());

        for kw in extract_keywords(query) {
            let hits = store.search(&kw, limit)?;
            let cites: Vec<Citation> = hits.into_iter().map(hit_to_citation).collect();
            if !cites.is_empty() {
                lists.push(cites);
            }
        }

        if let Some(embedder) = &self.embedder
            && let Some(ranked) = embed_rerank(embedder, query, &lists)
        {
            lists.push(ranked);
        }

        let mut fused = rrf_fuse(&lists, self.rrf_k, limit);
        if let Some(page_list) = current_page_list
            && !page_list.is_empty()
        {
            let same = |a: &Citation, b: &Citation| {
                a.page_id == b.page_id && a.block_id == b.block_id
            };
            let reserve = page_list.len().min(limit.div_ceil(2).max(1));
            let mut selected: Vec<Citation> = Vec::with_capacity(limit);
            for cite in page_list.iter().take(reserve) {
                if selected.len() >= limit {
                    break;
                }
                if selected.iter().any(|s| same(s, cite)) {
                    continue;
                }
                let mut chosen = fused
                    .iter()
                    .find(|c| same(c, cite))
                    .cloned()
                    .unwrap_or_else(|| cite.clone());
                if chosen.score == 0.0 {
                    chosen.score = 1.0 / (self.rrf_k + 1.0);
                }
                selected.push(chosen);
            }
            for cite in fused {
                if selected.len() >= limit {
                    break;
                }
                if !selected.iter().any(|s| same(s, &cite)) {
                    selected.push(cite);
                }
            }
            fused = selected;
        }
        Ok(fused)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::error::AgentError;
    use runotion_core::{BlockKind, CreatePageInput, PageKind, PageStyle, RichText, SqliteStore};

    fn create_page(store: &SqliteStore, title: &str) -> Id {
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

    fn add_block(store: &SqliteStore, page_id: &Id, text: &str) -> Id {
        let anchor = store
            .list_blocks(page_id)
            .unwrap()
            .last()
            .map(|b| b.id.clone());
        store
            .create_block(
                page_id,
                None,
                anchor.as_ref(),
                BlockKind::Paragraph,
                RichText::from_plain(text),
            )
            .unwrap()
            .id
    }

    fn cite(page: u8, block: Option<u8>) -> Citation {
        Citation {
            page_id: Id::from_raw(format!("p{page}")),
            block_id: block.map(|b| Id::from_raw(format!("b{b}"))),
            title: format!("t{page}"),
            snippet: format!("s{page}"),
            score: 0.0,
        }
    }

    struct FailingEmbedder;

    impl Embedder for FailingEmbedder {
        fn embed(&self, _texts: &[String]) -> AgentResult<Vec<Vec<f32>>> {
            Err(AgentError::Tool("embedding backend unavailable".into()))
        }
    }

    #[test]
    fn extract_keywords_chinese_bigrams_and_stopwords() {
        let kws = extract_keywords("帮我总结一下区块链技术发展的笔记");
        for must in ["区块", "块链", "技术", "发展", "笔记"] {
            assert!(kws.contains(&must.to_string()), "missing {must} in {kws:?}");
        }
        for banned in ["帮我", "总结", "一下", "的", "的笔", "展的"] {
            assert!(
                !kws.contains(&banned.to_string()),
                "unexpected {banned} in {kws:?}"
            );
        }
        assert!(kws.len() <= 8);
    }

    #[test]
    fn extract_keywords_english_lowercase_dedup_and_limit() {
        let kws = extract_keywords("The Rust RUST Vector vector database search engine");
        assert_eq!(
            kws,
            vec![
                "rust".to_string(),
                "vector".to_string(),
                "database".to_string(),
                "search".to_string(),
                "engine".to_string(),
            ]
        );
        let many = extract_keywords("one two three four five six seven eight nine ten");
        assert_eq!(many.len(), 8);
        assert_eq!(many[0], "one");
        assert_eq!(many[7], "eight");
    }

    #[test]
    fn rrf_fuses_dual_path_hit_to_first() {
        let list_a = vec![cite(1, None), cite(2, None)];
        let list_b = vec![cite(2, None), cite(3, None)];
        let fused = rrf_fuse(&[list_a, list_b], 60.0, 10);
        assert_eq!(fused.len(), 3);
        assert_eq!(fused[0].page_id, Id::from_raw("p2"));
        assert_eq!(fused[1].page_id, Id::from_raw("p1"));
        assert_eq!(fused[2].page_id, Id::from_raw("p3"));
        let expected = 1.0 / 62.0 + 1.0 / 61.0;
        assert!((fused[0].score - expected).abs() < 1e-12);
        assert!((fused[1].score - 1.0 / 61.0).abs() < 1e-12);
        assert!((fused[2].score - 1.0 / 62.0).abs() < 1e-12);
    }

    #[test]
    fn rrf_respects_limit_and_dedupes_by_block() {
        let list = vec![
            cite(1, Some(1)),
            cite(1, Some(2)),
            cite(2, None),
            cite(3, None),
            cite(4, None),
        ];
        let fused = rrf_fuse(&[list.clone(), list], 60.0, 2);
        assert_eq!(fused.len(), 2);
        assert_eq!(fused[0].block_id, Some(Id::from_raw("b1")));
        assert_eq!(fused[1].block_id, Some(Id::from_raw("b2")));
        assert_eq!(rrf_fuse(&[], 60.0, 5).len(), 0);
    }

    #[test]
    fn cosine_handles_zero_vectors_and_dimension_mismatch() {
        assert_eq!(cosine(&[0.0, 0.0], &[1.0, 2.0]), 0.0);
        assert_eq!(cosine(&[1.0, 0.0], &[0.0, 0.0]), 0.0);
        assert_eq!(cosine(&[1.0], &[1.0, 2.0]), 0.0);
        assert_eq!(cosine(&[], &[]), 0.0);
        assert!((cosine(&[1.0, 0.0], &[1.0, 0.0]) - 1.0).abs() < 1e-6);
        assert!(cosine(&[1.0, 0.0], &[0.0, 1.0]).abs() < 1e-6);
    }

    #[test]
    fn retrieve_current_page_blocks_are_always_included() {
        let store = SqliteStore::open_in_memory("t").unwrap();
        let current = create_page(&store, "当前页");
        let b1 = add_block(&store, &current, "alpha content");
        let b2 = add_block(&store, &current, "unrelated deep note");
        let other = create_page(&store, "Other");
        add_block(&store, &other, "alpha content");

        let retriever = HybridRetriever::default();
        let results = retriever
            .retrieve(&store, "alpha", &RunScope::CurrentPage(current.clone()), 10)
            .unwrap();
        assert!(
            results
                .iter()
                .any(|c| c.page_id == current && c.block_id.as_ref() == Some(&b1))
        );
        assert!(
            results
                .iter()
                .any(|c| c.page_id == current && c.block_id.as_ref() == Some(&b2))
        );
        assert!(results.iter().any(|c| c.page_id == other));
        // 当前页列表置于融合首位：在 limit=1 且命中并列时当前页优先
        let top = retriever
            .retrieve(&store, "alpha", &RunScope::CurrentPage(current.clone()), 1)
            .unwrap();
        assert_eq!(top.len(), 1);
        assert_eq!(top[0].page_id, current);
    }

    #[test]
    fn embedder_failure_gracefully_degrades_to_lexical() {
        let store = SqliteStore::open_in_memory("t").unwrap();
        let page = create_page(&store, "Rust 指南");
        add_block(&store, &page, "Ownership and borrowing in Rust");
        add_block(&store, &page, "Lifetimes explain references");

        let lexical = HybridRetriever::default();
        let with_failing = HybridRetriever {
            embedder: Some(Arc::new(FailingEmbedder)),
            rrf_k: 60.0,
        };
        let a = lexical
            .retrieve(&store, "Rust ownership", &RunScope::Workspace, 5)
            .unwrap();
        let b = with_failing
            .retrieve(&store, "Rust ownership", &RunScope::Workspace, 5)
            .unwrap();
        assert!(!a.is_empty());
        assert_eq!(a, b);
    }

    #[test]
    fn retrieve_truncates_snippets_by_chars() {
        let store = SqliteStore::open_in_memory("t").unwrap();
        let page = create_page(&store, "长文");
        let long = "汉".repeat(300);
        add_block(&store, &page, &long);
        let retriever = HybridRetriever::default();
        let results = retriever
            .retrieve(&store, "汉", &RunScope::Workspace, 5)
            .unwrap();
        assert!(!results.is_empty());
        for c in results {
            assert!(c.snippet.chars().count() <= 160);
        }
    }

    #[test]
    fn current_page_reserves_slots_when_query_only_matches_other_pages() {
        let store = SqliteStore::open_in_memory("t").unwrap();
        let current = create_page(&store, "当前页");
        for i in 0..4 {
            add_block(&store, &current, &format!("current block {i}"));
        }
        let other = create_page(&store, "Other");
        for i in 0..8 {
            add_block(&store, &other, &format!("needle unique {i}"));
        }
        let retriever = HybridRetriever::default();
        let results = retriever
            .retrieve(&store, "needle", &RunScope::CurrentPage(current.clone()), 2)
            .unwrap();
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].page_id, current);
        assert!(results.iter().any(|c| c.page_id == other));
    }
}
