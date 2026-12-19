<p align="center"><b>English</b> · <a href="README.ar.md">العربية</a> · <a href="README.zh-CN.md">中文</a> · <a href="README.fr.md">Français</a> · <a href="README.ru.md">Русский</a> · <a href="README.es.md">Español</a></p>

<h1 align="center">🦀 codex-gpui</h1>

<div align="center">

**A native, fast, lightweight Codex Desktop in Rust for macOS and Linux, built with GPUI.**

[![CI](https://img.shields.io/github/actions/workflow/status/i098/codex-gpui/ci.yml?branch=main&style=for-the-badge&logo=githubactions&logoColor=white&label=CI)](https://github.com/i098/codex-gpui/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/i098/codex-gpui?style=for-the-badge&logo=github&label=&color=blue)](https://github.com/i098/codex-gpui/releases/latest)
[![License: MIT](https://img.shields.io/badge/MIT-teal?style=for-the-badge)](LICENSE)
[![Stars](https://img.shields.io/github/stars/i098/codex-gpui?style=for-the-badge&logo=github&color=orange)](https://github.com/i098/codex-gpui/stargazers)

[Install](https://github.com/i098/codex-gpui/releases/latest) · [Docs](#more-docs) · [Changelog](CHANGELOG.md) · [Contribute](CONTRIBUTING.md)

</div>

codex-gpui is an open-source Rust port of the Codex section of the macOS ChatGPT app. It is for people who want a small, quick desktop client for OpenAI Codex. The app is built with [GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui) and drives the real `codex app-server` over stdio, the same JSON-RPC transport that the original uses.

The goal is pixel parity with the original: the same layout, text, colors and icons, device pixel for device pixel.

## Features

- **[Pixel parity](docs/parity.md):** a harness renders each screen headless and compares it with the original renderer; the page lists what is and is not proven.
- **[Real Codex backend](docs/architecture.md):** the app talks to `codex app-server` and does not reimplement Codex.
- **[Full feature set](docs/features.md):** computer use, SSH, terminals, skills, connectors, ACP, cloud transport, sign-in, onboarding and the Security workbench.
- **[Menus and native links](docs/interaction.md):** permission menus, command-menu actions and deep links.
- **[In-app updates](docs/release.md):** release bundles, update policy and versions.
- **Small and quick:** it starts in 0.2 to 1.4 s and idles at 155 MB of memory (see [Performance](#performance)).

## Quick start

### What is codex

`codex` is the open-source [OpenAI Codex CLI](https://github.com/openai/codex). codex-gpui is a front end for it: the app starts `codex app-server` and shows what it returns. You need a `codex` binary, and you sign in with your ChatGPT account or an API key (run `codex` once and choose **Sign in with ChatGPT**).

Install `codex` with one of these commands (from the [Codex CLI README](https://github.com/openai/codex#installing-and-running-codex-cli)):

```sh
npm install -g @openai/codex          # npm
brew install --cask codex             # Homebrew
curl -fsSL https://chatgpt.com/codex/install.sh | sh   # macOS and Linux installer
```

The app uses the first `codex` that it finds, in this order:

1. the file that `$CODEX_BIN` names;
2. on macOS, the copy in the ChatGPT app (`/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex`);
3. `codex` on your `PATH`.

### Supported platforms

| Platform | Release file | Status |
| --- | --- | --- |
| macOS, Apple silicon | `.dmg`, `.zip` | supported |
| Linux, x86_64 | `AppImage`, `.deb` | supported |
| Windows, x64 | `.msix` | built in CI (unit tests run) |

Intel Macs and Linux on arm64 have no release file.

### Option A: download

Download the file for your platform from the [latest release](https://github.com/i098/codex-gpui/releases/latest), open it, and make sure that `codex` is installed (see above).

### Option B: build from source

Install [`rustup`](https://rustup.rs). The file `rust-toolchain.toml` pins Rust 1.98.1, so `rustup` installs that version on the first build. Then run:

```sh
cargo run -p app --release
```

Setup from a clean machine: [setup.md](setup.md). Requirements, flags, environment variables and tests: [Build and run](docs/build-and-run.md).

## Performance

codex-gpui starts in 1.4 s cold and 0.2 s warm, against 11.1 s and 9.3 s for the original. It idles at 155 MB of RSS, against 2 034 MB. The `.app` is 107 MB, against 1.9 GB. Full table and how to reproduce: [Performance](docs/performance.md).

## How it works

```mermaid
flowchart LR
    UI["codex-gpui window (GPUI)"] -->|"JSON-RPC over stdio"| S["codex app-server"]
    S -->|"threads, items, notifications"| UI
    R["Original renderer references"] -->|"pixel compare"| P["parity harness"]
    UI --> P
```

The window sends requests to `codex app-server` and shows each item and notification that it returns. The parity harness renders the same screens and compares them with the original. See [Architecture](docs/architecture.md) for the crates and the data flow.

## Repository layout

- [`crates/`](crates/): the Rust workspace: `app` (binary), `bridge` (app-server client), `ui`, `theme`, `shapes`, `textsys` and `parity`.
- [`docs/`](docs/): build, architecture, parity, features, release and flow documentation.
- [`tools/`](tools/): reference capture, extraction and parity scripts.
- [`refs/`](refs/): original-renderer reference screenshots and specs.
- [`fixtures/`](fixtures/): recorded data for tests and the parity harness.
- [`vendor/`](vendor/): vendored and forked third-party crates.
- [`scripts/`](scripts/): helper scripts.
- [`assets/`](assets/): bundled app assets.

## More docs

Start at the [documentation index](docs/README.md). Main pages: [Build and run](docs/build-and-run.md), [Features](docs/features.md), [Architecture](docs/architecture.md), [Parity](docs/parity.md), [Releases](docs/release.md).
Project files: [Contributing](CONTRIBUTING.md), [Security](.github/SECURITY.md), [Code of conduct](CODE_OF_CONDUCT.md), [Changelog](CHANGELOG.md).

## License

MIT License: use, copy, modify and distribute the code with the license notice. See [LICENSE](LICENSE). Vendored and forked third-party code keeps its own license in its directory.
