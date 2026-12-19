<p align="center"><a href="README.md">English</a> · <a href="README.ar.md">العربية</a> · <b>中文</b> · <a href="README.fr.md">Français</a> · <a href="README.ru.md">Русский</a> · <a href="README.es.md">Español</a></p>

<h1 align="center">🦀 codex-gpui</h1>

<div align="center">

**使用 Rust 编写、基于 GPUI 构建的原生、快速、轻量的 Codex Desktop，支持 macOS 和 Linux。**

[![CI](https://img.shields.io/github/actions/workflow/status/i098/codex-gpui/ci.yml?branch=main&style=for-the-badge&logo=githubactions&logoColor=white&label=CI)](https://github.com/i098/codex-gpui/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/i098/codex-gpui?style=for-the-badge&logo=github&label=&color=blue)](https://github.com/i098/codex-gpui/releases/latest)
[![License: MIT](https://img.shields.io/badge/MIT-teal?style=for-the-badge)](LICENSE)
[![Stars](https://img.shields.io/github/stars/i098/codex-gpui?style=for-the-badge&logo=github&color=orange)](https://github.com/i098/codex-gpui/stargazers)

[安装](https://github.com/i098/codex-gpui/releases/latest) · [文档](#更多文档) · [更新日志](CHANGELOG.md) · [参与贡献](CONTRIBUTING.md)

</div>

codex-gpui 是 macOS 版 ChatGPT 应用中 Codex 部分的开源 Rust 移植版，面向想要小巧、快速的 OpenAI Codex 桌面客户端的用户。应用基于 [GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui) 构建，通过 stdio 驱动真正的 `codex app-server`，与原版使用相同的 JSON-RPC 传输。

目标是与原版像素级一致：相同的布局、文字、颜色和图标，逐设备像素对齐。

## 特性

- **[像素级一致](docs/parity.md)：** 测试框架以无界面方式渲染每个屏幕，并与原版渲染器比对；该页面列出了哪些已证明、哪些尚未证明。
- **[真实的 Codex 后端](docs/architecture.md)：** 应用与 `codex app-server` 通信，不重新实现 Codex。
- **[完整功能集](docs/features.md)：** computer use、SSH、终端、skills、连接器、ACP、云传输、登录、引导流程和 Security 工作台。
- **[菜单与原生链接](docs/interaction.md)：** 权限菜单、命令菜单操作和深度链接。
- **[应用内更新](docs/release.md)：** 发布包、更新策略和版本。
- **小巧快速：** 启动耗时 0.2 至 1.4 秒，空闲时内存占用 155 MB（见[性能](docs/performance.md)）。

## 快速开始

### codex 是什么

`codex` 是开源的 [OpenAI Codex CLI](https://github.com/openai/codex)。codex-gpui 是它的前端：应用启动 `codex app-server` 并显示其返回的内容。你需要一个 `codex` 可执行文件，并使用 ChatGPT 账号或 API 密钥登录（运行一次 `codex`，选择 **Sign in with ChatGPT**）。

用下面任一命令安装 `codex`（来自 [Codex CLI 的 README](https://github.com/openai/codex#installing-and-running-codex-cli)）：

```sh
npm install -g @openai/codex          # npm
brew install --cask codex             # Homebrew
curl -fsSL https://chatgpt.com/codex/install.sh | sh   # macOS / Linux
```

应用按以下顺序使用找到的第一个 `codex`：

1. `$CODEX_BIN` 指向的文件；
2. 在 macOS 上，ChatGPT 应用内置的副本（`/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex`）；
3. `PATH` 中的 `codex`。

### 支持的平台

| 平台 | 发布文件 | 状态 |
| --- | --- | --- |
| macOS，Apple silicon | `.dmg`、`.zip` | 支持 |
| Linux，x86_64 | `AppImage`、`.deb` | 支持 |
| Windows，x64 | `.msix` | 在 CI 中构建（运行单元测试） |

Intel Mac 和 arm64 Linux 没有发布文件。

### 方式 A：下载

从[最新发布](https://github.com/i098/codex-gpui/releases/latest)下载适合你平台的文件，打开它，并确认已安装 `codex`（见上文）。

### 方式 B：从源码构建

安装 [`rustup`](https://rustup.rs)。`rust-toolchain.toml` 固定了 Rust 1.98.1，因此 `rustup` 会在首次构建时安装该版本。然后运行：

```sh
cargo run -p app --release
```

从全新机器开始的设置：[setup.md](setup.md)。要求、参数、环境变量和测试：[Build and run](docs/build-and-run.md)。

## 性能

codex-gpui 冷启动 1.4 秒、热启动 0.2 秒，原版分别为 11.1 秒和 9.3 秒。空闲时 RSS 为 155 MB，原版为 2 034 MB。`.app` 为 107 MB，原版为 1.9 GB。完整表格及复现方法：[性能](docs/performance.md)。

## 工作原理

```mermaid
flowchart LR
    UI["codex-gpui window (GPUI)"] -->|"JSON-RPC over stdio"| S["codex app-server"]
    S -->|"threads, items, notifications"| UI
    R["Original renderer references"] -->|"pixel compare"| P["parity harness"]
    UI --> P
```

窗口向 `codex app-server` 发送请求，并显示它返回的每个条目和通知。一致性测试框架渲染相同的屏幕并与原版比对。crate 和数据流见 [Architecture](docs/architecture.md)。

## 仓库结构

- [`crates/`](crates/)：Rust 工作区：`app`（可执行文件）、`bridge`（app-server 客户端）、`ui`、`theme`、`shapes`、`textsys` 和 `parity`。
- [`docs/`](docs/)：构建、架构、一致性、功能、发布和流程文档。
- [`tools/`](tools/)：参考截图、提取和一致性脚本。
- [`refs/`](refs/)：原版渲染器的参考截图和规格。
- [`fixtures/`](fixtures/)：测试和一致性测试框架使用的录制数据。
- [`vendor/`](vendor/)：内置和分叉的第三方 crate。
- [`scripts/`](scripts/)：辅助脚本。
- [`assets/`](assets/)：应用内置资源。

## 更多文档

从[文档索引](docs/README.md)开始。主要页面：[Build and run](docs/build-and-run.md)、[Features](docs/features.md)、[Architecture](docs/architecture.md)、[Parity](docs/parity.md)、[Releases](docs/release.md)。
项目文件：[参与贡献](CONTRIBUTING.md)、[安全](.github/SECURITY.md)、[行为准则](CODE_OF_CONDUCT.md)、[更新日志](CHANGELOG.md)。

## 许可证

MIT 许可证：在保留许可证声明的前提下，可使用、复制、修改和分发代码。见 [LICENSE](LICENSE)。内置和分叉的第三方代码在其目录中保留各自的许可证。
