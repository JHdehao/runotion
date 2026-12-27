#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod core_export_tests {
    use super::super::{
        allocate_unique_stem, export_workspace_markdown, render_page_markdown, sanitize_filename,
    };
    use crate::error::CoreError;
    use crate::id::Id;
    use crate::import::import_path;
    use crate::model::{BlockKind, PageKind, PageStyle, RichText};
    use crate::repo::{CreatePageInput, SqliteStore, Store};
    use std::collections::HashSet;

    fn page_input(parent: Option<Id>, title: &str) -> CreatePageInput {
        CreatePageInput {
            parent_id: parent,
            kind: PageKind::Page,
            title: title.to_string(),
            icon: None,
            cover: None,
            style: PageStyle::default(),
            after_id: None,
        }
    }

    #[test]
    fn sanitize_filename_handles_special_chars() {
        assert_eq!(sanitize_filename("  产品/规划: Q1? "), "产品_规划_ Q1_");
        assert_eq!(sanitize_filename("..."), "Untitled");
        assert_eq!(sanitize_filename(""), "Untitled");
    }

    #[test]
    fn export_workspace_markdown_tree_assets_and_databases() {
        let store = SqliteStore::open_in_memory("exp-test").unwrap();
        let tmp_root = std::env::temp_dir().join(format!("runotion-exp-test-{}", Id::new()));
        let media_dir = tmp_root.join("media");
        let out_dir = tmp_root.join("exported");
        std::fs::create_dir_all(&media_dir).unwrap();

        // 写入一个虚拟本地图片资产
        let sample_img = media_dir.join("arch.png");
        std::fs::write(&sample_img, b"PNG-MOCK-BYTES").unwrap();

        let root_page = store
            .create_page(page_input(None, "项目总览"))
            .unwrap();
        let b1 = store
            .create_block(
                &root_page.id,
                None,
                None,
                BlockKind::Heading { level: 2 },
                RichText::from_plain("里程碑"),
            )
            .unwrap();
        let b2 = store
            .create_block(
                &root_page.id,
                None,
                Some(&b1.id),
                BlockKind::Todo { checked: true },
                RichText::from_plain("完成全库导出"),
            )
            .unwrap();
        let tog = store
            .create_block(
                &root_page.id,
                None,
                Some(&b2.id),
                BlockKind::Toggle { collapsed: true },
                RichText::from_plain("隐藏备注"),
            )
            .unwrap();
        let _child_b = store
            .create_block(
                &root_page.id,
                Some(tog.id.clone()),
                None,
                BlockKind::Paragraph,
                RichText::from_plain("折叠块内正文绝不丢失"),
            )
            .unwrap();
        let _img_b = store
            .create_block(
                &root_page.id,
                None,
                Some(&tog.id),
                BlockKind::Image {
                    file_id: None,
                    url: Some("media/arch.png".into()),
                    caption: "架构图".into(),
                    width_pct: 100,
                },
                RichText::empty(),
            )
            .unwrap();

        // 子页面 + 数据库
        let child_page = store
            .create_page(page_input(Some(root_page.id.clone()), "设计细节"))
            .unwrap();
        let _ = store
            .create_block(
                &child_page.id,
                None,
                None,
                BlockKind::Code {
                    language: "rust".into(),
                },
                RichText::from_plain("fn run() {}"),
            )
            .unwrap();
        let _db = store
            .create_default_database(None, "任务台账".into(), Some("🗂️".into()))
            .unwrap();

        let report = export_workspace_markdown(&store, &out_dir, Some(&tmp_root)).unwrap();
        assert_eq!(report.pages_exported, 2);
        assert_eq!(report.databases_exported, 1);
        assert_eq!(report.assets_copied, 1);

        let root_md = std::fs::read_to_string(out_dir.join("项目总览.md")).unwrap();
        assert!(root_md.contains("## 里程碑"));
        assert!(root_md.contains("- [x] 完成全库导出"));
        assert!(root_md.contains("折叠块内正文绝不丢失"));
        assert!(root_md.contains("![架构图](assets/arch.png)"));
        assert!(out_dir.join("assets/arch.png").is_file());
        assert!(out_dir.join("项目总览/设计细节.md").is_file());
        assert!(out_dir.join("任务台账.md").is_file());
        assert!(out_dir.join("任务台账.csv").is_file());
        assert!(out_dir.join("INDEX.md").is_file());

        // 回环验证：导出的文件夹可以直接通过 import_path 导回另一个空库
        let store2 = SqliteStore::open_in_memory("reimp-test").unwrap();
        let imp = import_path(&store2, &out_dir, None).unwrap();
        assert!(imp.pages_created >= 3);
        assert_eq!(imp.databases_created, 1);

        let _ = std::fs::remove_dir_all(&tmp_root);
    }

    #[test]
    fn subpage_links_resolve_exported_paths_and_reserved_names_are_kept() {
        let store = SqliteStore::open_in_memory("export-fix").unwrap();
        let index_page = store.create_page(page_input(None, "INDEX")).unwrap();
        store
            .create_block(
                &index_page.id,
                None,
                None,
                BlockKind::Paragraph,
                RichText::from_plain("INDEX 页面正文"),
            )
            .unwrap();
        let assets_page = store.create_page(page_input(None, "assets")).unwrap();
        let _ = store.create_page(page_input(Some(assets_page.id.clone()), "笔记"));

        let parent = store.create_page(page_input(None, "父页面")).unwrap();
        let child = store.create_page(page_input(Some(parent.id.clone()), "设计")).unwrap();
        let root_dup = store.create_page(page_input(None, "设计")).unwrap();
        store
            .create_block(
                &parent.id,
                None,
                None,
                BlockKind::SubPage {
                    target_page_id: child.id.clone(),
                },
                RichText::empty(),
            )
            .unwrap();
        store
            .create_block(
                &parent.id,
                None,
                None,
                BlockKind::SubPage {
                    target_page_id: root_dup.id.clone(),
                },
                RichText::empty(),
            )
            .unwrap();

        let out = std::env::temp_dir().join(format!("runotion-exp-fix-{}", Id::new()));
        let report = export_workspace_markdown(&store, &out, None).unwrap();
        assert_eq!(report.pages_exported, 6);

        // 根目录 INDEX.md 仍是索引，同名页面让位为 INDEX-2.md
        let index_md = std::fs::read_to_string(out.join("INDEX.md")).unwrap();
        assert!(index_md.starts_with("# Runotion Workspace Export"));
        let index_page_md = std::fs::read_to_string(out.join("INDEX-2.md")).unwrap();
        assert!(index_page_md.contains("INDEX 页面正文"));

        // 根页面名为 assets 时不能占用复制资源目录 assets/
        assert!(out.join("assets-2/笔记.md").is_file());
        assert!(!out.join("assets").exists());

        // SubPage 链接指向真实导出路径（子页在 父页面/ 子目录下），且同名页面去重后可区分
        let parent_md = std::fs::read_to_string(out.join("父页面.md")).unwrap();
        assert!(parent_md.contains("[设计](父页面/设计.md)"));
        assert!(parent_md.contains("[设计](设计.md)"));
        assert!(out.join("父页面/设计.md").is_file());
        assert!(out.join("设计.md").is_file());

        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn export_rejects_assets_outside_source_root_and_absolute_paths() {
        let store = SqliteStore::open_in_memory("export-sec").unwrap();
        let root = std::env::temp_dir().join(format!("runotion-exp-sec-{}", Id::new()));
        let media_dir = root.join("media");
        let out_dir = root.join("out");
        std::fs::create_dir_all(&media_dir).unwrap();
        let secret = root.join("secret.txt");
        std::fs::write(&secret, b"TOP-SECRET").unwrap();
        let inside = media_dir.join("ok.png");
        std::fs::write(&inside, b"PNG").unwrap();

        let page = store.create_page(page_input(None, "安全测试")).unwrap();
        store
            .create_block(
                &page.id,
                None,
                None,
                BlockKind::Image {
                    file_id: None,
                    url: Some("../secret.txt".into()),
                    caption: "穿越".into(),
                    width_pct: 100,
                },
                RichText::empty(),
            )
            .unwrap();
        store
            .create_block(
                &page.id,
                None,
                None,
                BlockKind::File {
                    file_id: None,
                    name: "abs".into(),
                },
                RichText::from_plain(secret.to_string_lossy().to_string()),
            )
            .unwrap();
        store
            .create_block(
                &page.id,
                None,
                None,
                BlockKind::Image {
                    file_id: None,
                    url: Some(secret.to_string_lossy().to_string()),
                    caption: "绝对路径".into(),
                    width_pct: 100,
                },
                RichText::empty(),
            )
            .unwrap();
        store
            .create_block(
                &page.id,
                None,
                None,
                BlockKind::Image {
                    file_id: None,
                    url: Some("ok.png".into()),
                    caption: "合法".into(),
                    width_pct: 100,
                },
                RichText::empty(),
            )
            .unwrap();

        let report = export_workspace_markdown(&store, &out_dir, Some(&media_dir)).unwrap();
        assert_eq!(report.assets_copied, 1);
        assert!(out_dir.join("assets/ok.png").is_file());
        assert!(!out_dir.join("assets/secret.txt").exists());
        assert!(!out_dir.join("assets/secret.bin").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn render_page_markdown_keeps_raw_urls_without_touching_filesystem() {
        let store = SqliteStore::open_in_memory("render-md").unwrap();
        let page = store.create_page(page_input(None, "渲染")).unwrap();
        store
            .create_block(
                &page.id,
                None,
                None,
                BlockKind::Image {
                    file_id: None,
                    url: Some("media/pic.png".into()),
                    caption: "图".into(),
                    width_pct: 100,
                },
                RichText::empty(),
            )
            .unwrap();
        let md = render_page_markdown(&store, &page).unwrap();
        assert!(md.contains("![图](media/pic.png)"));
        assert!(!md.contains("assets/"));
    }

    #[test]
    fn unicode_filename_collision_key_dedupes_case_and_normalization_variants() {
        let mut used = HashSet::new();
        let a = allocate_unique_stem(&mut used, "Ä");
        let b = allocate_unique_stem(&mut used, "A\u{308}");
        let c = allocate_unique_stem(&mut used, "ä");
        assert_eq!(a, "Ä");
        assert_eq!(b, "A\u{308}-2");
        assert_eq!(c, "ä-3");
    }

    #[test]
    fn asset_copy_failure_is_reported_as_error() {
        let store = SqliteStore::open_in_memory("export-err").unwrap();
        let root = std::env::temp_dir().join(format!("runotion-exp-err-{}", Id::new()));
        let media_dir = root.join("media");
        let out_dir = root.join("out");
        std::fs::create_dir_all(&media_dir).unwrap();
        std::fs::create_dir_all(&out_dir).unwrap();
        std::fs::write(media_dir.join("pic.png"), b"PNG").unwrap();
        // 用同名普通文件占住 assets 目录，使 create_dir_all 失败
        std::fs::write(out_dir.join("assets"), b"block").unwrap();

        let page = store.create_page(page_input(None, "错误")).unwrap();
        store
            .create_block(
                &page.id,
                None,
                None,
                BlockKind::Image {
                    file_id: None,
                    url: Some("pic.png".into()),
                    caption: "图".into(),
                    width_pct: 100,
                },
                RichText::empty(),
            )
            .unwrap();
        let err = export_workspace_markdown(&store, &out_dir, Some(&media_dir)).unwrap_err();
        assert!(matches!(err, CoreError::InvalidInput(_)));
        let _ = std::fs::remove_dir_all(&root);
    }
}
