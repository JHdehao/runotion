<div align="center">
  <img src="crates/runotion-app/assets/AppIcon-1024.png" width="88" height="88" alt="Runotion icon" />
  <h1>Runotion</h1>
  <p><strong>纯 Rust 打造的本地优先、AI 原生、Notion 风格个人知识工作台。</strong></p>
  <p>
    <a href="https://jhdehao.github.io/runotion/?lang=zh"><strong>产品宣传页</strong></a> · <a href="README.md">English</a> · <a href="README.zh-CN.md">简体中文</a>
  </p>
  <p>
    <img src="https://img.shields.io/badge/Rust-2024%20Edition-orange?logo=rust" alt="Rust 2024" />
    <img src="https://img.shields.io/badge/License-AGPL--3.0-blue" alt="AGPL-3.0 开源协议" />
    <img src="https://img.shields.io/badge/Local--First-SQLite%20WAL%20%2B%20FTS5-green" alt="SQLite WAL + FTS5" />
    <img src="https://img.shields.io/badge/MCP-JSON--RPC%202.0-black" alt="MCP Ready" />
  </p>
</div>

---

Runotion 是一款零 Electron、基于纯 Rust 与 GPU 渲染框架 [Rune](https://github.com/anomalyco/rune) 构建的个人知识与笔记工作台。所有页面、块、多视图数据库与 AI 对话均存储在本地单个 SQLite 数据库中，内置毫秒级 FTS5 全文检索、自托管增量同步服务、本地 MCP 接口，并原生支持本地大模型与云端 API。

## 产品宣传片

https://github.com/user-attachments/assets/277a5590-5dc3-4993-8fd9-7f13624c27c3

<sub>36 秒导演精修版 · 1080p60 带配乐 · <a href="https://jhdehao.github.io/runotion/?lang=zh">前往宣传页体验 7 幕章节跳转</a> · <a href="https://github.com/JHdehao/runotion/releases/download/v0.1.1/runotion-launch-1080p.mp4">直接下载 MP4（11 MB）</a></sub>

## 界面预览

### 桌面端（深炭暗色 + 嵌入式 AI 侧栏 / 纸白浅色）

| 深炭暗色 + 嵌入式 AI | 纸白浅色 |
| :---: | :---: |
| ![Desktop Dark](docs/screenshots/desktop-dark-ai.png) | ![Desktop Light](docs/screenshots/desktop-light.png) |

### 数据库编辑与代码库渲染

| 结构化数据库（表格视图 + 侧边属性编辑） | 代码库与架构文档（深炭代码块渲染） |
| :---: | :---: |
| ![Database Editor](docs/screenshots/desktop-db-table.png) | ![Codebase Docs](docs/screenshots/desktop-code.png) |

### 移动端（iOS / Android 原生 · 纸白与夜间双皮肤）

| 工作区主页 | 页面阅读态 | 数据库视图（夜间） | 代码库文档（夜间） |
| :---: | :---: | :---: | :---: |
| <img src="docs/screenshots/mobile-home.png" width="210" alt="Mobile Home" /> | <img src="docs/screenshots/mobile-page.png" width="210" alt="Mobile Page" /> | <img src="docs/screenshots/mobile-dark-db.png" width="210" alt="Mobile Dark Database" /> | <img src="docs/screenshots/mobile-dark-code.png" width="210" alt="Mobile Dark Codebase" /> |

## 核心特性

- **纯 Rust + GPU 渲染**：零 Electron、零浏览器内核、零 OpenSSL 依赖（`ureq` + `rustls`），全仓 `unsafe_code = "forbid"`，非测试代码严格禁止 `unwrap`/`expect`/`panic`。
- **克制冷静的 Notion 质感**：
  - 直角平贴多标签页栏（支持历史前进/后退）与极细悬停拖拽分隔线；
  - 完整块编辑器：`/` 斜杠命令菜单、行首 Markdown 瞬转、行内富文本快捷键（`⌘B`/`⌘I`/`⌘E`/`⌘⇧S`）与浮动工具条、`[[` 双向链接与反向链接、块与侧边栏页面树拖拽重排、图片与文件附件块、简易表格 / 公式 / Mermaid / 双栏分列、自定义图片封面、单页与全库 Markdown 导出，以及可视化**版本历史回滚**面板；
  - 空白新建页自动回收：误点「新建页面」但未输入任何内容即离开时，自动清理空标签页与空页面，不占空间；
  - 全端统一 24×24 线性矢量 SVG 图标、纸白/深炭双主题与中英双语界面。
- **结构化多视图数据库**：支持 17 种属性类型与 5 种视图（表格 / 看板 / 画廊 / 列表 / 日历）、自定义视图增删、看板卡片跨列拖拽、筛选与任意列排序持久化、侧边/居中/底部抽屉预览及 AI 智能填充。
- **AI 原生工作流（本地模型 + BYOK）**：
  - 兼容任意 OpenAI 协议接口（**Ollama** / **LM Studio** / **vLLM** / **llama.cpp** / **OpenAI** / **DeepSeek**）及 **Anthropic Claude**，API Key 自动存入系统钥匙串（macOS Keychain / Linux Secret Service / Windows DPAPI）；
  - 浮窗 / 嵌入式右侧栏 / 全屏 AI 主页三态自由切换，支持多会话历史、回复一键插入/复制与思考强度档位调节；
  - 全库检索溯源（Citations）、内联 AI Diff 预览，以及支持 **`⌘Z` / `Ctrl+Z` 单步原子撤销**的 Agentic 自主改写。
- **内置本地 MCP 端口**：默认监听 `http://127.0.0.1:8789/mcp`（JSON-RPC 2.0，提供 12 个工具：检索、读写页面、数据库查询/写入行、反向链接与 Markdown 导出），可直接接入 Claude Code、Cursor 等外部 Agent 读写你的本地知识库。
- **自托管多端增量同步**：附带轻量同步服务端 `runotion-syncd`，支持局域网或 Tailscale 下基于 HLC 的多端冲突收敛与图片/附件增量同步。
- **全 5 大平台原生构建**：同一份纯 Rust 代码直出 **macOS / Linux / Windows / iOS / Android** 原生包；移动端配备现代**悬浮玻璃双岛导航（Floating Glass Dock）**与纸白/夜间深炭双皮肤（支持手机端数据库与代码块文档渲染）。

## 仓库架构

| Crate | 职责 |
| :--- | :--- |
| `crates/runotion-core` | 核心领域模型（页面 / 块 / 数据库）、SQLite WAL + FTS5 存储、模板库、Markdown/CSV 导入与 JSON 备份 |
| `crates/runotion-agent` | OpenAI 兼容与 Anthropic SSE 流式客户端、FTS5 混合检索、Agentic 工具执行与原子撤销事务 |
| `crates/runotion-sync` | 自托管 HTTP 增量同步服务端（`runotion-syncd`）与客户端 |
| `crates/runotion-app` | Rune GPU 跨端 UI（桌面 + 移动端）、中英国际化、24×24 矢量图标库与本地 MCP 服务（`:8789`） |

## 快速开始

### 全平台预编译下载（`v0.1.1`）

| 平台 | 下载包 |
| :--- | :--- |
| **macOS** | [Apple Silicon `.dmg`](https://github.com/JHdehao/runotion/releases/download/v0.1.1/runotion-macos-arm64.dmg) · [Intel `.dmg`](https://github.com/JHdehao/runotion/releases/download/v0.1.1/runotion-macos-x86_64.dmg) · [ARM64 `.tar.gz`](https://github.com/JHdehao/runotion/releases/download/v0.1.1/runotion-aarch64-apple-darwin.tar.gz) · [Intel `.tar.gz`](https://github.com/JHdehao/runotion/releases/download/v0.1.1/runotion-x86_64-apple-darwin.tar.gz) |
| **Linux** | [x86_64 `.deb`](https://github.com/JHdehao/runotion/releases/download/v0.1.1/runotion-linux-amd64.deb) · [x86_64 `.tar.gz`](https://github.com/JHdehao/runotion/releases/download/v0.1.1/runotion-x86_64-unknown-linux-gnu.tar.gz) · [ARM64 `.deb`](https://github.com/JHdehao/runotion/releases/download/v0.1.1/runotion-linux-arm64.deb) · [ARM64 `.tar.gz`](https://github.com/JHdehao/runotion/releases/download/v0.1.1/runotion-aarch64-unknown-linux-gnu.tar.gz) |
| **Windows** | [Windows x64 `.zip`](https://github.com/JHdehao/runotion/releases/download/v0.1.1/runotion-x86_64-pc-windows-msvc.zip) |
| **iOS** | [iOS ARM64 `.ipa`](https://github.com/JHdehao/runotion/releases/download/v0.1.1/runotion-ios-arm64.ipa) *（可用 AltStore / SideStore / Sideloadly / Xcode 签装）* |
| **Android** | [Android ARM64 `.apk`](https://github.com/JHdehao/runotion/releases/download/v0.1.1/runotion-android-arm64.apk) |

### 环境要求

- **Rust 工具链**（Edition 2024 / Rust 1.85+）
- Linux 桌面编译需安装常规 Wayland/X11 与图形开发库。

### 编译并运行桌面端

```bash
git clone https://github.com/JHdehao/runotion.git
cd runotion
cargo run --release -p runotion-app --bin runotion-app
```

Linux 一键安装到桌面启动器（`~/.local/bin/runotion` 与 `.desktop` 图标）：

```bash
bash scripts/install-desktop.sh
```

### 启动自托管同步服务（可选）

```bash
RUNOTION_SYNC_BIND=0.0.0.0:8788 RUNOTION_SYNC_TOKEN=your-secret \
  cargo run --release -p runotion-sync --bin runotion-syncd
```

随后在应用内「**设置 → 同步与备份**」填写地址 `http://<主机IP>:8788` 与 Token 即可自动增量同步。

### 配置 AI 模型

打开应用内「**设置 → AI 引擎**」（或 AI 面板顶栏齿轮图标）：

- **本地模型**：`http://127.0.0.1:11434/v1`（Ollama / LM Studio / vLLM / llama.cpp，API Key 可留空）
- **OpenAI 兼容**：`https://api.openai.com/v1`（亦支持 DeepSeek / OpenRouter / 自建反代）
- **Anthropic**：`https://api.anthropic.com/v1`

也支持环境变量覆盖：

```bash
export RUNOTION_LLM_PROVIDER=openai      # openai | anthropic
export RUNOTION_LLM_BASE_URL=http://127.0.0.1:11434/v1
export RUNOTION_LLM_MODEL=qwen2.5:14b
export RUNOTION_LLM_API_KEY=sk-...       # 本地模型可省略
```

### 接入本地 MCP

Runotion 运行时默认在 `127.0.0.1:8789` 暴露 MCP 服务（可通过 `RUNOTION_MCP_ADDR` 修改监听地址，或 `RUNOTION_MCP_DISABLED=1` 关闭）：

```json
{
  "mcpServers": {
    "runotion": {
      "url": "http://127.0.0.1:8789/mcp"
    }
  }
}
```

### 运行测试与门禁

```bash
bash scripts/gate.sh
```

## 参与贡献与社区治理

欢迎提交 Issue、PR 或参与社区讨论：请阅读 [CONTRIBUTING.md](CONTRIBUTING.md)、[CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md)、[SECURITY.md](SECURITY.md) 与 [CHANGELOG.md](CHANGELOG.md)，也可前往 [GitHub Discussions](https://github.com/JHdehao/runotion/discussions) 交流。

## 免责声明

Runotion 是一个独立的开源项目，与 Notion Labs, Inc. 没有任何隶属、背书或赞助关系。“Notion” 为 Notion Labs, Inc. 的注册商标。

## 开源协议

Runotion 采用 **GNU Affero General Public License v3.0（AGPL-3.0）** 开源协议，详见 [LICENSE](LICENSE)。

- 任何二次修改或用于网络服务 / SaaS 部署的衍生版本均须遵循 AGPL-3.0 同步开源对应源代码；
- 如需闭源商业集成、应用商店再分发或企业商业授权，请联系作者 [@JHdehao](https://github.com/JHdehao) 获取商业许可；
- **Runotion** 名称与应用图标版权归项目作者所有。

Copyright © 2026 [JHdehao](https://github.com/JHdehao)。
