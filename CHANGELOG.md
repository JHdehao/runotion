# Changelog

All notable changes to Runotion will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- **Glass Midnight theme** and consolidated theme & trash controls inside Settings.
- **Editor & database enhancements**: TOC outline/block, Markdown & file paste split, board group switcher, calendar quick-add, database CSV export, single-page Markdown export/copy, and visual Version History rollback panel.
- **Expanded MCP tools**: added 4 database, backlinks, and Markdown tools on top of the local `:8789` MCP server.
- **Community & governance docs**: added `SECURITY.md`, `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, `CHANGELOG.md`, and GitHub issue/PR templates.

### Fixed
- Mobile UX: avoided forced autofocus loop on mobile search palette, cleared focus on dismiss, offset mobile AI composer above the floating bottom nav dock, and refined dock positioning near the home indicator.
- Editor & view stability: fixed column-list popovers & cycle handling, inline AI guards, mobile page tree, shortcut overlay guards, and secret input masking with trash confirmation.

### Security
- **Sync & core hardening**: enforced auth before body read, bounded headers/concurrency, redacted tokens, added sync tombstones & entity identity checks, filtered media downloads to the remote set, and hardened formula/export safety & two-phase undo journal.
- **Agent & keychain hardening**: reserved Anthropic output budget, fixed tool-call streaming & SSE event parsing, bounded SSE, isolated RAG prompts, hardened keychain fallback & migration concurrency, and rejected `NaN`/`inf`.
- **Packaging & scripts**: locked down APK keystore permissions, guarded IPA `OUT_DIR`, enforced release signing/arch checks, and hardened Android/iOS network security configs.

## [0.1.1] - 2026-12-27

### Added
- Full cross-platform prebuilt releases across **macOS** (arm64 / x86_64 `.dmg` & `.tar.gz`), **Linux** (x86_64 / arm64 `.deb` & `.tar.gz`), **Windows** (x64 `.zip`), **iOS** (`.ipa`), and **Android** (`.apk`).
- 36s 1080p60 launch film, bilingual product website on GitHub Pages (`https://jhdehao.github.io/runotion/`), and updated desktop/mobile screenshots.

## [0.1.0] - 2026-12-27

### Added
- Initial public **AGPL-3.0** release of Runotion: pure Rust / Rune GPU local-first workspace with SQLite WAL + FTS5 storage, structured databases (17 property types, 5 views), streaming BYOK / local LLM agent, built-in local MCP server (`:8789`), and self-hosted `runotion-syncd` incremental sync daemon.
