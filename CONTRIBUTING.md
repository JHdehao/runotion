# Contributing to Runotion

Thank you for your interest in contributing to Runotion!

## Prerequisites

- **Rust**: Edition 2024 (Rust 1.85+) via `rustup`
- **Linux desktop**: Wayland / X11 and Vulkan / OpenGL development libraries
- **Mobile builds** (optional): Xcode for iOS, Android SDK/NDK for Android

## Development Setup

```bash
git clone https://github.com/JHdehao/runotion.git
cd runotion
cargo run -p runotion-app --bin runotion-app
```

Workspace crates:
- `crates/runotion-core` — Domain models, SQLite WAL + FTS5 storage, formulas/rollups, Markdown/CSV import & export
- `crates/runotion-agent` — OpenAI-compatible & Anthropic SSE streaming clients, RAG retrieval, undoable tool execution
- `crates/runotion-sync` — Self-hosted HTTP incremental sync daemon (`runotion-syncd`) and client
- `crates/runotion-app` — Rune GPU UI shell (Desktop + Mobile), i18n (`zh-CN` / `en-US`), and local MCP server (`:8789`)

## Coding Standards

Runotion enforces strict workspace lints in `Cargo.toml`:
- `unsafe_code = "forbid"`
- `unused_must_use = "deny"`
- `clippy::unwrap_used = "deny"`, `clippy::expect_used = "deny"`, `clippy::panic = "deny"`, `clippy::todo = "deny"`, `clippy::unimplemented = "deny"`

All non-test code must handle errors explicitly instead of panicking. Keep UI changes aligned with both light and dark themes (and desktop + mobile layouts when applicable), and keep `en-US` / `zh-CN` strings in sync.

## Local Verification

Before opening a pull request, run:

```bash
cargo test --workspace
cargo clippy --workspace --all-targets
```

Or run the repository verification gate:

```bash
bash scripts/gate.sh
```

## Pull Request Process

1. Fork the repository and create a focused branch from `main`.
2. Keep commits concise and scoped to a single fix or feature.
3. Include screenshots or short clips for visual/UI changes (desktop and/or mobile).
4. Ensure all CI checks pass and describe what you verified.

## License

Runotion is licensed under **AGPL-3.0-only**. By submitting a contribution, you agree that your contribution will be licensed under the same license as the project. See [LICENSE](LICENSE).
