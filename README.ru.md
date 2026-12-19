<p align="center"><a href="README.md">English</a> · <a href="README.ar.md">العربية</a> · <a href="README.zh-CN.md">中文</a> · <a href="README.fr.md">Français</a> · <b>Русский</b> · <a href="README.es.md">Español</a></p>

<h1 align="center">🦀 codex-gpui</h1>

<div align="center">

**Нативный, быстрый и лёгкий Codex Desktop на Rust для macOS и Linux, построенный на GPUI.**

[![CI](https://img.shields.io/github/actions/workflow/status/i098/codex-gpui/ci.yml?branch=main&style=for-the-badge&logo=githubactions&logoColor=white&label=CI)](https://github.com/i098/codex-gpui/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/i098/codex-gpui?style=for-the-badge&logo=github&label=&color=blue)](https://github.com/i098/codex-gpui/releases/latest)
[![License: MIT](https://img.shields.io/badge/MIT-teal?style=for-the-badge)](LICENSE)
[![Stars](https://img.shields.io/github/stars/i098/codex-gpui?style=for-the-badge&logo=github&color=orange)](https://github.com/i098/codex-gpui/stargazers)

[Установка](https://github.com/i098/codex-gpui/releases/latest) · [Документация](#дополнительная-документация) · [Changelog](CHANGELOG.md) · [Участие](CONTRIBUTING.md)

</div>

codex-gpui — это порт раздела Codex из приложения ChatGPT для macOS на Rust с открытым исходным кодом. Он предназначен для тех, кому нужен небольшой и быстрый настольный клиент для OpenAI Codex. Приложение построено на [GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui) и управляет настоящим `codex app-server` через stdio — тем же транспортом JSON-RPC, что и оригинал.

Цель — попиксельное совпадение с оригиналом: тот же макет, текст, цвета и значки, пиксель устройства к пикселю устройства.

## Возможности

- **[Попиксельное совпадение](docs/parity.md):** тестовый стенд рендерит каждый экран без окна и сравнивает его с оригинальным рендерером; на странице указано, что доказано, а что нет.
- **[Настоящий бэкенд Codex](docs/architecture.md):** приложение работает с `codex app-server` и не переписывает Codex.
- **[Полный набор функций](docs/features.md):** computer use, SSH, терминалы, skills, коннекторы, ACP, облачный транспорт, вход в аккаунт, onboarding и рабочее место Security.
- **[Меню и нативные ссылки](docs/interaction.md):** меню разрешений, действия командного меню и глубокие ссылки.
- **[Обновления в приложении](docs/release.md):** пакеты релизов, политика обновлений и версии.
- **Малый размер и скорость:** запуск за 0,2–1,4 с и 155 МБ памяти в простое (см. [Производительность](docs/performance.md)).

## Быстрый старт

### Что такое codex

`codex` — это [Codex CLI от OpenAI](https://github.com/openai/codex) с открытым исходным кодом. codex-gpui — графический интерфейс к нему: приложение запускает `codex app-server` и показывает его ответы. Нужны бинарный файл `codex` и вход через аккаунт ChatGPT или API-ключ (запустите `codex` один раз и выберите **Sign in with ChatGPT**).

Установите `codex` одной из этих команд (из [README Codex CLI](https://github.com/openai/codex#installing-and-running-codex-cli)):

```sh
npm install -g @openai/codex          # npm
brew install --cask codex             # Homebrew
curl -fsSL https://chatgpt.com/codex/install.sh | sh   # macOS / Linux
```

Приложение берёт первый найденный `codex` в таком порядке:

1. файл, указанный в `$CODEX_BIN`;
2. на macOS — копия из приложения ChatGPT (`/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex`);
3. `codex` из `PATH`.

### Поддерживаемые платформы

| Платформа | Файл релиза | Статус |
| --- | --- | --- |
| macOS, Apple silicon | `.dmg`, `.zip` | поддерживается |
| Linux, x86_64 | `AppImage`, `.deb` | поддерживается |
| Windows, x64 | `.msix` | собирается в CI (модульные тесты выполняются) |

Для Mac с процессором Intel и Linux на arm64 файлов релиза нет.

### Вариант A: скачать

Скачайте файл для своей платформы из [последнего релиза](https://github.com/i098/codex-gpui/releases/latest), откройте его и убедитесь, что `codex` установлен (см. выше).

### Вариант B: собрать из исходников

Установите [`rustup`](https://rustup.rs). Файл `rust-toolchain.toml` закрепляет Rust 1.98.1, поэтому `rustup` установит эту версию при первой сборке. Затем выполните:

```sh
cargo run -p app --release
```

Настройка с чистой машины: [setup.md](setup.md). Требования, флаги, переменные окружения и тесты: [Build and run](docs/build-and-run.md).

## Производительность

codex-gpui запускается за 1,4 с при холодном и 0,2 с при тёплом старте, тогда как оригинал — за 11,1 с и 9,3 с. В простое он занимает 155 МБ RSS против 2 034 МБ. Размер `.app` — 107 МБ против 1,9 ГБ. Полная таблица и способ воспроизведения: [Производительность](docs/performance.md).

## Как это работает

```mermaid
flowchart LR
    UI["codex-gpui window (GPUI)"] -->|"JSON-RPC over stdio"| S["codex app-server"]
    S -->|"threads, items, notifications"| UI
    R["Original renderer references"] -->|"pixel compare"| P["parity harness"]
    UI --> P
```

Окно отправляет запросы в `codex app-server` и показывает каждый элемент и каждое уведомление, которые тот возвращает. Стенд проверки совпадения рендерит те же экраны и сравнивает их с оригиналом. Крейты и поток данных описаны в [Architecture](docs/architecture.md).

## Структура репозитория

- [`crates/`](crates/): рабочее пространство Rust: `app` (бинарный файл), `bridge` (клиент app-server), `ui`, `theme`, `shapes`, `textsys` и `parity`.
- [`docs/`](docs/): документация по сборке, архитектуре, совпадению с оригиналом, функциям, релизам и потокам.
- [`tools/`](tools/): скрипты захвата, извлечения и проверки совпадения.
- [`refs/`](refs/): эталонные снимки и спецификации оригинального рендерера.
- [`fixtures/`](fixtures/): записанные данные для тестов и стенда проверки.
- [`vendor/`](vendor/): встроенные и изменённые сторонние крейты.
- [`scripts/`](scripts/): вспомогательные скрипты.
- [`assets/`](assets/): ресурсы, входящие в приложение.

## Дополнительная документация

Начните с [оглавления документации](docs/README.md). Основные страницы: [Build and run](docs/build-and-run.md), [Features](docs/features.md), [Architecture](docs/architecture.md), [Parity](docs/parity.md), [Releases](docs/release.md).
Файлы проекта: [Участие](CONTRIBUTING.md), [Безопасность](.github/SECURITY.md), [Кодекс поведения](CODE_OF_CONDUCT.md), [Changelog](CHANGELOG.md).

## Лицензия

Лицензия MIT: можно использовать, копировать, изменять и распространять код при сохранении уведомления о лицензии. См. [LICENSE](LICENSE). Встроенный и изменённый сторонний код сохраняет собственную лицензию в своём каталоге.
