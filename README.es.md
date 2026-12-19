<p align="center"><a href="README.md">English</a> · <a href="README.ar.md">العربية</a> · <a href="README.zh-CN.md">中文</a> · <a href="README.fr.md">Français</a> · <a href="README.ru.md">Русский</a> · <b>Español</b></p>

<h1 align="center">🦀 codex-gpui</h1>

<div align="center">

**Un Codex Desktop nativo, rápido y ligero, escrito en Rust para macOS y Linux, construido con GPUI.**

[![CI](https://img.shields.io/github/actions/workflow/status/i098/codex-gpui/ci.yml?branch=main&style=for-the-badge&logo=githubactions&logoColor=white&label=CI)](https://github.com/i098/codex-gpui/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/i098/codex-gpui?style=for-the-badge&logo=github&label=&color=blue)](https://github.com/i098/codex-gpui/releases/latest)
[![License: MIT](https://img.shields.io/badge/MIT-teal?style=for-the-badge)](LICENSE)
[![Stars](https://img.shields.io/github/stars/i098/codex-gpui?style=for-the-badge&logo=github&color=orange)](https://github.com/i098/codex-gpui/stargazers)

[Instalar](https://github.com/i098/codex-gpui/releases/latest) · [Docs](#más-documentación) · [Changelog](CHANGELOG.md) · [Contribuir](CONTRIBUTING.md)

</div>

codex-gpui es un port de código abierto, escrito en Rust, de la sección Codex de la aplicación ChatGPT para macOS. Está pensado para quien quiere un cliente de escritorio pequeño y rápido para OpenAI Codex. La aplicación está construida con [GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui) y controla el `codex app-server` real por stdio, el mismo transporte JSON-RPC que usa el original.

El objetivo es la paridad de píxeles con el original: el mismo diseño, texto, colores e iconos, píxel de dispositivo por píxel de dispositivo.

## Características

- **[Paridad de píxeles](docs/parity.md):** un banco de pruebas renderiza cada pantalla sin ventana y la compara con el renderizador original; la página indica qué está demostrado y qué no.
- **[Backend real de Codex](docs/architecture.md):** la aplicación habla con `codex app-server` y no reimplementa Codex.
- **[Conjunto completo de funciones](docs/features.md):** computer use, SSH, terminales, skills, conectores, ACP, transporte en la nube, inicio de sesión, onboarding y el espacio de trabajo Security.
- **[Menús y enlaces nativos](docs/interaction.md):** menús de permisos, acciones del menú de comandos y enlaces profundos.
- **[Actualizaciones integradas](docs/release.md):** paquetes de versión, política de actualización y versiones.
- **Pequeña y rápida:** arranca en 0,2 a 1,4 s y consume 155 MB de memoria en reposo (véase [Rendimiento](docs/performance.md)).

## Inicio rápido

### Qué es codex

`codex` es la [CLI de OpenAI Codex](https://github.com/openai/codex) de código abierto. codex-gpui es una interfaz para ella: la aplicación inicia `codex app-server` y muestra lo que devuelve. Necesitas un binario `codex` e iniciar sesión con tu cuenta de ChatGPT o con una clave de API (ejecuta `codex` una vez y elige **Sign in with ChatGPT**).

Instala `codex` con uno de estos comandos (del [README de la CLI de Codex](https://github.com/openai/codex#installing-and-running-codex-cli)):

```sh
npm install -g @openai/codex          # npm
brew install --cask codex             # Homebrew
curl -fsSL https://chatgpt.com/codex/install.sh | sh   # macOS / Linux
```

La aplicación usa el primer `codex` que encuentra, en este orden:

1. el archivo que indica `$CODEX_BIN`;
2. en macOS, la copia incluida en la aplicación ChatGPT (`/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex`);
3. `codex` en tu `PATH`.

### Plataformas compatibles

| Plataforma | Archivo de versión | Estado |
| --- | --- | --- |
| macOS, Apple silicon | `.dmg`, `.zip` | compatible |
| Linux, x86_64 | `AppImage`, `.deb` | compatible |
| Windows, x64 | `.msix` | se compila en CI (se ejecutan las pruebas unitarias) |

No hay archivo de versión para Mac Intel ni para Linux en arm64.

### Opción A: descargar

Descarga el archivo de tu plataforma desde la [última versión](https://github.com/i098/codex-gpui/releases/latest), ábrelo y comprueba que `codex` esté instalado (véase arriba).

### Opción B: compilar desde el código fuente

Instala [`rustup`](https://rustup.rs). El archivo `rust-toolchain.toml` fija Rust 1.98.1, así que `rustup` instala esa versión en la primera compilación. Después ejecuta:

```sh
cargo run -p app --release
```

Configuración desde una máquina limpia: [setup.md](setup.md). Requisitos, opciones, variables de entorno y pruebas: [Build and run](docs/build-and-run.md).

## Rendimiento

codex-gpui arranca en 1,4 s en frío y 0,2 s en caliente, frente a 11,1 s y 9,3 s del original. En reposo usa 155 MB de RSS, frente a 2 034 MB. El `.app` pesa 107 MB, frente a 1,9 GB. Tabla completa y cómo reproducirla: [Rendimiento](docs/performance.md).

## Cómo funciona

```mermaid
flowchart LR
    UI["codex-gpui window (GPUI)"] -->|"JSON-RPC over stdio"| S["codex app-server"]
    S -->|"threads, items, notifications"| UI
    R["Original renderer references"] -->|"pixel compare"| P["parity harness"]
    UI --> P
```

La ventana envía solicitudes a `codex app-server` y muestra cada elemento y cada notificación que este devuelve. El banco de paridad renderiza las mismas pantallas y las compara con el original. Consulta [Architecture](docs/architecture.md) para ver los crates y el flujo de datos.

## Estructura del repositorio

- [`crates/`](crates/): el workspace de Rust: `app` (binario), `bridge` (cliente de app-server), `ui`, `theme`, `shapes`, `textsys` y `parity`.
- [`docs/`](docs/): documentación de compilación, arquitectura, paridad, funciones, versiones y flujos.
- [`tools/`](tools/): scripts de captura, extracción y paridad.
- [`refs/`](refs/): capturas y especificaciones de referencia del renderizador original.
- [`fixtures/`](fixtures/): datos grabados para las pruebas y el banco de paridad.
- [`vendor/`](vendor/): crates de terceros incluidos y bifurcados.
- [`scripts/`](scripts/): scripts auxiliares.
- [`assets/`](assets/): recursos incluidos en la aplicación.

## Más documentación

Empieza por el [índice de documentación](docs/README.md). Páginas principales: [Build and run](docs/build-and-run.md), [Features](docs/features.md), [Architecture](docs/architecture.md), [Parity](docs/parity.md), [Releases](docs/release.md).
Archivos del proyecto: [Contribuir](CONTRIBUTING.md), [Seguridad](.github/SECURITY.md), [Código de conducta](CODE_OF_CONDUCT.md), [Changelog](CHANGELOG.md).

## Licencia

Licencia MIT: puedes usar, copiar, modificar y distribuir el código conservando el aviso de licencia. Véase [LICENSE](LICENSE). El código de terceros incluido o bifurcado conserva su propia licencia en su directorio.
