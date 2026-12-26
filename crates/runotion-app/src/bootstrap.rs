//! 应用数据目录解析、首启演示工作区种子与环境变量启动初始化

use crate::ai_bridge::AiRuntime;
use crate::state::{AiPanelMode, AppState, NavView};
use crate::theme::ThemeMode;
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

