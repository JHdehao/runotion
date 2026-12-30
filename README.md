<div align="center">
  <img src="crates/runotion-app/assets/AppIcon-1024.png" width="88" height="88" alt="Runotion icon" />
  <h1>Runotion</h1>
  <p><strong>A local-first, AI-native, Notion-style personal knowledge workspace written in pure Rust.</strong></p>
  <p>
    <a href="https://jhdehao.github.io/runotion/"><strong>Product Website</strong></a> · <a href="README.md">English</a> · <a href="README.zh-CN.md">简体中文</a>
  </p>
  <p>
    <img src="https://img.shields.io/badge/Rust-2024%20Edition-orange?logo=rust" alt="Rust 2024" />
    <img src="https://img.shields.io/badge/License-AGPL--3.0-blue" alt="AGPL-3.0 License" />
    <img src="https://img.shields.io/badge/Local--First-SQLite%20WAL%20%2B%20FTS5-green" alt="SQLite WAL + FTS5" />
    <img src="https://img.shields.io/badge/MCP-JSON--RPC%202.0-black" alt="MCP Ready" />
  </p>
</div>

---

Runotion is a fast, zero-Electron personal workspace built with Rust and the GPU-accelerated [Rune](https://github.com/anomalyco/rune) UI engine. All pages, blocks, databases, and AI conversations live locally in a single SQLite file with full-text search, optional self-hosted incremental sync, a built-in MCP server, and BYOK / local LLM integration.

## Launch Film

https://github.com/user-attachments/assets/277a5590-5dc3-4993-8fd9-7f13624c27c3

<sub>36s Director's Cut · 1080p60 with soundtrack · <a href="https://jhdehao.github.io/runotion/">Watch with 7-chapter timeline on Website</a> · <a href="https://github.com/JHdehao/runotion/releases/download/v0.1.1/runotion-launch-1080p.mp4">Direct MP4 download (11 MB)</a></sub>

## Screenshots

### Desktop (Dark + Embedded AI Drawer & Light)

| Dark Workspace + Embedded AI | Light Workspace |
| :---: | :---: |
| ![Desktop Dark](docs/screenshots/en/desktop-dark-ai.png) | ![Desktop Light](docs/screenshots/en/desktop-light.png) |

### Database Editor & Codebase Docs

| Structured Database (Table + Side Peek Editor) | Codebase & Architecture Docs (Dark) |
| :---: | :---: |
| ![Database Editor](docs/screenshots/en/desktop-db-table.png) | ![Codebase Docs](docs/screenshots/en/desktop-code.png) |

### Mobile (iOS & Android Native — Light & Dark Skins)

| Workspace Home | Page Reader | Database (Dark) | Codebase Docs (Dark) |
| :---: | :---: | :---: | :---: |
| <img src="docs/screenshots/en/mobile-home.png" width="210" alt="Mobile Home" /> | <img src="docs/screenshots/en/mobile-page.png" width="210" alt="Mobile Page" /> | <img src="docs/screenshots/en/mobile-dark-db.png" width="210" alt="Mobile Dark Database" /> | <img src="docs/screenshots/en/mobile-dark-code.png" width="210" alt="Mobile Dark Codebase" /> |

## Features

- **Pure Rust & GPU-Rendered**: No Electron, no browser runtime, no OpenSSL dependency (`ureq` + `rustls`), `unsafe_code = "forbid"`, and strict zero-`unwrap` clippy lints across all non-test code.
- **Notion-Grade Workspace UI**:
  - Multi-tab workspace bar with history back/forward and resizable panes.
  - Full block editor with `/` slash menu, inline Markdown shortcuts (`#`, `-`, `[]`, `>`, ```` ``` ````), inline rich-text toolbar & shortcuts (`⌘B`/`⌘I`/`⌘E`/`⌘⇧S`), `[[` wikilinks & page backlinks, drag-to-reorder blocks & sidebar page tree, image & file attachment blocks, SimpleTable / Math / Mermaid / 2-column layouts, custom cover images, single-page & full-workspace Markdown export, and a visual **Version History & Rollback** panel.
  - Ephemeral blank draft auto-cleanup: accidentally clicking "New Page" without typing won't clutter your tabs or sidebar.
  - Unified 24×24 vector SVG iconography across desktop and mobile, Paper Light & Deep Charcoal Dark themes, plus English & Simplified Chinese UI.
- **Structured Databases**: 17 property types and 5 views (Table, Board, Gallery, List, Calendar), multi-view creation/deletion, drag-and-drop Kanban cards, persistent filtering & arbitrary column sorting, Side/Center/Bottom-Sheet Peek, and AI Autofill.
- **Native Streaming AI Agent (BYOK & Local LLMs)**:
  - Works with any OpenAI-compatible endpoint (**Ollama**, **LM Studio**, **vLLM**, **llama.cpp**, **OpenAI**, **DeepSeek**) and **Anthropic Claude** (`Messages` API), with API keys secured in the OS keychain (macOS Keychain / Linux Secret Service / Windows DPAPI).
  - Three modes: Floating Window, Embedded Right Sidebar, and Full-Screen AI Home with persistent threads, one-click insert/copy actions on AI replies, and reasoning effort control.
  - FTS5 + hybrid retrieval with inline citations, Inline AI diff preview, and **agentic page editing wrapped in a single `⌘Z` / `Ctrl+Z` undoable transaction**.
- **Built-in Local MCP Server**: Exposes 12 JSON-RPC 2.0 tools on `http://127.0.0.1:8789/mcp` (search, read, create, update, database queries/row upserts, backlinks, and Markdown export) so external AI coding agents (Claude Code, Cursor, etc.) can work directly with your local Runotion workspace.
- **Self-Hosted Multi-Device Sync**: Lightweight `runotion-syncd` daemon with HLC conflict resolution and incremental media asset sync over LAN or Tailscale.
- **All 5 Native Platforms**: Prebuilt binaries for **macOS, Linux, Windows, iOS, and Android** from one Rust codebase — featuring a responsive three-pane desktop shell and a native mobile **Floating Dual-Island Glass Dock** with Paper Light & Deep Charcoal Dark skins (including mobile databases & codebase docs).

## Workspace Architecture

| Crate | Responsibility |
| :--- | :--- |
| `crates/runotion-core` | Domain models (`Page`, `Block`, `Database`), SQLite WAL + FTS5 storage, fractional ordering, templates, Markdown/CSV import & JSON backup |
| `crates/runotion-agent` | OpenAI-compatible & Anthropic SSE streaming clients, hybrid FTS5 retrieval, agentic tool execution & atomic undo journal |
| `crates/runotion-sync` | Self-hosted HTTP incremental sync server (`runotion-syncd`) & client with HLC conflict convergence |
| `crates/runotion-app` | Rune GPU UI shell (Desktop + Mobile), i18n (`zh-CN` / `en-US`), unified SVG icons, and local MCP HTTP server (`:8789`) |

## Quick Start

### Prebuilt Downloads (`v0.1.1`)

| Platform | Downloads |
| :--- | :--- |
| **macOS** | [Apple Silicon `.dmg`](https://github.com/JHdehao/runotion/releases/download/v0.1.1/runotion-macos-arm64.dmg) · [Intel `.dmg`](https://github.com/JHdehao/runotion/releases/download/v0.1.1/runotion-macos-x86_64.dmg) · [ARM64 `.tar.gz`](https://github.com/JHdehao/runotion/releases/download/v0.1.1/runotion-aarch64-apple-darwin.tar.gz) · [Intel `.tar.gz`](https://github.com/JHdehao/runotion/releases/download/v0.1.1/runotion-x86_64-apple-darwin.tar.gz) |
| **Linux** | [x86_64 `.deb`](https://github.com/JHdehao/runotion/releases/download/v0.1.1/runotion-linux-amd64.deb) · [x86_64 `.tar.gz`](https://github.com/JHdehao/runotion/releases/download/v0.1.1/runotion-x86_64-unknown-linux-gnu.tar.gz) · [ARM64 `.deb`](https://github.com/JHdehao/runotion/releases/download/v0.1.1/runotion-linux-arm64.deb) · [ARM64 `.tar.gz`](https://github.com/JHdehao/runotion/releases/download/v0.1.1/runotion-aarch64-unknown-linux-gnu.tar.gz) |
| **Windows** | [Windows x64 `.zip`](https://github.com/JHdehao/runotion/releases/download/v0.1.1/runotion-x86_64-pc-windows-msvc.zip) |
| **iOS** | [iOS ARM64 `.ipa`](https://github.com/JHdehao/runotion/releases/download/v0.1.1/runotion-ios-arm64.ipa) *(sign via AltStore / SideStore / Sideloadly / Xcode)* |
| **Android** | [Android ARM64 `.apk`](https://github.com/JHdehao/runotion/releases/download/v0.1.1/runotion-android-arm64.apk) |

### Prerequisites

- **Rust toolchain** (Edition 2024 / Rust 1.85+)
- Linux desktop builds require standard Wayland/X11 & Vulkan/OpenGL dev libraries.

### Build & Run Desktop App

```bash
git clone https://github.com/JHdehao/runotion.git
cd runotion
cargo run --release -p runotion-app --bin runotion-app
```

Install a Linux desktop launcher (`~/.local/bin/runotion` + `.desktop` entry):

```bash
bash scripts/install-desktop.sh
```

### Run Local Sync Server (Optional)

```bash
RUNOTION_SYNC_BIND=0.0.0.0:8788 RUNOTION_SYNC_TOKEN=your-secret \
  cargo run --release -p runotion-sync --bin runotion-syncd
```

Then configure the endpoint (`http://<host>:8788`) and token in **Settings → Sync & Backup**.

### Configure AI Provider

Open **Settings → AI Engine** (or click the gear icon in the AI panel) and pick a preset:

- **Local LLM**: `http://127.0.0.1:11434/v1` (Ollama / LM Studio / vLLM / llama.cpp — API key optional)
- **OpenAI Compatible**: `https://api.openai.com/v1` (or DeepSeek / OpenRouter / custom proxy)
- **Anthropic**: `https://api.anthropic.com/v1`

You can also override via environment variables:

```bash
export RUNOTION_LLM_PROVIDER=openai      # openai | anthropic
export RUNOTION_LLM_BASE_URL=http://127.0.0.1:11434/v1
export RUNOTION_LLM_MODEL=qwen2.5:14b
export RUNOTION_LLM_API_KEY=sk-...       # optional for local endpoints
```

### Connect via MCP

While Runotion is running, it serves a local MCP JSON-RPC 2.0 endpoint on `127.0.0.1:8789` (override with `RUNOTION_MCP_ADDR` or disable with `RUNOTION_MCP_DISABLED=1`):

```json
{
  "mcpServers": {
    "runotion": {
      "url": "http://127.0.0.1:8789/mcp"
    }
  }
}
```

### Development & Verification

```bash
bash scripts/gate.sh
```

## Roadmap

- [x] Prebuilt native binaries for macOS, Linux, Windows, iOS, and Android via GitHub Releases (`v0.1.1`)
- [x] System keychain integration for API keys (macOS Keychain, Linux Secret Service, Windows DPAPI)
- [x] Image & file attachment blocks, custom cover images, 2-column / table / Math / Mermaid blocks, and drag-to-reorder blocks, pages & Kanban cards
- [x] `[[` wikilinks & backlinks, inline formatting shortcuts, visual Version History rollback, and media sync (`runotion-syncd`)
- [x] Single-page & full workspace Markdown export (with assets & database CSVs) and 12 local MCP tools
- [ ] Native iOS document picker & App Store release

## Contributing & Governance

Issues, PRs, and discussions are welcome — please check [CONTRIBUTING.md](CONTRIBUTING.md), [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md), [SECURITY.md](SECURITY.md), and [CHANGELOG.md](CHANGELOG.md), or join [GitHub Discussions](https://github.com/JHdehao/runotion/discussions).

## Disclaimer

Runotion is an independent open-source project and is not affiliated with, endorsed by, or sponsored by Notion Labs, Inc. "Notion" is a registered trademark of Notion Labs, Inc.

## License

Runotion is licensed under the **GNU Affero General Public License v3.0 (AGPL-3.0)** — see [LICENSE](LICENSE).

- Modifications and network/SaaS deployments must remain open source under AGPL-3.0.
- For closed-source commercial licensing or enterprise redistribution, please contact [@JHdehao](https://github.com/JHdehao).
- The **Runotion** name and app icon remain the property of the project author.

Copyright © 2026 [JHdehao](https://github.com/JHdehao).
