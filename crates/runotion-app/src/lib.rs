//! Runotion 全端 Rune 客户端库（桌面与 iOS / Android 同源）

pub mod ai_bridge;
pub mod i18n;
#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub mod mcp_server;
pub mod state;
pub mod theme;
pub mod view;
pub mod viewport;

use crate::ai_bridge::AiRuntime;
use crate::state::{AiPanelMode, AppState, NavView};
use crate::theme::ThemeMode;
use rune::AppSpec;
use std::path::PathBuf;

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

pub fn default_db_path() -> PathBuf {
    if let Ok(custom) = std::env::var("RUNOTION_DB_PATH") {
        return PathBuf::from(custom);
    }
    let dir = resolve_standard_data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let target = dir.join("runotion.db");
    // 平滑迁移：旧版工作目录 data/runotion.db 存在且目标缺失时复制（保留旧文件）
    if !target.exists() {
        let legacy = std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("data")
            .join("runotion.db");
        if legacy.exists() && legacy != target {
            let _ = std::fs::copy(&legacy, &target);
        }
    }
    target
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

/// 根据 `RUNOTION_SCENE` 构建对应预设场景状态（供 `--snap` 多场景视觉自审）
pub fn initial_state_from_env() -> AppState {
    match std::env::var("RUNOTION_SCENE").ok().as_deref() {
        Some("en-desktop-light") => {
            let mut st = AppState::new_in_memory();
            seed_english_demo(&mut st);
            st
        }
        Some("en-desktop-dark") => {
            let mut st = AppState::new_in_memory();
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
                citation_page_ids: vec![
                    (st.pages[0].id.clone(), "Welcome to Runotion".to_string()),
                    (st.pages[1].id.clone(), "Product Roadmap & Goals".to_string()),
                ],
                streaming: false,
            });
            st.ai.route_label = "Local LLM".to_string();
            st
        }
        Some("en-mobile-home") => {
            let mut st = AppState::new_in_memory();
            seed_english_demo(&mut st);
            st.nav_view = NavView::Home;
            st
        }
        Some("en-mobile-page") => {
            let mut st = AppState::new_in_memory();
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

            let mut st = AppState::new_in_memory();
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
            let mut st = AppState::new_in_memory();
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

            let mut st = AppState::new_in_memory();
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

            let mut st = AppState::new_in_memory();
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
            let mut st = AppState::new_in_memory();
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
                citation_page_ids: vec![
                    (st.pages[0].id.clone(), "Welcome to Runotion".to_string()),
                    (st.pages[1].id.clone(), "Product Roadmap & Goals".to_string()),
                ],
                streaming: false,
            });
            st
        }
        Some("desktop-light") => AppState::new_in_memory(),
        Some("desktop-ai") => {
            let mut st = AppState::new_in_memory();
            if let Some(first_id) = st.active_blocks.first().map(|b| b.id.clone()) {
                st.open_inline_ai(&first_id, "总结当前页");
                st.trigger_inline_ai_preview(Some("提炼核心要点"));
            }
            st.ai_mode = AiPanelMode::SidePanel;
            st.send_ai_chat(Some("Runotion"));
            st
        }
        Some("desktop-ai-home") => {
            let mut st = AppState::new_in_memory();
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
            let mut st = AppState::new_in_memory();
            st.ai_mode = AiPanelMode::SidePanel;
            st.open_ai_settings();
            st
        }
        Some("desktop-dark") => {
            let mut st = AppState::new_in_memory();
            st.theme_mode = ThemeMode::Dark;
            st.ai_mode = AiPanelMode::SidePanel;
            st.send_ai_chat(Some("Runotion"));
            st
        }
        Some("mobile-light") => AppState::new_in_memory(),
        Some("mobile-home") => {
            let mut st = AppState::new_in_memory();
            st.nav_view = NavView::Home;
            st
        }
        Some("mobile-home-menu") => {
            let mut st = AppState::new_in_memory();
            st.nav_view = NavView::Home;
            if let Some(pid) = st.pages.first().map(|p| p.id.clone()) {
                st.open_page_menu(&pid, false);
            }
            st
        }
        Some("mobile-page-menu") => {
            let mut st = AppState::new_in_memory();
            st.nav_view = NavView::Page;
            st.style_popover_open = true;
            st
        }
        Some("mobile-ai") => {
            let mut st = AppState::new_in_memory();
            st.nav_view = NavView::AiHome;
            st.send_ai_chat(Some("梳理今日待办"));
            st.ai_threads_drawer_open = true;
            st
        }
        Some("desktop-db-table") => {
            let mut st = AppState::new_in_memory();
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
            let mut st = AppState::new_in_memory();
            st.apply_template("projects_tasks");
            st
        }
        Some("desktop-db-calendar") => {
            let mut st = AppState::new_in_memory();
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
            let mut st = AppState::new_in_memory();
            st.apply_template("reading_library");
            st
        }
        Some("desktop-templates") => {
            let mut st = AppState::new_in_memory();
            st.templates_open = true;
            st
        }
        Some("desktop-sync") => {
            let mut st = AppState::new_in_memory();
            st.open_import_sync();
            st
        }
        Some("mobile-db-peek") => {
            let mut st = AppState::new_in_memory();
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
            let mut st = AppState::open_file(default_db_path());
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

pub fn build_app_spec() -> AppSpec<AppState> {
    AppSpec::new(
        "Runotion",
        (1280.0, 860.0),
        initial_state_from_env,
        view::root_view,
    )
}

#[cfg(target_os = "android")]
pub fn start_android() {
    let app = rune::App::new(build_app_spec());
    let handle = app.handle();
    app.init(move || {
        let mut st = initial_state_from_env();
        st.ai.attach_handle(handle.clone());
        st
    })
    .run();
}

#[cfg(target_os = "android")]
rune::android_main!(start_android);

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};
    use runotion_agent::{ProviderKind, StreamDelta};
    use runotion_core::Store;

    #[test]
    fn headless_desktop_and_mobile_render_clean() {
        // 1. 桌面默认纸白主题渲染
        let st1 = AppState::new_in_memory();
        let mut rt = Runtime::new(st1, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);
        assert!(rt.find("sidebar-shell").is_some());
        assert!(rt.find("page-title-input").is_some());
        assert!(rt.find("ai-fab").is_some());
        assert!(rt.find("nav-settings").is_some());

        // 2. 打开 Inline AI 紫光 Diff 预览 + 右侧并排 AI 助手
        let mut st2 = AppState::new_in_memory();
        let first_bid = st2.active_blocks[0].id.clone();
        st2.open_inline_ai(&first_bid, "总结当前页");
        st2.trigger_inline_ai_preview(Some("提炼核心要点"));
        st2.ai_mode = AiPanelMode::SidePanel;
        st2.send_ai_chat(Some("Runotion"));
        let mut rt2 = Runtime::new(st2, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt2.frame(0.0);
        assert!(rt2.find("inline-ai-bar").is_some());
        assert!(rt2.find("ai-accept").is_some());
        assert!(rt2.find("ai-side-drawer").is_some());
        assert!(rt2.find("ai-new-thread").is_some());
        assert!(rt2.find("ai-settings-btn").is_some());

        // 3. 移动端 iPhone 视口（390x844 + safe_area）渲染：Notion iOS 原生主页 + 阅读态无双层工具条 + 键盘态自动避让
        let mut st3 = AppState::new_in_memory();
        st3.nav_view = NavView::Home;
        let mut mob = Runtime::new(st3, view::root_view, (390.0, 844.0), Env::new(false, 1.0));
        mob.set_safe_area([59.0, 0.0, 34.0, 0.0]);
        mob.frame(0.0);
        assert!(mob.find("mob-home-header").is_some());
        assert!(mob.find("mob-home-search").is_some());
        assert!(mob.find("mob-sec-private").is_some());
        assert!(mob.find("mobile-tab-bar").is_some());

        // 切入页面详情页：阅读态不显示 mobile-kb-bar（避免双层底栏）
        mob.update(|st, _| st.nav_view = NavView::Page);
        mob.frame(0.0);
        assert!(mob.find("mobile-tab-bar").is_some());
        assert!(mob.find("mobile-kb-bar").is_none());

        // 聚焦正文块进入编辑态：mobile-kb-bar 出现
        mob.update(|st, _| {
            if let Some(bid) = st.active_blocks.first().map(|b| b.id.clone())
                && let Some(e) = st.block_edits.get_mut(&bid)
            {
                e.focused = true;
            }
        });
        mob.frame(0.0);
        assert!(mob.find("mobile-kb-bar").is_some());
    }

    #[test]
    fn ai_threads_persist_switch_and_delete() {
        let mut st = AppState::new_in_memory();
        assert!(st.ai_threads.is_empty());

        // 第 1 段对话落库
        st.send_ai_chat(Some("第一段对话：总结项目架构"));
        let th1 = st.ai.thread_id.clone();
        assert_eq!(st.ai_threads.len(), 1);
        assert!(st.ai_threads[0].title.contains("第一段对话"));

        // 开新对话并发送第 2 段
        st.start_new_ai_thread();
        assert_ne!(st.ai.thread_id, th1);
        st.send_ai_chat(Some("第二段对话：拆解今日待办"));
        let th2 = st.ai.thread_id.clone();
        assert_eq!(st.ai_threads.len(), 2);

        // 切回第 1 段对话，历史消息与模型上下文应完整还原
        st.select_ai_thread(&th1);
        assert_eq!(st.ai.thread_id, th1);
        assert_eq!(st.ai_messages.len(), 2);
        assert_eq!(st.ai_messages[0].text, "第一段对话：总结项目架构");
        assert_eq!(st.ai.history.len(), 2);

        // 全屏 AI Home 渲染应包含会话侧栏与两个线程行
        st.nav_view = NavView::AiHome;
        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);
        assert!(rt.find("ai-threads-sidebar").is_some());
        assert!(rt.find(&format!("ai-th-{th1}")).is_some());
        assert!(rt.find(&format!("ai-th-{th2}")).is_some());

        // 删除活跃线程后自动重置为新会话且数据库仅剩 1 条，并验证 UI 刷新无旧行
        rt.update(|st, _tx| st.delete_ai_thread(&th1));
        assert_eq!(rt.state.ai_threads.len(), 1);
        assert_eq!(rt.state.ai_threads[0].id, th2);
        assert!(!rt.state.ai_thread_persisted);
        rt.frame(0.0);
        assert!(rt.find(&format!("ai-th-{th1}")).is_none());
        assert!(rt.find(&format!("ai-th-{th2}")).is_some());
    }

    #[test]
    fn ai_tool_trace_collapses_and_toggles_in_ui() {
        let mut st = AppState::new_in_memory();
        let pid = st.active_page_id.clone().unwrap();
        let args = serde_json::json!({
            "page_id": pid.as_str(),
            "blocks": [{"kind": "todo", "text": "验证工具折叠轨迹"}]
        })
        .to_string();
        st.ai = AiRuntime::from_scripted_rounds(vec![
            vec![
                StreamDelta::ToolCallStart {
                    index: 0,
                    id: "tc-1".into(),
                    name: "append_blocks".into(),
                },
                StreamDelta::ToolCallArgs {
                    index: 0,
                    delta: args,
                },
                StreamDelta::Finish {
                    reason: "tool_calls".into(),
                },
            ],
            vec![
                StreamDelta::Text("已为你追加待办项。".into()),
                StreamDelta::Finish {
                    reason: "stop".into(),
                },
            ],
        ]);
        st.ai_mode = AiPanelMode::SidePanel;
        st.send_ai_chat(Some("帮我加一条待办"));

        let msg_idx = st.ai_messages.len() - 1;
        assert_eq!(st.ai_messages[msg_idx].tool_steps.len(), 1);
        // 执行完成后默认折叠
        assert!(!st.ai_messages[msg_idx].tools_expanded);

        // 切换展开并在无头 UI 树中确认渲染正常
        st.toggle_ai_message_tools(msg_idx);
        assert!(st.ai_messages[msg_idx].tools_expanded);
        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);
        assert!(rt.find(&format!("ai-tools-toggle-{msg_idx}")).is_some());
    }

    #[test]
    fn ai_settings_validates_persists_and_hot_swaps() {
        let mut st = AppState::new_in_memory();
        st.open_ai_settings();
        assert!(st.ai_settings_open);

        // 切到 Anthropic 但未填 API Key：必须被校验拦住且不关闭弹窗
        st.apply_ai_preset("anthropic");
        st.ai_settings.api_key = rune::TextEdit::new("");
        st.save_ai_settings();
        assert!(st.ai_settings_open);
        assert!(st.ai_settings.error_msg.is_some());

        // 填入 Key 并关闭自主写库，保存生效并持久化到 app_prefs
        st.ai_settings.api_key = rune::TextEdit::new("sk-ant-test-key");
        st.ai_settings.allow_writes = false;
        st.save_ai_settings();
        assert!(!st.ai_settings_open);
        assert_eq!(st.ai.route.provider, ProviderKind::Anthropic);
        assert!(!st.ai.allow_writes);
        assert!(
            st.store
                .get_pref(crate::ai_bridge::PREF_AI_ROUTE)
                .unwrap()
                .is_some()
        );
        // 模拟重启后从同一 SQLite 恢复模型配置与写库开关（未设环境变量覆盖时）
        let restored = AiRuntime::from_store_and_env(st.store.as_ref());
        if std::env::var("RUNOTION_LLM_PROVIDER").is_err() {
            assert_eq!(restored.route.provider, ProviderKind::Anthropic);
            assert_eq!(restored.route.api_key.as_deref(), Some("sk-ant-test-key"));
        }
        assert!(!restored.allow_writes);

        // 弹窗渲染验收
        st.open_ai_settings();
        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);
        assert!(rt.find("ai-settings-modal").is_some());
        assert!(rt.find("ai-settings-save").is_some());
    }

    #[test]
    fn database_5_views_peek_and_ai_autofill() {
        let mut st = AppState::new_in_memory();
        st.apply_template("projects_tasks");
        let db_id = st.active_page_id.clone().unwrap();
        assert_eq!(st.db_views.len(), 5);

        // 依次验证 5 种视图渲染无误
        let view_ids: Vec<_> = st.db_views.iter().map(|v| (v.id.clone(), v.view_type)).collect();
        for (vid, vt) in view_ids {
            st.select_db_view(&vid);
            let mut rt = Runtime::new(
                AppState::new_in_memory(),
                view::root_view,
                (1280.0, 860.0),
                Env::new(false, 1.0),
            );
            rt.update(|s, _| {
                s.apply_template("projects_tasks");
                if let Some(target) = s.db_views.iter().find(|v| v.view_type == vt).map(|v| v.id.clone()) {
                    s.select_db_view(&target);
                }
            });
            rt.frame(0.0);
            let expected_key = match vt {
                runotion_core::DbViewType::Table => "db-table-view",
                runotion_core::DbViewType::Board => "db-board-view",
                runotion_core::DbViewType::Calendar => "db-calendar-view",
                runotion_core::DbViewType::List => "db-list-view",
                runotion_core::DbViewType::Gallery => "db-gallery-view",
            };
            assert!(rt.find(expected_key).is_some(), "missing {expected_key}");
        }

        // 触发 AI Autofill 填充空缺的「AI 行动建议」单元格
        let props = st.store.list_db_properties(&db_id).unwrap();
        let ai_prop = props.iter().find(|p| p.ai_autofill.is_some()).unwrap();
        let empty_row = st
            .store
            .list_db_rows(&db_id)
            .unwrap()
            .into_iter()
            .find(|r| {
                r.values
                    .get(&ai_prop.id)
                    .is_none_or(runotion_core::PropertyValue::is_empty)
            })
            .unwrap();
        st.open_row_peek(&db_id, &empty_row.page.id);
        st.trigger_ai_autofill_cell(&db_id, &empty_row.page.id, &ai_prop.id);

        let updated_row = st
            .store
            .list_db_rows(&db_id)
            .unwrap()
            .into_iter()
            .find(|r| r.page.id == empty_row.page.id)
            .unwrap();
        assert!(!updated_row.values.get(&ai_prop.id).unwrap().is_empty());

        // Side Peek 与 Mobile Bottom Sheet 渲染验收
        let mut rt = Runtime::new(st, view::root_view, (390.0, 844.0), Env::new(false, 1.0));
        rt.set_safe_area([59.0, 0.0, 34.0, 0.0]);
        rt.frame(0.0);
        assert!(rt.find("row-peek-panel").is_some());
    }

    #[test]
    fn templates_import_and_sync_ui_e2e() {
        let relay = std::sync::Arc::new(runotion_core::SqliteStore::open_in_memory("relay").unwrap());
        let server = runotion_sync::SyncServer::spawn(
            std::sync::Arc::clone(&relay),
            runotion_sync::SyncServerConfig {
                bind_addr: "127.0.0.1:0".into(),
                token: "tok-123".into(),
            },
        )
        .unwrap();

        let mut st = AppState::new_in_memory();
        // Markdown 导入
        st.import_md_edit = rune::TextEdit::new("# 端到端导入页\n\n- [ ] 检查同步");
        st.run_import_from_markdown();
        assert_eq!(st.active_page().unwrap().title, "端到端导入页");

        // 一键同步至中继服务
        st.open_import_sync();
        st.sync_endpoint_edit = rune::TextEdit::new(server.endpoint());
        st.sync_token_edit = rune::TextEdit::new("tok-123");
        st.run_sync_now();
        assert!(st.sync_status.as_deref().unwrap().contains("同步完成"));
        assert_eq!(st.sync_pending_count, 0);

        // 浮层渲染验收
        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);
        assert!(rt.find("import-sync-modal").is_some());
        rt.update(|s, _| {
            s.import_sync_open = false;
            s.templates_open = true;
        });
        rt.frame(0.0);
        assert!(rt.find("templates-modal").is_some());

        server.shutdown();
    }

    #[test]
    fn ai_input_focus_typing_markdown_and_sidebar_navigation() {
        use rune::{Key, KeyEvent, Mods};

        let type_str = |rt: &mut Runtime<AppState>, text: &str| {
            for ch in text.chars() {
                rt.key(KeyEvent {
                    key: Key::Text(ch.to_string()),
                    mods: Mods::default(),
                });
                rt.frame(1.0 / 60.0);
            }
        };

        // 1. 全屏 AI Home：点击输入框可聚焦输入、不与侧栏抽屉冲突
        let mut st = AppState::new_in_memory();
        st.nav_view = NavView::AiHome;
        st.ai_messages.push(crate::state::AiChatMessage {
            role: "assistant",
            text: "## 建议\n\n1. **在页面里添加\"重要\"标记**——插入 `callout`\n2. **收藏页面**".into(),
            tool_steps: Vec::new(),
            tools_expanded: false,
            citation_page_ids: Vec::new(),
            streaming: false,
        });
        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);

        // 验证 Markdown 渲染后界面不再出现裸 `**`
        let all_texts: Vec<String> = rt
            .elements()
            .into_iter()
            .filter_map(|e| e.text)
            .collect();
        assert!(
            all_texts.iter().any(|s| s.contains("在页面里添加\"重要\"标记")),
            "rendered markdown should contain bold text content"
        );
        assert!(
            all_texts.iter().all(|s| !s.contains("**")),
            "rendered markdown must not leak raw ** markers: {all_texts:?}"
        );

        // 点击 AI 输入框并输入文字
        rt.click("ai-chat-input");
        assert!(rt.state.ai_input.focused, "ai-chat-input must focus on click in AiHome");
        type_str(&mut rt, "测试输入");
        assert_eq!(rt.state.ai_input.text, "测试输入");

        // 2. 在 AI Home 收起主侧边栏后，必须能重新展开侧栏并能退回主界面
        rt.click("sb-collapse");
        assert!(!rt.state.sidebar_open);
        assert!(rt.find("ai-open-sb").is_some(), "ai-open-sb must appear when sidebar closed");
        assert!(rt.find("ai-back-main").is_some(), "ai-back-main must appear in AiHome");
        rt.click("ai-open-sb");
        assert!(rt.state.sidebar_open);
        rt.click("sb-collapse");
        assert!(!rt.state.sidebar_open);
        rt.click("ai-back-main");
        assert_eq!(rt.state.nav_view, NavView::Page);

        // 3. 浮窗模式与右侧并排面板模式：点击 AI 输入框同样可聚焦输入，且 Backspace 不被正文块截胡
        rt.update(|s, _| {
            s.sidebar_open = true;
            s.ai_input = rune::TextEdit::new("");
            s.ai_mode = AiPanelMode::Floating;
        });
        rt.frame(1.0 / 60.0);
        rt.click("ai-chat-input");
        assert!(rt.state.ai_input.focused, "ai-chat-input must focus in Floating mode");
        type_str(&mut rt, "ab");
        rt.key(KeyEvent {
            key: Key::Backspace,
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.ai_input.text, "a");

        rt.update(|s, _| {
            s.ai_input = rune::TextEdit::new("");
            s.ai_mode = AiPanelMode::SidePanel;
        });
        rt.frame(1.0 / 60.0);
        rt.click("ai-chat-input");
        assert!(rt.state.ai_input.focused, "ai-chat-input must focus in SidePanel mode");
        type_str(&mut rt, "ok");
        assert_eq!(rt.state.ai_input.text, "ok");

        // 4. 个人主页收起侧边栏后也能重新展开
        rt.update(|s, _| {
            s.nav_view = NavView::Home;
            s.sidebar_open = false;
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.find("home-open-sb").is_some());
        rt.click("home-open-sb");
        assert!(rt.state.sidebar_open);
    }

    #[test]
    fn compact_model_label_ai_threads_toggle_hover_handles_and_recent_sidebar() {
        use crate::ai_bridge::compact_model_name;
        use runotion_agent::ModelRoute;

        // 1. 模型名自动取重点，不溢出
        let r1 = ModelRoute {
            label: "Local LLM".into(),
            model: "qwen3-32b-a3b-ud-q4_k_xl".into(),
            ..Default::default()
        };
        assert_eq!(compact_model_name(&r1), "Qwen3-32B");

        let r2 = ModelRoute {
            label: "Claude".into(),
            model: "claude-sonnet-4-20250514".into(),
            ..Default::default()
        };
        assert_eq!(compact_model_name(&r2), "Claude-Sonnet-4");

        // 2. 侧边栏「最近」快捷入口与无 emoji 检查 + 块手柄默认隐藏悬停才现
        let mut st = AppState::new_in_memory();
        let p0 = st.pages[0].id.clone();
        let p1 = st.pages[1].id.clone();
        st.select_page(&p1);
        assert_eq!(st.recent_page_ids.first(), Some(&p1));
        assert!(st.recent_page_ids.contains(&p0));
        let first_bid = st.active_blocks[0].id.clone();

        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);

        // 最近区条目存在，且侧边栏不出现常见彩色 emoji
        assert!(rt.find(&format!("sb-rec-{p1}")).is_some());
        assert!(rt.find(&format!("sb-rec-{p0}")).is_some());
        let sb_texts: Vec<String> = rt
            .elements()
            .into_iter()
            .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("sb-") || k.starts_with("nav-")))
            .filter_map(|e| e.text)
            .collect();
        for emoji in ["👋", "🎯", "📚", "📄", "🗂", "🗑"] {
            assert!(
                sb_texts.iter().all(|t| !t.contains(emoji)),
                "sidebar menu must not contain emoji {emoji}"
            );
        }

        // 默认不悬停时，侧边栏行 `+` 与私人空间头 `+` 隐藏；悬停后显现
        assert!(rt.find(&format!("sb-add-{p1}")).is_none());
        assert!(rt.find("sb-add-root").is_none());
        let (sx, sy) = rt.find(&format!("sb-p-{p1}")).unwrap();
        rt.pointer_move(sx, sy);
        rt.frame(1.0 / 60.0);
        assert!(rt.find(&format!("sb-add-{p1}")).is_some());
        let (hx, hy) = rt.find("sb-private-head").unwrap();
        rt.pointer_move(hx, hy);
        rt.frame(1.0 / 60.0);
        assert!(rt.find("sb-add-root").is_some());
        assert!(rt.find("sb-add-db").is_some());

        // 默认不悬停时，块 `+` / `⋮⋮` 手柄隐藏；悬停块行后出现
        assert!(rt.find(&format!("blk-plus-{first_bid}")).is_none());
        assert!(rt.find(&format!("blk-grip-{first_bid}")).is_none());
        let (bx, by) = rt.find(&format!("blk-row-{first_bid}")).unwrap();
        rt.pointer_move(bx, by);
        rt.frame(1.0 / 60.0);
        assert!(rt.find(&format!("blk-plus-{first_bid}")).is_some());
        assert!(rt.find(&format!("blk-grip-{first_bid}")).is_some());

        // 3. 全屏 AI 下由右侧时钟按钮统一开关「近期对话」侧栏，且双侧栏全关时仍保留主侧栏展开入口
        rt.update(|s, _| {
            s.nav_view = NavView::AiHome;
            s.sidebar_open = false;
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.find("ai-threads-sidebar").is_some());
        assert!(rt.find("ai-threads-toggle").is_some());
        assert!(rt.find("ai-attach-file").is_some());
        rt.click("ai-threads-toggle");
        assert!(!rt.state.ai_threads_sidebar_open);
        assert!(rt.find("ai-threads-sidebar").is_none());
        assert!(rt.find("ai-open-sb").is_some());
        rt.click("ai-threads-toggle");
        assert!(rt.state.ai_threads_sidebar_open);
        assert!(rt.find("ai-threads-sidebar").is_some());

        // 4. 模型按钮弹出「模型与思考强度」选择器（不弹 API 设置），支持切换模型与调节思考强度
        rt.click("ai-route-pill");
        assert!(rt.state.ai_model_picker_open);
        assert!(!rt.state.ai_settings_open);
        assert!(rt.find("ai-model-picker-modal").is_some());
        rt.click("amp-ef-high");
        assert_eq!(
            rt.state.ai.route.reasoning_effort,
            runotion_agent::ReasoningEffort::High
        );
        rt.click("amp-m-openai-o3-mini");
        assert_eq!(rt.state.ai.route.model, "o3-mini");
        assert!(!rt.state.ai_model_picker_open);

        // 5. 侧边栏「最近」与「私人空间」悬停均有 `+` 与 `•••`，弹出页面完整操作菜单（副本/重命名/移动/离线/侧边预览）+ 自定义侧边栏
        rt.update(|s, _| {
            s.nav_view = NavView::Page;
            s.sidebar_open = true;
        });
        rt.settle_all();
        rt.frame(1.0 / 60.0);
        let (rx, ry) = rt.find(&format!("sb-rec-{p1}")).unwrap();
        rt.pointer_move(rx, ry);
        rt.frame(1.0 / 60.0);
        assert!(rt.find(&format!("sb-rec-add-{p1}")).is_some());
        assert!(rt.find(&format!("sb-rec-more-{p1}")).is_some());
        rt.click(&format!("sb-rec-more-{p1}"));
        assert!(rt.find("page-context-menu").is_some());
        assert!(rt.find("pm-fav").is_some());
        assert!(rt.find("pm-remove-recent").is_some());
        assert!(rt.find("pm-offline").is_some());
        assert!(rt.find("pm-duplicate").is_some());
        assert!(rt.find("pm-open-peek").is_some());
        rt.click("pm-offline");
        assert!(rt.state.offline_pinned_pages.contains(&p1));
        rt.click("pm-open-peek");
        assert!(rt.find("page-peek-panel").is_some());
        rt.click("page-peek-close");
        assert!(rt.find("page-peek-panel").is_none());

        // 统一「设置」弹窗中的侧边栏开关 + 添加自定义板块并收录当前页生效
        rt.click("nav-settings");
        assert!(rt.find("settings-hub-modal").is_some());
        rt.click("st-tab-sidebar");
        rt.click("sbc-recent");
        assert!(!rt.state.sidebar_prefs.show_recent);
        assert!(rt.find(&format!("sb-rec-{p1}")).is_none());
        rt.click("sbc-recent");
        assert!(rt.state.sidebar_prefs.show_recent);
        rt.update(|s, _| s.new_section_name = rune::TextEdit::new("常用工具"));
        rt.click("sbc-add-section-btn");
        assert_eq!(rt.state.sidebar_prefs.custom_sections.len(), 1);
        let sec_id = rt.state.sidebar_prefs.custom_sections[0].id.clone();
        rt.click(&format!("sbc-sec-toggle-cur-{sec_id}"));
        assert_eq!(rt.state.sidebar_prefs.custom_sections[0].page_ids.len(), 1);
        rt.click("settings-hub-close");

        // 6. 侧边栏点击另一标题自动新建标签页（不替换当前标签页），再点已打开标题直接切换回原标签页
        let tabs_before = rt.state.tabs.len();
        rt.click(&format!("sb-p-{p0}"));
        assert_eq!(rt.state.tabs.len(), tabs_before + 1);
        assert_eq!(rt.state.active_page_id.as_ref(), Some(&p0));
        // 再点已打开的 p1：不重复开新标签，直接切回 p1 标签
        rt.click(&format!("sb-p-{p1}"));
        assert_eq!(rt.state.tabs.len(), tabs_before + 1);
        assert_eq!(rt.state.active_page_id.as_ref(), Some(&p1));

        // 7. Notion 顶部直角线条多标签页多开、切换、关闭与前进/后退导航
        assert!(rt.find("workspace-tab-bar").is_some());
        let initial_tabs = rt.state.tabs.len();
        rt.click("tab-new-btn");
        assert_eq!(rt.state.tabs.len(), initial_tabs + 1);
        assert_eq!(rt.state.nav_view, NavView::Home);
        rt.click("tab-nav-back");
        assert_eq!(rt.state.active_page_id.as_ref(), Some(&p1));
        rt.click("tab-nav-fwd");
        assert_eq!(rt.state.nav_view, NavView::Home);
        let active_tid = rt.state.active_tab_id.clone().unwrap();
        rt.click(&format!("tab-close-{active_tid}"));
        assert_eq!(rt.state.tabs.len(), initial_tabs);

        // 8. 界面板块推拉调宽分隔条存在且响应拖动
        assert!(rt.find("resize-sidebar").is_some());
        let (rx, ry) = rt.find("resize-sidebar").unwrap();
        let old_w = rt.state.sidebar_width;
        rt.pointer_move(rx, ry);
        rt.pointer_down(rx, ry);
        rt.pointer_move(rx + 40.0, ry);
        rt.pointer_up(rx + 40.0, ry);
        rt.frame(1.0 / 60.0);
        assert!(
            (rt.state.sidebar_width - (old_w + 40.0)).abs() < 2.0,
            "sidebar should resize smoothly on drag: old={old_w}, new={}",
            rt.state.sidebar_width
        );
    }

    #[test]
    fn i18n_toggle_and_release_readiness() {
        use crate::i18n::Locale;
        use crate::state::{PREF_AUTO_SYNC, PREF_LOCALE};

        // 1. 默认语言中文 → 从统一设置切英文并持久化，且不在界面塞多余 toast 标识
        let dir = std::env::temp_dir().join(format!(
            "runotion-i18n-test-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let db = dir.join("runotion.db");
        let _ = std::fs::remove_file(&db);

        let st = AppState::open_file(&db);
        assert_eq!(st.locale, Locale::ZhCn);
        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);
        rt.click("nav-settings");
        assert!(rt.find("st-lang-en").is_some());
        rt.click("st-lang-en");
        assert_eq!(rt.state.locale, Locale::EnUs);
        assert!(rt.state.status_toast.is_none());
        rt.click("settings-hub-close");
        rt.frame(0.0);
        let texts: Vec<String> = rt.elements().into_iter().filter_map(|e| e.text).collect();
        for needle in ["Search", "Home", "Private", "Settings"] {
            assert!(
                texts.iter().any(|t| t.contains(needle)),
                "English UI should contain {needle}"
            );
        }
        assert_eq!(
            rt.state
                .store
                .get_pref(PREF_LOCALE)
                .unwrap()
                .as_deref(),
            Some("en-US")
        );
        rt.update(|s, _| s.toggle_auto_sync());
        assert!(rt.state.auto_sync_enabled);
        assert!(rt.state.status_toast.is_none());
        drop(rt);

        // 模拟重启重建状态：语言与自动同步偏好从 SQLite 恢复
        let reopened = AppState::open_file(&db);
        assert_eq!(reopened.locale, Locale::EnUs);
        assert!(reopened.auto_sync_enabled);
        let mut rt2 = Runtime::new(reopened, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt2.frame(0.0);
        rt2.click("nav-settings");
        rt2.click("st-lang-zh");
        assert_eq!(rt2.state.locale, Locale::ZhCn);
        assert_eq!(
            rt2.state
                .store
                .get_pref(PREF_LOCALE)
                .unwrap()
                .as_deref(),
            Some("zh-CN")
        );
        drop(rt2);

        // 2. 跨平台标准数据目录非空
        let std_dir = resolve_standard_data_dir();
        assert!(!std_dir.as_os_str().is_empty());

        // 3. 自动同步开关持久化 + 本地 JSON 备份导出
        let mut st2 = AppState::new_in_memory();
        assert!(!st2.auto_sync_enabled);
        st2.toggle_auto_sync();
        assert!(st2.auto_sync_enabled);
        assert_eq!(
            st2.store.get_pref(PREF_AUTO_SYNC).unwrap().as_deref(),
            Some("1")
        );
        let backup_path = st2.export_local_backup().unwrap();
        assert!(backup_path.exists());
        let raw = std::fs::read_to_string(&backup_path).unwrap();
        assert!(!raw.is_empty());
        let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert!(
            parsed
                .get("pages")
                .and_then(|p| p.as_array())
                .is_some_and(|arr| !arr.is_empty())
        );
        let _ = std::fs::remove_file(&backup_path);
        if let Some(parent) = backup_path.parent() {
            let _ = std::fs::remove_dir(parent);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sidebar_sections_collapse_and_expand_persist() {
        let mut st = AppState::new_in_memory();
        if st.favorites.is_empty() {
            let pid = st.active_page_id.clone().unwrap();
            st.toggle_favorite_page(&pid);
        }
        assert!(!st.favorites.is_empty());
        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);

        assert!(!rt.state.sidebar_prefs.recent_collapsed);
        assert!(!rt.state.sidebar_prefs.favorites_collapsed);
        assert!(!rt.state.sidebar_prefs.private_collapsed);

        // 桌面端平时隐藏折叠符号，全侧栏不出现实心 ▸/▾
        let texts_idle: Vec<String> = rt.elements().into_iter().filter_map(|e| e.text).collect();
        assert!(!texts_idle.iter().any(|t| t == "▸" || t == "▾" || t == ">" || t == "∨"));
        assert!(rt.find("sb-recent-chev-expanded").is_none());
        assert!(rt.find("sb-recent-chev-collapsed").is_none());

        // 悬停最近标题行后浮现矢量空心 ∨，点击折叠变为 >
        rt.update(|s, _| s.hovered_sidebar_row = Some("sb-recent-head".to_string()));
        rt.frame(0.0);
        assert!(rt.find("sb-recent-chev-expanded").is_some());

        // 点击「最近」「收藏」「私人空间」标题栏折叠
        rt.click("sb-recent-head");
        assert!(rt.state.sidebar_prefs.recent_collapsed);
        assert!(rt.find("sb-recent-chev-collapsed").is_some());
        rt.click("sb-fav-head");
        assert!(rt.state.sidebar_prefs.favorites_collapsed);
        rt.click("sb-private-head");
        assert!(rt.state.sidebar_prefs.private_collapsed);

        // 再次点击展开
        rt.click("sb-recent-head");
        assert!(!rt.state.sidebar_prefs.recent_collapsed);
        rt.click("sb-fav-head");
        assert!(!rt.state.sidebar_prefs.favorites_collapsed);
        rt.click("sb-private-head");
        assert!(!rt.state.sidebar_prefs.private_collapsed);
    }

    #[test]
    fn mobile_more_sheets_open_and_have_visible_rect() {
        let rect_of = |rt: &Runtime<AppState>, key: &str| {
            rt.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key))
                .map(|e| e.rect)
        };

        // 1) 手机首页点击列表行右侧 `•••`
        let mut st = AppState::new_in_memory();
        st.nav_view = NavView::Home;
        let first_pid = st.pages[0].id.clone();
        let mut rt = Runtime::new(st, view::root_view, (390.0, 844.0), Env::new(false, 1.0));
        rt.frame(0.0);

        let more_key = format!("mob-tree-more-{first_pid}");
        eprintln!("mob-tree-more rect: {:?}", rect_of(&rt, &more_key));
        rt.click(&more_key);
        rt.frame(0.0);
        eprintln!(
            "after click mob-tree-more: nav_view={:?} page_menu={} menu_rect={:?} backdrop_rect={:?}",
            rt.state.nav_view,
            rt.state.page_menu.is_some(),
            rect_of(&rt, "page-context-menu"),
            rect_of(&rt, "page-menu-backdrop"),
        );

        // 2) 手机详情页点击右上角 `•••`
        let mut st2 = AppState::new_in_memory();
        st2.nav_view = NavView::Page;
        let mut rt2 = Runtime::new(st2, view::root_view, (390.0, 844.0), Env::new(false, 1.0));
        rt2.frame(0.0);

        eprintln!("top-more rect: {:?}", rect_of(&rt2, "top-more"));
        rt2.click("top-more");
        rt2.frame(0.0);
        eprintln!(
            "after click top-more: style_popover_open={} popover_rect={:?} backdrop_rect={:?}",
            rt2.state.style_popover_open,
            rect_of(&rt2, "style-popover"),
            rect_of(&rt2, "style-sheet-backdrop"),
        );

        assert_eq!(rt.state.nav_view, NavView::Home);
        assert!(rt.state.page_menu.is_some());
        let pm_rect = rect_of(&rt, "page-context-menu").expect("page-context-menu visible");
        assert!(
            pm_rect[1] < 500.0 && pm_rect[3] > 300.0 && pm_rect[2] >= 380.0,
            "pm_rect={pm_rect:?}"
        );
        let pm_scroll = rect_of(&rt, "page-menu-scroll").expect("page-menu-scroll visible");
        assert!(pm_scroll[3] > 280.0, "pm_scroll={pm_scroll:?}");

        assert!(rt2.state.style_popover_open);
        let sp_rect = rect_of(&rt2, "style-popover").expect("style-popover visible");
        assert!(
            sp_rect[1] < 600.0 && sp_rect[3] > 240.0 && sp_rect[2] >= 380.0,
            "sp_rect={sp_rect:?}"
        );
    }

    #[test]
    fn ephemeral_blank_new_page_auto_discarded_when_unedited() {
        let st = AppState::new_in_memory();
        let orig_pages = st.pages.len();
        let orig_tabs = st.tabs.len();
        let orig_tab_id = st.active_tab_id.clone().unwrap();
        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);

        // 1) 点击新建页面但不写任何内容，切回原标签页 → 自动销毁空页与空标签页
        rt.click("sb-new-page");
        let blank_id = rt.state.active_page_id.clone().unwrap();
        assert_eq!(rt.state.ephemeral_blank_page_id.as_ref(), Some(&blank_id));
        assert_eq!(rt.state.tabs.len(), orig_tabs + 1);

        // 连续再点一次新建页面：直接复用当前空白草稿，不叠出第三个标签页
        rt.click("sb-new-page");
        assert_eq!(rt.state.tabs.len(), orig_tabs + 1);
        assert_eq!(rt.state.active_page_id.as_ref(), Some(&blank_id));

        // 什么都不写，切回原标签页 → 空标签页与空页面同时自动销毁，不占任何空间
        rt.click(&format!("tab-item-{orig_tab_id}"));
        assert_eq!(rt.state.tabs.len(), orig_tabs);
        assert_eq!(rt.state.pages.len(), orig_pages);
        assert!(rt.state.ephemeral_blank_page_id.is_none());
        assert!(!rt.state.pages.iter().any(|p| p.id == blank_id));

        // 2) 新建页面后写入内容再切走 → 正式保留为新标签页与正式页面
        rt.click("sb-new-page");
        let real_id = rt.state.active_page_id.clone().unwrap();
        rt.update(|s, _| {
            s.title_edit = rune::TextEdit::new("今天的工作计划");
            s.flush_edits_to_store();
        });
        assert!(rt.state.ephemeral_blank_page_id.is_none());
        rt.click(&format!("tab-item-{orig_tab_id}"));
        assert_eq!(rt.state.tabs.len(), orig_tabs + 1);
        assert_eq!(rt.state.pages.len(), orig_pages + 1);
        assert!(rt.state.pages.iter().any(|p| p.id == real_id));

        // 3) 移动端点击底部「新建」，没写字直接点返回主页 → 自动回收空页面，不留空条目
        let mut st_mob = AppState::new_in_memory();
        st_mob.nav_view = NavView::Home;
        let mob_orig_pages = st_mob.pages.len();
        let mut rt_mob = Runtime::new(st_mob, view::root_view, (390.0, 844.0), Env::new(false, 1.0));
        rt_mob.frame(0.0);
        rt_mob.click("mt-new");
        assert_eq!(rt_mob.state.nav_view, NavView::Page);
        assert!(rt_mob.state.ephemeral_blank_page_id.is_some());
        rt_mob.click("top-open-sb");
        assert_eq!(rt_mob.state.nav_view, NavView::Home);
        assert_eq!(rt_mob.state.pages.len(), mob_orig_pages);
        assert!(rt_mob.state.ephemeral_blank_page_id.is_none());
    }

    #[test]
    fn image_block_insert_decode_resize_caption_and_render() {
        use runotion_core::{BlockKind, Id};
        let mut st = AppState::new_in_memory();
        let first_id = st.active_blocks[0].id.clone();

        // 1) 通过 `/` 斜杠命令插入空图片块并验收占位卡渲染
        st.slash_menu = Some(crate::state::SlashMenuState {
            block_id: first_id.clone(),
            query: "image".into(),
            selected_idx: 0,
        });
        st.execute_slash_command("image");
        assert!(matches!(
            st.active_blocks.iter().find(|b| b.id == first_id).map(|b| &b.kind),
            Some(BlockKind::Image { url: None, .. })
        ));

        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);
        assert!(rt.find(&format!("img-empty-{first_id}")).is_some());
        assert!(rt.find(&format!("img-pick-{first_id}")).is_some());

        // 2) 生成真实 32x16 PNG 文件并绑定到图片块
        let tmp_png = std::env::temp_dir().join(format!("runotion-img-test-{}.png", Id::new()));
        let rgba = vec![80u8; 32 * 16 * 4];
        let png_bytes = rune::encode_png_rgba8(32, 16, &rgba).unwrap();
        std::fs::write(&tmp_png, png_bytes).unwrap();

        rt.update(|s, _| {
            s.set_block_image_from_path(&first_id, &tmp_png);
            s.set_block_image_width(&first_id, 75);
            if let Some(ed) = s.block_edits.get_mut(&first_id) {
                *ed = rune::TextEdit::new("测试图注");
            }
            s.flush_edits_to_store();
        });
        rt.frame(0.0);

        let img_block = rt
            .state
            .active_blocks
            .iter()
            .find(|b| b.id == first_id)
            .unwrap();
        let stored_rel = match &img_block.kind {
            BlockKind::Image {
                url: Some(rel),
                caption,
                width_pct,
                ..
            } => {
                assert_eq!(caption, "测试图注");
                assert_eq!(*width_pct, 75);
                rel.clone()
            }
            _ => String::new(),
        };
        assert!(!stored_rel.is_empty());
        assert!(rt.find(&format!("img-gpu-{first_id}")).is_some());
        assert!(rt.find(&format!("img-cap-{first_id}")).is_some());

        // 清理测试生成的临时 PNG 与复制进 media 的文件
        let _ = std::fs::remove_file(&tmp_png);
        let copied = crate::resolve_standard_data_dir().join(&stored_rel);
        let _ = std::fs::remove_file(copied);
    }

    #[test]
    fn drag_reorder_blocks_with_indicator_and_undo() {
        use runotion_core::{BlockKind, Id};
        let mut st = AppState::new_in_memory();
        st.create_new_page(None);
        let b1 = st.active_blocks[0].id.clone();
        st.insert_block_after(Some(&b1), BlockKind::Paragraph, "第二段");
        let b2 = st.active_blocks[1].id.clone();
        st.insert_block_after(Some(&b2), BlockKind::Paragraph, "第三段");
        let b3 = st.active_blocks[2].id.clone();

        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.update(|s, _| {
            s.begin_block_drag(&b3);
            s.update_block_drag_hover(&b1, runotion_core::editor_ops::DropPlacement::Before);
        });
        rt.frame(0.0);
        assert!(rt.find(&format!("blk-wrap-{b1}")).is_some());
        assert!(rt.find(&format!("blk-grip-{b3}")).is_some());

        // 放下：把 b3 拖到 b1 上方
        rt.update(|s, _| {
            assert!(s.reorder_block_by_drop(
                &b3,
                &b1,
                runotion_core::editor_ops::DropPlacement::Before,
            ));
        });
        let ids: Vec<Id> = rt
            .state
            .visible_flat_blocks()
            .into_iter()
            .map(|i| i.block_id)
            .collect();
        assert_eq!(ids, vec![b3.clone(), b1.clone(), b2.clone()]);

        // ⌘Z 单步原子撤销恢复原顺序
        rt.update(|s, _| {
            s.undo();
        });
        let restored_ids: Vec<Id> = rt
            .state
            .visible_flat_blocks()
            .into_iter()
            .map(|i| i.block_id)
            .collect();
        assert_eq!(restored_ids, vec![b1, b2, b3]);
    }

    #[test]
    fn markdown_workspace_folder_export_and_settings_buttons() {
        use runotion_core::Id;
        let mut st = AppState::new_in_memory();
        let tmp_parent = std::env::temp_dir().join(format!("runotion-md-exp-{}", Id::new()));
        std::fs::create_dir_all(&tmp_parent).unwrap();

        let report = st.export_markdown_folder(Some(&tmp_parent)).unwrap();
        assert!(report.pages_exported >= 1);
        assert!(report.output_dir.join("INDEX.md").is_file());
        let _ = std::fs::remove_dir_all(&tmp_parent);

        // 验证设置中心「同步与备份」与「AI 引擎」面板均渲染新控件
        st.open_settings(crate::state::SettingsTab::Sync);
        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);
        assert!(rt.find("sync-export-markdown").is_some());

        rt.update(|s, _| s.open_settings(crate::state::SettingsTab::Ai));
        rt.frame(0.0);
        assert!(rt.find("ai-keychain-status").is_some());
    }

    #[test]
    fn sidebar_page_drag_wikilinks_backlinks_and_rich_blocks() {
        use crate::state::drag_reorder::PageDropZone;
        use runotion_core::BlockKind;

        let mut st = AppState::new_in_memory();
        // 1) 创建两个新页面，测试侧边栏拖拽嵌套与防环
        st.create_new_page(None);
        let p_alpha = st.active_page_id.clone().unwrap();
        st.title_edit = rune::TextEdit::new("Alpha 规范");
        st.flush_edits_to_store();

        st.create_new_page(None);
        let p_beta = st.active_page_id.clone().unwrap();
        st.title_edit = rune::TextEdit::new("Beta 实现");
        st.flush_edits_to_store();

        // 把 Beta 拖入 Alpha 成为子页面
        assert!(st.reorder_or_nest_page(&p_beta, &p_alpha, PageDropZone::Inside));
        assert_eq!(
            st.pages.iter().find(|p| p.id == p_beta).unwrap().parent_id.as_ref(),
            Some(&p_alpha)
        );
        // 禁止把父页面 Alpha 拖进其子页面 Beta（防循环）
        assert!(!st.reorder_or_nest_page(&p_alpha, &p_beta, PageDropZone::Inside));

        // 2) 在 Beta 中输入 `[[Alpha` 触发双向链接候选，插入 `[[Alpha 规范]]`
        st.select_page(&p_beta);
        let b0 = st.active_blocks[0].id.clone();
        if let Some(ed) = st.block_edits.get_mut(&b0) {
            *ed = rune::TextEdit::new("详见 [[Alpha");
        }
        st.flush_edits_to_store();
        assert!(st.wikilink_menu.is_some());
        assert!(st.filtered_wikilink_candidates().iter().any(|p| p.id == p_alpha));
        st.insert_wikilink_to_page(&p_alpha);
        assert!(st.wikilink_menu.is_none());
        assert!(st.active_blocks[0].content.plain_text().contains("[[Alpha 规范]]"));

        // 切到 Alpha 页：反向链接面板必须自动检出 Beta 实现
        st.select_page(&p_alpha);
        assert!(st.active_backlinks.iter().any(|h| h.source_page_id == p_beta));

        // 3) 插入 SimpleTable / Math / Mermaid 并渲染验收
        let ab0 = st.active_blocks[0].id.clone();
        st.slash_menu = Some(crate::state::SlashMenuState {
            block_id: ab0.clone(),
            query: "table".into(),
            selected_idx: 0,
        });
        st.execute_slash_command("table");
        st.table_add_row(&ab0);
        st.table_add_col(&ab0);
        assert!(matches!(
            st.active_blocks.iter().find(|b| b.id == ab0).map(|b| &b.kind),
            Some(BlockKind::SimpleTable { rows, .. }) if rows.len() == 4 && rows[0].len() == 4
        ));

        st.insert_block_after(
            Some(&ab0),
            BlockKind::Math {
                expression: "E = mc^2".into(),
            },
            "E = mc^2",
        );
        let math_id = st.active_blocks.last().unwrap().id.clone();
        st.insert_block_after(
            Some(&math_id),
            BlockKind::Mermaid {
                source: "flowchart TD\n  A --> B".into(),
            },
            "flowchart TD\n  A --> B",
        );
        let mermaid_id = st.active_blocks.last().unwrap().id.clone();

        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);
        assert!(rt.find("page-backlinks-panel").is_some());
        assert!(rt.find(&format!("tbl-blk-{ab0}")).is_some());
        assert!(rt.find(&format!("math-blk-{math_id}")).is_some());
        assert!(rt.find(&format!("mermaid-blk-{mermaid_id}")).is_some());
    }

    #[test]
    fn database_board_drag_filter_sort_persistence_and_col_type_cycle() {
        use runotion_core::{DbViewType, PropertyType, PropertyValue};

        let mut st = AppState::new_in_memory();
        st.apply_template("projects_tasks");
        let db_id = st.active_page_id.clone().unwrap();

        // 1) 筛选与排序持久化：切换筛选与排序后切走页面再切回，状态自动恢复
        st.cycle_db_filter();
        st.toggle_db_sort();
        let saved_filter = st.db_filter_status.clone();
        let saved_sort = st.db_sort_asc;
        assert!(saved_filter.is_some());
        assert_eq!(saved_sort, Some(true));

        let other_page = st
            .pages
            .iter()
            .find(|p| p.id != db_id)
            .unwrap()
            .id
            .clone();
        st.select_page(&other_page);
        st.select_page(&db_id);
        assert_eq!(st.db_filter_status, saved_filter);
        assert_eq!(st.db_sort_asc, saved_sort);

        // 清除筛选后测试看板卡片跨列拖拽改状态
        st.db_filter_status = None;
        st.persist_active_db_view_config();
        let board_vid = st
            .db_views
            .iter()
            .find(|v| v.view_type == DbViewType::Board)
            .unwrap()
            .id
            .clone();
        st.select_db_view(&board_vid);
        let row_id = st.db_query.as_ref().unwrap().rows[0].page.id.clone();
        assert!(st.move_db_card_to_group(&db_id, &row_id, "已完成"));
        let status_prop_id = st
            .db_query
            .as_ref()
            .unwrap()
            .properties
            .iter()
            .find(|p| matches!(p.prop_type, PropertyType::Status | PropertyType::Select))
            .unwrap()
            .id
            .clone();
        let updated_val = st
            .db_query
            .as_ref()
            .unwrap()
            .rows
            .iter()
            .find(|r| r.page.id == row_id)
            .and_then(|r| r.values.get(&status_prop_id));
        assert!(matches!(
            updated_val,
            Some(PropertyValue::Status { value } | PropertyValue::Select { value }) if value == "已完成"
        ));

        // 2) 表头列类型循环切换持久化
        let table_vid = st
            .db_views
            .iter()
            .find(|v| v.view_type == DbViewType::Table)
            .unwrap()
            .id
            .clone();
        st.select_db_view(&table_vid);
        let non_title_prop = st
            .db_query
            .as_ref()
            .unwrap()
            .properties
            .iter()
            .find(|p| p.prop_type != PropertyType::Title)
            .unwrap()
            .clone();
        st.cycle_db_property_type(&db_id, &non_title_prop.id);
        let after_prop = st
            .db_query
            .as_ref()
            .unwrap()
            .properties
            .iter()
            .find(|p| p.id == non_title_prop.id)
            .unwrap();
        assert_ne!(after_prop.prop_type, non_title_prop.prop_type);

        let mut rt = Runtime::new(st, view::root_view, (1280.0, 860.0), Env::new(false, 1.0));
        rt.frame(0.0);
        assert!(rt.find(&format!("db-col-type-{}", non_title_prop.id)).is_some());
    }
}
