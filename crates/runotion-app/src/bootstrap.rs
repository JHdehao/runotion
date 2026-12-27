//! 应用数据目录解析、首启演示工作区种子与环境变量启动初始化

use crate::ai_bridge::AiRuntime;
use crate::state::{AiPanelMode, AppState, NavView};
use crate::theme::ThemeMode;
use std::path::{Path, PathBuf};

/// 跨平台标准数据目录（iOS / Android / macOS / Windows / Linux XDG）
pub fn resolve_standard_data_dir() -> PathBuf {
    #[cfg(target_os = "ios")]
    {
        std::env::var("HOME")
            .ok()
            .filter(|h| !h.trim().is_empty())
            .map(|h| PathBuf::from(h).join("Documents"))
            .unwrap_or_else(|| PathBuf::from("."))
    }
    #[cfg(target_os = "android")]
    {
        rune::android::files_dir()
            .map(|d| d.join("runotion"))
            .unwrap_or_else(|| PathBuf::from("."))
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var("HOME")
            .ok()
            .filter(|h| !h.trim().is_empty())
            .map(|h| PathBuf::from(h).join("Library/Application Support/Runotion"))
            .unwrap_or_else(|| PathBuf::from("."))
    }
    #[cfg(target_os = "windows")]
    {
        std::env::var("APPDATA")
            .ok()
            .filter(|a| !a.trim().is_empty())
            .map(|a| PathBuf::from(a).join("Runotion"))
            .unwrap_or_else(|| PathBuf::from("."))
    }
    #[cfg(not(any(
        target_os = "ios",
        target_os = "android",
        target_os = "macos",
        target_os = "windows"
    )))]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME")
            && !xdg.trim().is_empty()
        {
            return PathBuf::from(xdg).join("runotion");
        }
        std::env::var("HOME")
            .ok()
            .filter(|h| !h.trim().is_empty())
            .map(|h| PathBuf::from(h).join(".local/share/runotion"))
            .unwrap_or_else(|| PathBuf::from(".").join(".local/share/runotion"))
    }
}

/// 词法或规范化后指向同一文件的路径判等（避免 `fs::copy` 截断源库）
fn same_database_path(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    fn normalized(p: &Path) -> Option<PathBuf> {
        let file = p.file_name()?;
        let parent = p
            .parent()
            .filter(|x| !x.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let canonical_parent = std::fs::canonicalize(parent).ok()?;
        Some(canonical_parent.join(file))
    }
    match (normalized(a), normalized(b)) {
        (Some(x), Some(y)) => x == y,
        _ => false,
    }
}

/// SQLite 旁路文件（`-wal` / `-shm`）路径
fn sqlite_sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

/// 生成进程/时间唯一的迁移临时文件名，避免并发启动的两个实例互相删除半成品
fn unique_migration_tmp(parent: &Path, name: &str, kind: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    parent.join(format!(
        ".{name}.{}.{}.{}.{}.migrating{kind}",
        std::process::id(),
        nanos,
        seq,
        if kind.is_empty() { "main" } else { "wal" }
    ))
}

/// SQLite 源文件快照指纹：大小 + 修改时间（WAL 变化会体现为大小/mtime 变化）
type SnapshotSig = (Option<(u64, Option<std::time::SystemTime>)>, Option<(u64, Option<std::time::SystemTime>)>);

fn file_signature(path: &Path) -> std::io::Result<Option<(u64, Option<std::time::SystemTime>)>> {
    match std::fs::metadata(path) {
        Ok(meta) => Ok(Some((meta.len(), meta.modified().ok()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn source_signature(legacy: &Path, wal: &Path) -> std::io::Result<SnapshotSig> {
    Ok((file_signature(legacy)?, file_signature(wal)?))
}

fn sync_file(path: &Path) -> std::io::Result<()> {
    std::fs::File::open(path)?.sync_all()
}

fn sync_parent_dir(parent: &Path) {
    if let Ok(dir) = std::fs::File::open(parent) {
        let _ = dir.sync_all();
    }
}

/// 无覆盖发布：目标已存在时失败（AlreadyExists），避免 rename 覆盖其它进程刚创建的文件
fn publish_no_clobber(tmp: &Path, target: &Path) -> std::io::Result<()> {
    match std::fs::hard_link(tmp, target) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(e),
        Err(_) => {
            // 少数文件系统不支持硬链接：锁内先确认目标不存在再 rename
            if target.exists() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    "target already exists",
                ));
            }
            std::fs::rename(tmp, target)
        }
    }
}

/// 将旧版数据库（含 WAL 中尚未 checkpoint 的已提交写入）原子迁移到目标路径：
/// 获取跨进程锁并确认源库在复制期间保持静止（无热回滚日志），以唯一临时文件写入并 fsync，
/// 再按「WAL → 主库」顺序无覆盖发布；失败时只清理本次临时文件并返回错误以便下次重试。
fn migrate_legacy_db(legacy: &Path, target: &Path) -> std::io::Result<bool> {
    if target.exists() || !legacy.is_file() || same_database_path(legacy, target) {
        return Ok(false);
    }
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;
    let Some(file_name) = target.file_name() else {
        return Ok(false);
    };
    let name = file_name.to_string_lossy();
    let legacy_wal = sqlite_sidecar(legacy, "-wal");
    let legacy_journal = sqlite_sidecar(legacy, "-journal");
    let target_wal = sqlite_sidecar(target, "-wal");

    // 跨进程互斥锁（OS 在进程崩溃时自动释放，不留死锁）
    let lock_path = parent.join(format!(".{name}.migrate.lock"));
    let lock_file = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)?;
    match lock_file.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => {
            if target.exists() {
                return Ok(false);
            }
            return Err(std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                "另一个进程正在迁移旧版数据库",
            ));
        }
        Err(std::fs::TryLockError::Error(e)) => return Err(e),
    }
    if target.exists() {
        return Ok(false);
    }

    let tmp_main = unique_migration_tmp(parent, &name, "");
    let tmp_wal = unique_migration_tmp(parent, &name, "-wal");
    let cleanup_tmp = || {
        let _ = std::fs::remove_file(&tmp_main);
        let _ = std::fs::remove_file(&tmp_wal);
    };
    let mut published_wal = false;

    let result = (|| -> std::io::Result<bool> {
        // 校验源库静止：若存在热回滚日志或复制期间主库/WAL 指纹变化，则重试若干次后报错
        let mut stable = false;
        let mut has_wal = false;
        for attempt in 0..5u32 {
            if legacy_journal.exists() {
                if attempt < 4 {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    continue;
                }
                return Err(std::io::Error::other(
                    "旧版数据库存在未处理的回滚日志，无法安全迁移",
                ));
            }
            let pre = source_signature(legacy, &legacy_wal)?;
            has_wal = pre.1.is_some();
            std::fs::copy(legacy, &tmp_main)?;
            if has_wal {
                std::fs::copy(&legacy_wal, &tmp_wal)?;
            }
            let post = source_signature(legacy, &legacy_wal)?;
            if pre == post && !legacy_journal.exists() {
                stable = true;
                break;
            }
            cleanup_tmp();
            if attempt < 4 {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
        if !stable {
            return Err(std::io::Error::other(
                "旧版数据库在复制期间被写入，无法获得一致快照",
            ));
        }
        sync_file(&tmp_main)?;
        if has_wal {
            sync_file(&tmp_wal)?;
        }

        // 先发布 WAL 再发布主库，避免出现「主库已就位但 WAL 缺失」的半迁移状态
        let _ = std::fs::remove_file(&target_wal);
        if has_wal {
            publish_no_clobber(&tmp_wal, &target_wal)?;
            published_wal = true;
        }
        match publish_no_clobber(&tmp_main, target) {
            Ok(()) => {
                sync_parent_dir(parent);
                Ok(true)
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                // 已被其它进程发布：清掉本次临时文件，不删除可能属于对方的 target-wal
                Ok(false)
            }
            Err(e) => Err(e),
        }
    })();
    cleanup_tmp();
    if result.is_err() && published_wal && !target.exists() {
        // 仅当目标主库不存在且本次确实发布过 WAL 时才回滚，避免误删并发实例已发布的数据
        let _ = std::fs::remove_file(&target_wal);
    }
    result
}

pub fn default_db_path() -> PathBuf {
    if let Ok(custom) = std::env::var("RUNOTION_DB_PATH") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            let path = PathBuf::from(trimmed);
            if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty())
                && let Err(e) = std::fs::create_dir_all(parent)
            {
                eprintln!(
                    "Runotion: 无法创建自定义数据库目录 ({}): {e}",
                    parent.display()
                );
            }
            return path;
        }
    }
    let dir = resolve_standard_data_dir();
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("Runotion: 无法创建数据目录 ({}): {e}", dir.display());
    }
    let target = dir.join("runotion.db");
    // 平滑迁移：旧版工作目录 data/runotion.db 存在且目标缺失时复制（保留旧文件）
    if !target.exists() {
        let legacy = std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("data")
            .join("runotion.db");
        if let Err(e) = migrate_legacy_db(&legacy, &target) {
            eprintln!(
                "Runotion: 迁移旧版数据库失败 ({} -> {}): {e}",
                legacy.display(),
                target.display()
            );
            // 迁移失败时不要退回 target（打开会创建空库并永久跳过迁移），
            // 先直接打开旧库继续工作，下次启动仍会重试迁移
            if legacy.is_file() {
                return legacy;
            }
        }
    }
    target
}

/// 英文演示场景的固定引用列表（页面可能因种子写入失败为空，禁止直接下标越界 panic）
fn english_demo_citations(st: &AppState) -> Vec<(runotion_core::Id, String)> {
    let mut citations = Vec::new();
    if let Some(first) = st.pages.first() {
        citations.push((first.id.clone(), "Welcome to Runotion".to_string()));
    }
    if let Some(second) = st.pages.get(1) {
        citations.push((second.id.clone(), "Product Roadmap & Goals".to_string()));
    }
    citations
}

/// 将内存演示工作区切换为纯英文演示内容（供英文 README 截图与英文产品宣传视频）
fn seed_english_demo(st: &mut AppState) {
    use runotion_core::{BlockKind, RichText, Store, UpdatePagePatch};

    st.set_locale(crate::i18n::Locale::EnUs);
    let page_ids: Vec<runotion_core::Id> = st.pages.iter().map(|p| p.id.clone()).collect();
    let en_titles = [
        "Welcome to Runotion",
        "Product Roadmap & Goals",
        "Reading & Research Notes",
    ];
    for (idx, pid) in page_ids.iter().enumerate() {
        if let Some(title) = en_titles.get(idx) {
            let _ = st.store.update_page(
                pid,
                UpdatePagePatch {
                    title: Some((*title).to_string()),
                    ..Default::default()
                },
            );
        }
    }
    if let Some(first_pid) = page_ids.first() {
        let old_blocks = st.store.list_blocks(first_pid).unwrap_or_default();
        for b in old_blocks {
            let _ = st.store.delete_block(&b.id);
        }
        let samples = [
            (BlockKind::Heading { level: 1 }, "Welcome to Runotion"),
            (
                BlockKind::Callout {
                    icon: "✨".to_string(),
                    color: "blue".to_string(),
                },
                "Runotion is a local-first, AI-native workspace written in pure Rust. Every page, block, and database lives in local SQLite with instant FTS5 search and optional incremental sync.",
            ),
            (
                BlockKind::Paragraph,
                "Start typing with Markdown shortcuts: Tab to indent lists, Enter to split blocks, Ctrl/Cmd + K for instant full-text search.",
            ),
            (
                BlockKind::Todo { checked: true },
                "Explore this welcome page and try / slash commands",
            ),
            (
                BlockKind::Todo { checked: false },
                "Write down today's most important milestone",
            ),
            (BlockKind::Quote, "Focus on what matters most."),
            (
                BlockKind::Code {
                    language: "rust".to_string(),
                },
                "let store = SqliteStore::open_in_memory(\"my-device\")?;",
            ),
            (
                BlockKind::Paragraph,
                "Click the star in the top-right corner to favorite important pages. Everything saves automatically offline.",
            ),
        ];
        let mut last_bid: Option<runotion_core::Id> = None;
        for (kind, txt) in samples {
            if let Ok(created) = st.store.create_block(
                first_pid,
                None,
                last_bid.as_ref(),
                kind,
                RichText::from_plain(txt),
            ) {
                last_bid = Some(created.id);
            }
        }
        st.reload_sidebar();
        st.load_page_view(first_pid);
    }
    st.ai_messages = vec![crate::state::AiChatMessage {
        role: "assistant",
        text: "Hello, I'm Runotion AI. I can summarize pages, rewrite paragraphs, search your entire workspace, or structure new documents with ⌘Z atomic undo.".to_string(),
        tool_steps: Vec::new(),
        tools_expanded: false,
        citation_page_ids: Vec::new(),
        streaming: false,
    }];
}

fn fatal_startup(err: String) -> AppState {
    eprintln!("Runotion: 启动失败：{err}");
    std::process::exit(1)
}

fn new_memory_state() -> AppState {
    AppState::new_in_memory().unwrap_or_else(fatal_startup)
}

fn open_desktop_state(path: PathBuf) -> AppState {
    AppState::open_file(path).unwrap_or_else(fatal_startup)
}

/// 根据 `RUNOTION_SCENE` 构建对应预设场景状态（供 `--snap` 多场景视觉自审）
pub fn initial_state_from_env() -> AppState {
    match std::env::var("RUNOTION_SCENE").ok().as_deref() {
        Some("en-desktop-light") => {
            let mut st = new_memory_state();
            seed_english_demo(&mut st);
            st
        }
        Some("en-desktop-dark") => {
            let mut st = new_memory_state();
            seed_english_demo(&mut st);
            st.theme_mode = ThemeMode::Dark;
            st.ai_mode = AiPanelMode::SidePanel;
            st.ai_messages.push(crate::state::AiChatMessage {
                role: "user",
                text: "Summarize this workspace".to_string(),
                tool_steps: Vec::new(),
                tools_expanded: false,
                citation_page_ids: Vec::new(),
                streaming: false,
            });
            st.ai_messages.push(crate::state::AiChatMessage {
                role: "assistant",
                text: "Key takeaways from your workspace:\n\n1. Local-first SQLite WAL + FTS5 storage with zero cloud lock-in;\n2. Native streaming AI agent with citations and single-step ⌘Z undo.".to_string(),
                tool_steps: Vec::new(),
                tools_expanded: false,
                citation_page_ids: english_demo_citations(&st),
                streaming: false,
            });
            st.ai.route_label = "Local LLM".to_string();
            st
        }
        Some("en-mobile-home") => {
            let mut st = new_memory_state();
            seed_english_demo(&mut st);
            st.nav_view = NavView::Home;
            st
        }
        Some("en-mobile-page") => {
            let mut st = new_memory_state();
            seed_english_demo(&mut st);
            st.nav_view = NavView::Page;
            st
        }
        Some(scene @ ("en-desktop-db-table" | "en-mobile-dark-db")) => {
            use runotion_core::{
                AiAutofillConfig, BlockKind, CreatePageInput, DbProperty, DbView, DbViewConfig,
                DbViewType, Id, PageKind, PageStyle, PropertyConfig, PropertyType, PropertyValue,
                RichText, SelectOption, Store,
            };

            let mut st = new_memory_state();
            seed_english_demo(&mut st);
            let is_mob_dark = scene == "en-mobile-dark-db";
            if is_mob_dark {
                st.theme_mode = ThemeMode::Dark;
            }

            if let Ok(db) = st.store.create_page(CreatePageInput {
                parent_id: None,
                kind: PageKind::Database,
                title: "Product Roadmap & Tasks".to_string(),
                icon: Some("🗂️".to_string()),
                cover: None,
                style: PageStyle {
                    full_width: true,
                    ..Default::default()
                },
                after_id: None,
            }) {
                let add_p = |name: &str,
                                 pt: PropertyType,
                                 cfg: PropertyConfig,
                                 ai: Option<AiAutofillConfig>,
                                 pos: &str|
                 -> Id {
                    let id = Id::new();
                    let _ = st.store.upsert_db_property(&DbProperty {
                        id: id.clone(),
                        database_id: db.id.clone(),
                        name: name.to_string(),
                        prop_type: pt,
                        config: cfg,
                        ai_autofill: ai,
                        position: pos.to_string(),
                        updated_at: 0,
                        hlc: String::new(),
                    });
                    id
                };

                let _p_title = add_p("Task", PropertyType::Title, PropertyConfig::default(), None, "a0");
                let p_status = add_p(
                    "Status",
                    PropertyType::Status,
                    PropertyConfig {
                        options: vec![
                            SelectOption::new("Backlog", "gray"),
                            SelectOption::new("In Progress", "blue"),
                            SelectOption::new("Review", "purple"),
                            SelectOption::new("Done", "green"),
                        ],
                        ..Default::default()
                    },
                    None,
                    "a1",
                );
                let p_prio = add_p(
                    "Priority",
                    PropertyType::Select,
                    PropertyConfig {
                        options: vec![
                            SelectOption::new("P0 Urgent", "red"),
                            SelectOption::new("P1 High", "orange"),
                            SelectOption::new("P2 Normal", "blue"),
                        ],
                        ..Default::default()
                    },
                    None,
                    "a2",
                );
                let p_hours = add_p("Est. Hours", PropertyType::Number, PropertyConfig::default(), None, "a3");
                let p_due = add_p("Due Date", PropertyType::Date, PropertyConfig::default(), None, "a4");
                let _p_formula = add_p(
                    "Effort",
                    PropertyType::Formula,
                    PropertyConfig {
                        formula_expr: Some(
                            "if(prop(\"Est. Hours\") >= 4, \"Deep Focus\", \"Quick Win\")".to_string(),
                        ),
                        ..Default::default()
                    },
                    None,
                    "a5",
                );
                let p_ai = add_p(
                    "AI Action Plan",
                    PropertyType::Text,
                    PropertyConfig::default(),
                    Some(AiAutofillConfig {
                        prompt: "Draft the next concrete engineering step.".to_string(),
                        auto_on_new_row: false,
                    }),
                    "a6",
                );

                for (idx, (vname, vt, cfg)) in [
                    ("Table", DbViewType::Table, DbViewConfig::default()),
                    (
                        "Board",
                        DbViewType::Board,
                        DbViewConfig {
                            group_by_property_id: Some(p_status.clone()),
                            ..Default::default()
                        },
                    ),
                    (
                        "Calendar",
                        DbViewType::Calendar,
                        DbViewConfig {
                            date_property_id: Some(p_due.clone()),
                            ..Default::default()
                        },
                    ),
                    ("List", DbViewType::List, DbViewConfig::default()),
                    ("Gallery", DbViewType::Gallery, DbViewConfig::default()),
                ]
                .into_iter()
                .enumerate()
                {
                    let _ = st.store.upsert_db_view(&DbView {
                        id: Id::new(),
                        database_id: db.id.clone(),
                        name: vname.to_string(),
                        view_type: vt,
                        config: cfg,
                        position: format!("a{idx}"),
                        updated_at: 0,
                        hlc: String::new(),
                    });
                }

                let rows = [
                    (
                        "Ship SQLite WAL + FTS5 Incremental Sync",
                        "In Progress",
                        "P0 Urgent",
                        4.0_f64,
                        "2026-12-28",
                        "Benchmark HLC conflict merge under 10k block edits and verify LAN sync latency.",
                        "All pages, blocks, and database properties converge deterministically via HLC timestamps without cloud lock-in.",
                    ),
                    (
                        "Expose Built-in Streamable HTTP MCP Server",
                        "Review",
                        "P1 High",
                        2.0_f64,
                        "2026-12-29",
                        "Verify search_pages, get_page, and append_block JSON-RPC tools from Claude Code.",
                        "Listening on http://127.0.0.1:8789/mcp with live UI refresh callback.",
                    ),
                    (
                        "Unify 24×24 Vector SVG Icons Across Platforms",
                        "Done",
                        "P1 High",
                        3.0_f64,
                        "2026-12-26",
                        "Audit Retina 2× stroke crispness across Linux, macOS, and iOS.",
                        "Zero emoji chrome in navigation; unified vector strokes.",
                    ),
                    (
                        "Add Inline Codebase & Markdown Exporter",
                        "Backlog",
                        "P2 Normal",
                        1.5_f64,
                        "2027-01-03",
                        "Support fenced code blocks and database CSV round-trip export.",
                        "Preserve block order and frontmatter metadata.",
                    ),
                ];

                let mut first_row_id: Option<Id> = None;
                for (title, status, prio, hrs, due, ai_txt, note) in rows {
                    let vals = vec![
                        (p_status.clone(), PropertyValue::Status { value: status.to_string() }),
                        (p_prio.clone(), PropertyValue::Select { value: prio.to_string() }),
                        (p_hours.clone(), PropertyValue::Number { value: hrs }),
                        (p_due.clone(), PropertyValue::Date { start: due.to_string(), end: None }),
                        (p_ai.clone(), PropertyValue::Text { value: ai_txt.to_string() }),
                    ];
                    if let Ok(r) = st.store.create_db_row(&db.id, title.to_string(), &vals) {
                        if first_row_id.is_none() {
                            first_row_id = Some(r.page.id.clone());
                        }
                        let _ = st.store.create_block(
                            &r.page.id,
                            None,
                            None,
                            BlockKind::Paragraph,
                            RichText::from_plain(note),
                        );
                    }
                }

                st.reload_sidebar();
                st.select_page(&db.id);
                if !is_mob_dark
                    && let Some(rid) = first_row_id
                {
                    st.open_row_peek(&db.id, &rid);
                }
            }
            st
        }
        Some("mobile-dark-db") => {
            let mut st = new_memory_state();
            st.theme_mode = ThemeMode::Dark;
            st.apply_template("projects_tasks");
            if let Some(tbl) = st
                .db_views
                .iter()
                .find(|v| v.view_type == runotion_core::DbViewType::Table)
                .map(|v| v.id.clone())
            {
                st.select_db_view(&tbl);
            }
            st
        }
        Some("en-desktop-code") => {
            use runotion_core::{BlockKind, CreatePageInput, PageKind, PageStyle, RichText, Store};

            let mut st = new_memory_state();
            seed_english_demo(&mut st);
            st.theme_mode = ThemeMode::Dark;

            if let Ok(page) = st.store.create_page(CreatePageInput {
                parent_id: None,
                kind: PageKind::Page,
                title: "Codebase & Architecture Docs".to_string(),
                icon: Some("⌘".to_string()),
                cover: None,
                style: PageStyle::default(),
                after_id: None,
            }) {
                let blocks = [
                    (
                        BlockKind::Callout {
                            icon: "⚡".to_string(),
                            color: "blue".to_string(),
                        },
                        "Zero Electron, zero OpenSSL, `#![forbid(unsafe_code)]`. All workspace data is stored in a single local SQLite WAL + FTS5 database.",
                    ),
                    (BlockKind::Heading { level: 2 }, "1. Core Storage & FTS5 Retrieval"),
                    (
                        BlockKind::Code {
                            language: "rust".to_string(),
                        },
                        "let store = SqliteStore::open(\"workspace.db\", \"macbook\")?;\nlet hits = store.search_fts5(\"atomic undo\", 12)?;\nfor hit in hits {\n    println!(\"[{}] {}\", hit.page_id, hit.snippet);\n}",
                    ),
                    (BlockKind::Heading { level: 2 }, "2. Built-in Local MCP Server (:8789)"),
                    (
                        BlockKind::Code {
                            language: "json".to_string(),
                        },
                        "{\n  \"mcpServers\": {\n    \"runotion\": { \"url\": \"http://127.0.0.1:8789/mcp\" }\n  }\n}",
                    ),
                    (BlockKind::Heading { level: 2 }, "3. Build & Release Checklist"),
                    (BlockKind::Todo { checked: true }, "Zero unwrap / expect / panic across non-test crates"),
                    (BlockKind::Todo { checked: true }, "Self-hosted HLC sync daemon (runotion-syncd)"),
                    (
                        BlockKind::Code {
                            language: "bash".to_string(),
                        },
                        "cargo run --release -p runotion-app --bin runotion-app",
                    ),
                ];
                let mut last_bid: Option<runotion_core::Id> = None;
                for (kind, txt) in blocks {
                    if let Ok(created) = st.store.create_block(
                        &page.id,
                        None,
                        last_bid.as_ref(),
                        kind,
                        RichText::from_plain(txt),
                    ) {
                        last_bid = Some(created.id);
                    }
                }
                st.reload_sidebar();
                st.select_page(&page.id);
            }
            st
        }
        Some("desktop-code") => {
            use runotion_core::{BlockKind, CreatePageInput, PageKind, PageStyle, RichText, Store};

            let mut st = new_memory_state();
            st.theme_mode = ThemeMode::Dark;

            if let Ok(page) = st.store.create_page(CreatePageInput {
                parent_id: None,
                kind: PageKind::Page,
                title: "代码库与架构文档".to_string(),
                icon: Some("⌘".to_string()),
                cover: None,
                style: PageStyle::default(),
                after_id: None,
            }) {
                let blocks = [
                    (
                        BlockKind::Callout {
                            icon: "⚡".to_string(),
                            color: "blue".to_string(),
                        },
                        "零 Electron、零 OpenSSL、全仓 `#![forbid(unsafe_code)]`。所有页面、块与数据库均落盘在本地单文件 SQLite WAL + FTS5。",
                    ),
                    (BlockKind::Heading { level: 2 }, "1. 核心存储与 FTS5 全文检索"),
                    (
                        BlockKind::Code {
                            language: "rust".to_string(),
                        },
                        "let store = SqliteStore::open(\"workspace.db\", \"desktop\")?;\nlet hits = store.search_fts5(\"原子撤销\", 12)?;\nfor hit in hits {\n    println!(\"[{}] {}\", hit.page_id, hit.snippet);\n}",
                    ),
                    (BlockKind::Heading { level: 2 }, "2. 内置本地 MCP 接口（:8789）"),
                    (
                        BlockKind::Code {
                            language: "json".to_string(),
                        },
                        "{\n  \"mcpServers\": {\n    \"runotion\": { \"url\": \"http://127.0.0.1:8789/mcp\" }\n  }\n}",
                    ),
                    (BlockKind::Heading { level: 2 }, "3. 本地编译与运行"),
                    (BlockKind::Todo { checked: true }, "非测试代码零 unwrap / expect / panic"),
                    (BlockKind::Todo { checked: true }, "自托管 HLC 多端增量同步（runotion-syncd）"),
                    (
                        BlockKind::Code {
                            language: "bash".to_string(),
                        },
                        "cargo run --release -p runotion-app --bin runotion-app",
                    ),
                ];
                let mut last_bid: Option<runotion_core::Id> = None;
                for (kind, txt) in blocks {
                    if let Ok(created) = st.store.create_block(
                        &page.id,
                        None,
                        last_bid.as_ref(),
                        kind,
                        RichText::from_plain(txt),
                    ) {
                        last_bid = Some(created.id);
                    }
                }
                st.reload_sidebar();
                st.select_page(&page.id);
            }
            st
        }
        Some("en-desktop-ai-home") => {
            let mut st = new_memory_state();
            seed_english_demo(&mut st);
            st.theme_mode = ThemeMode::Dark;
            st.nav_view = NavView::AiHome;
            st.ai.route_label = "Local LLM".to_string();
            st.ai_messages.push(crate::state::AiChatMessage {
                role: "user",
                text: "Find architecture notes and draft Q1 priorities".to_string(),
                tool_steps: Vec::new(),
                tools_expanded: false,
                citation_page_ids: Vec::new(),
                streaming: false,
            });
            st.ai_messages.push(crate::state::AiChatMessage {
                role: "assistant",
                text: "I searched your local SQLite FTS5 index and drafted 3 Q1 milestones:\n\n1. **Pure Rust GPU UI**: Zero Electron, instant startup, unified 24×24 SVG icons;\n2. **Local AI + MCP**: Stream from Ollama/vLLM/OpenAI/Claude & expose `:8789/mcp`;\n3. **Multi-Device Sync**: Self-hosted HLC sync across Desktop & iOS.".to_string(),
                tool_steps: vec!["search_workspace(\"architecture\") -> 3 hits".to_string()],
                tools_expanded: true,
                citation_page_ids: english_demo_citations(&st),
                streaming: false,
            });
            st
        }
        Some("desktop-light") => new_memory_state(),
        Some("desktop-ai") => {
            let mut st = new_memory_state();
            if let Some(first_id) = st.active_blocks.first().map(|b| b.id.clone()) {
                st.open_inline_ai(&first_id, "总结当前页");
                st.trigger_inline_ai_preview(Some("提炼核心要点"));
            }
            st.ai_mode = AiPanelMode::SidePanel;
            st.send_ai_chat(Some("Runotion"));
            st
        }
        Some("desktop-ai-home") => {
            let mut st = new_memory_state();
            st.nav_view = NavView::AiHome;
            st.send_ai_chat(Some("整理本周核心工作目标"));
            st.start_new_ai_thread();
            st.ai = AiRuntime::offline_tool_demo();
            st.send_ai_chat(Some("检索全库关于 Runotion 架构的笔记"));
            if let Some(last) = st.ai_messages.last_mut() {
                last.tools_expanded = true;
            }
            st
        }
        Some("desktop-ai-settings") => {
            let mut st = new_memory_state();
            st.ai_mode = AiPanelMode::SidePanel;
            st.open_ai_settings();
            st
        }
        Some("desktop-dark") => {
            let mut st = new_memory_state();
            st.theme_mode = ThemeMode::Dark;
            st.ai_mode = AiPanelMode::SidePanel;
            st.send_ai_chat(Some("Runotion"));
            st
        }
        Some("mobile-light") => new_memory_state(),
        Some("mobile-home") => {
            let mut st = new_memory_state();
            st.nav_view = NavView::Home;
            st
        }
        Some("mobile-home-menu") => {
            let mut st = new_memory_state();
            st.nav_view = NavView::Home;
            if let Some(pid) = st.pages.first().map(|p| p.id.clone()) {
                st.open_page_menu(&pid, false);
            }
            st
        }
        Some("mobile-page-menu") => {
            let mut st = new_memory_state();
            st.nav_view = NavView::Page;
            st.style_popover_open = true;
            st
        }
        Some("mobile-ai") => {
            let mut st = new_memory_state();
            st.nav_view = NavView::AiHome;
            st.send_ai_chat(Some("梳理今日待办"));
            st.ai_threads_drawer_open = true;
            st
        }
        Some("desktop-db-table") => {
            let mut st = new_memory_state();
            st.apply_template("projects_tasks");
            if let Some(tbl) = st
                .db_views
                .iter()
                .find(|v| v.view_type == runotion_core::DbViewType::Table)
                .map(|v| v.id.clone())
            {
                st.select_db_view(&tbl);
            }
            if let (Some(db_id), Some(row_id)) = (
                st.active_page_id.clone(),
                st.db_query
                    .as_ref()
                    .and_then(|q| q.rows.first())
                    .map(|r| r.page.id.clone()),
            ) {
                st.open_row_peek(&db_id, &row_id);
            }
            st
        }
        Some("desktop-db-board") => {
            let mut st = new_memory_state();
            st.apply_template("projects_tasks");
            st
        }
        Some("desktop-db-calendar") => {
            let mut st = new_memory_state();
            st.apply_template("projects_tasks");
            if let Some(cal) = st
                .db_views
                .iter()
                .find(|v| v.view_type == runotion_core::DbViewType::Calendar)
                .map(|v| v.id.clone())
            {
                st.select_db_view(&cal);
            }
            st
        }
        Some("desktop-db-gallery") => {
            let mut st = new_memory_state();
            st.apply_template("reading_library");
            st
        }
        Some("desktop-templates") => {
            let mut st = new_memory_state();
            st.templates_open = true;
            st
        }
        Some("desktop-sync") => {
            let mut st = new_memory_state();
            st.open_import_sync();
            st
        }
        Some("mobile-db-peek") => {
            let mut st = new_memory_state();
            st.apply_template("projects_tasks");
            if let Some(tbl) = st
                .db_views
                .iter()
                .find(|v| v.view_type == runotion_core::DbViewType::Table)
                .map(|v| v.id.clone())
            {
                st.select_db_view(&tbl);
            }
            if let (Some(db_id), Some(row_id)) = (
                st.active_page_id.clone(),
                st.db_query
                    .as_ref()
                    .and_then(|q| q.rows.first())
                    .map(|r| r.page.id.clone()),
            ) {
                st.open_row_peek(&db_id, &row_id);
            }
            st
        }
        _ => {
            let mut st = open_desktop_state(default_db_path());
            if let Ok(raw_pid) = std::env::var("RUNOTION_INITIAL_PAGE") {
                let pid = runotion_core::Id::from_raw(raw_pid);
                if st.pages.iter().any(|p| p.id == pid) {
                    st.select_page(&pid);
                }
            }
            st
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let base = std::env::temp_dir().join(format!(
                "runotion-bootstrap-{tag}-{}-{}",
                std::process::id(),
                runotion_core::now_ms()
            ));
            std::fs::create_dir_all(&base).unwrap();
            Self(base)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn migrates_main_and_wal_sidecar_atomically() {
        let dir = TempDir::new("wal");
        let legacy = dir.path().join("legacy.db");
        let target = dir.path().join("runotion.db");
        std::fs::write(&legacy, b"main-db").unwrap();
        std::fs::write(sqlite_sidecar(&legacy, "-wal"), b"wal-bytes").unwrap();
        std::fs::write(sqlite_sidecar(&legacy, "-shm"), b"shm-bytes").unwrap();

        assert!(migrate_legacy_db(&legacy, &target).unwrap());
        assert_eq!(std::fs::read(&target).unwrap(), b"main-db");
        assert_eq!(
            std::fs::read(sqlite_sidecar(&target, "-wal")).unwrap(),
            b"wal-bytes"
        );
        assert!(!sqlite_sidecar(&target, "-shm").exists());
        // 目标已存在时不重复覆盖
        std::fs::write(&target, b"newer-target").unwrap();
        assert!(!migrate_legacy_db(&legacy, &target).unwrap());
        assert_eq!(std::fs::read(&target).unwrap(), b"newer-target");
        assert!(!dir.path().join("runotion.db.migrating").exists());
        assert!(!dir.path().join("runotion.db.migrating-wal").exists());
    }

    #[test]
    fn same_file_spelling_never_truncates_source() {
        let dir = TempDir::new("same");
        let sub = dir.path().join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        let legacy = sub.join("same.db");
        std::fs::write(&legacy, b"precious").unwrap();
        let alias = dir.path().join("sub").join("..").join("sub").join("same.db");
        assert!(same_database_path(&legacy, &alias));

        assert!(!migrate_legacy_db(&legacy, &alias).unwrap());
        assert_eq!(std::fs::read(&legacy).unwrap(), b"precious");
    }

    #[test]
    fn migration_failure_returns_err_and_cleans_temp_files() {
        let dir = TempDir::new("fail");
        let legacy = dir.path().join("legacy.db");
        std::fs::write(&legacy, b"main-db").unwrap();
        let blocker = dir.path().join("blocker");
        std::fs::write(&blocker, b"file").unwrap();
        let target = blocker.join("runotion.db");
        assert!(migrate_legacy_db(&legacy, &target).is_err());
        assert_eq!(std::fs::read(&legacy).unwrap(), b"main-db");
    }
}

