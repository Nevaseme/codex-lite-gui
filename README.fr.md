<p align="center"><a href="README.md">English</a> · <a href="README.ar.md">العربية</a> · <a href="README.zh-CN.md">中文</a> · <b>Français</b> · <a href="README.ru.md">Русский</a> · <a href="README.es.md">Español</a></p>

<h1 align="center">🦀 codex-gpui</h1>

<div align="center">

**Un Codex Desktop natif, rapide et léger, écrit en Rust pour macOS et Linux, construit avec GPUI.**

[![CI](https://img.shields.io/github/actions/workflow/status/i098/codex-gpui/ci.yml?branch=main&style=for-the-badge&logo=githubactions&logoColor=white&label=CI)](https://github.com/i098/codex-gpui/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/i098/codex-gpui?style=for-the-badge&logo=github&label=&color=blue)](https://github.com/i098/codex-gpui/releases/latest)
[![License: MIT](https://img.shields.io/badge/MIT-teal?style=for-the-badge)](LICENSE)
[![Stars](https://img.shields.io/github/stars/i098/codex-gpui?style=for-the-badge&logo=github&color=orange)](https://github.com/i098/codex-gpui/stargazers)

[Installer](https://github.com/i098/codex-gpui/releases/latest) · [Docs](#plus-de-documentation) · [Changelog](CHANGELOG.md) · [Contribuer](CONTRIBUTING.md)

</div>

codex-gpui est un portage open source en Rust de la section Codex de l'application ChatGPT pour macOS. Il s'adresse à celles et ceux qui veulent un client de bureau petit et rapide pour OpenAI Codex. L'application est construite avec [GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui) et pilote le vrai `codex app-server` via stdio, le même transport JSON-RPC que l'original.

L'objectif est la parité au pixel près avec l'original : même mise en page, mêmes textes, mêmes couleurs et mêmes icônes, pixel d'appareil pour pixel d'appareil.

## Fonctionnalités

- **[Parité au pixel](docs/parity.md) :** un banc de test rend chaque écran sans affichage et le compare au moteur de rendu original ; la page liste ce qui est prouvé ou non.
- **[Vrai backend Codex](docs/architecture.md) :** l'application dialogue avec `codex app-server` et ne réimplémente pas Codex.
- **[Jeu de fonctionnalités complet](docs/features.md) :** computer use, SSH, terminaux, skills, connecteurs, ACP, transport cloud, connexion, onboarding et l'espace de travail Security.
- **[Menus et liens natifs](docs/interaction.md) :** menus de permissions, actions du menu de commandes et liens profonds.
- **[Mises à jour intégrées](docs/release.md) :** paquets de version, politique de mise à jour et versions.
- **Petit et rapide :** démarrage en 0,2 à 1,4 s et 155 Mo de mémoire au repos (voir [Performances](docs/performance.md)).

## Démarrage rapide

### Qu'est-ce que codex

`codex` est la [CLI OpenAI Codex](https://github.com/openai/codex) open source. codex-gpui en est une interface : l'application lance `codex app-server` et affiche ce qu'il renvoie. Il vous faut un binaire `codex` et une connexion avec votre compte ChatGPT ou une clé API (lancez `codex` une fois et choisissez **Sign in with ChatGPT**).

Installez `codex` avec l'une de ces commandes (tirées du [README de la CLI Codex](https://github.com/openai/codex#installing-and-running-codex-cli)) :

```sh
npm install -g @openai/codex          # npm
brew install --cask codex             # Homebrew
curl -fsSL https://chatgpt.com/codex/install.sh | sh   # macOS / Linux
```

L'application utilise le premier `codex` trouvé, dans cet ordre :

1. le fichier désigné par `$CODEX_BIN` ;
2. sous macOS, la copie incluse dans l'application ChatGPT (`/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex`) ;
3. `codex` dans votre `PATH`.

### Plateformes prises en charge

| Plateforme | Fichier de version | État |
| --- | --- | --- |
| macOS, Apple silicon | `.dmg`, `.zip` | pris en charge |
| Linux, x86_64 | `AppImage`, `.deb` | pris en charge |
| Windows, x64 | `.msix` | compilé en CI (tests unitaires exécutés) |

Il n'y a pas de fichier de version pour les Mac Intel ni pour Linux sur arm64.

### Option A : télécharger

Téléchargez le fichier de votre plateforme depuis la [dernière version](https://github.com/i098/codex-gpui/releases/latest), ouvrez-le et vérifiez que `codex` est installé (voir ci-dessus).

### Option B : compiler depuis les sources

Installez [`rustup`](https://rustup.rs). Le fichier `rust-toolchain.toml` fixe Rust 1.98.1 ; `rustup` installe donc cette version à la première compilation. Puis lancez :

```sh
cargo run -p app --release
```

Installation depuis une machine vierge : [setup.md](setup.md). Prérequis, options, variables d'environnement et tests : [Build and run](docs/build-and-run.md).

## Performances

codex-gpui démarre en 1,4 s à froid et 0,2 s à chaud, contre 11,1 s et 9,3 s pour l'original. Il occupe 155 Mo de RSS au repos, contre 2 034 Mo. Le `.app` pèse 107 Mo, contre 1,9 Go. Tableau complet et méthode de reproduction : [Performances](docs/performance.md).

## Fonctionnement

```mermaid
flowchart LR
    UI["codex-gpui window (GPUI)"] -->|"JSON-RPC over stdio"| S["codex app-server"]
    S -->|"threads, items, notifications"| UI
    R["Original renderer references"] -->|"pixel compare"| P["parity harness"]
    UI --> P
```

La fenêtre envoie des requêtes à `codex app-server` et affiche chaque élément et chaque notification qu'il renvoie. Le banc de parité rend les mêmes écrans et les compare à l'original. Voir [Architecture](docs/architecture.md) pour les crates et le flux de données.

## Structure du dépôt

- [`crates/`](crates/) : l'espace de travail Rust : `app` (binaire), `bridge` (client app-server), `ui`, `theme`, `shapes`, `textsys` et `parity`.
- [`docs/`](docs/) : documentation de build, d'architecture, de parité, des fonctionnalités, des versions et des flux.
- [`tools/`](tools/) : scripts de capture, d'extraction et de parité.
- [`refs/`](refs/) : captures et spécifications de référence du moteur de rendu original.
- [`fixtures/`](fixtures/) : données enregistrées pour les tests et le banc de parité.
- [`vendor/`](vendor/) : crates tierces intégrées ou dérivées.
- [`scripts/`](scripts/) : scripts utilitaires.
- [`assets/`](assets/) : ressources embarquées de l'application.

## Plus de documentation

Commencez par l'[index de la documentation](docs/README.md). Pages principales : [Build and run](docs/build-and-run.md), [Features](docs/features.md), [Architecture](docs/architecture.md), [Parity](docs/parity.md), [Releases](docs/release.md).
Fichiers du projet : [Contribuer](CONTRIBUTING.md), [Sécurité](.github/SECURITY.md), [Code de conduite](CODE_OF_CONDUCT.md), [Changelog](CHANGELOG.md).

## Licence

Licence MIT : utilisez, copiez, modifiez et distribuez le code en conservant la mention de licence. Voir [LICENSE](LICENSE). Le code tiers intégré ou dérivé garde sa propre licence dans son répertoire.
