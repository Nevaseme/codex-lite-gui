# Codex Lite GUI

Windows 11 x64 向けの非公式クライアントです。Rust と GPUI で動作し、Codex と Gemini の会話を同じ画面で扱えます。

## インストール

[**Windows x64 セットアップ**](https://github.com/Nevaseme/codex-lite-gui/releases/latest/download/CodexLite-Setup.exe) · [ポータブル ZIP](https://github.com/Nevaseme/codex-lite-gui/releases/latest/download/CodexLite-windows-x64-portable.zip) · [リリース一覧と SHA-256](https://github.com/Nevaseme/codex-lite-gui/releases)

1. Codex は `codex`、Gemini は Antigravity CLI の `agy` を用意し、使いたいサービスにログインします。
2. セットアップ後はスタートメニューの「Codex Lite」から起動します。ポータブル版は ZIP 全体を展開して `CodexLite.exe` を開きます。
3. 作業フォルダーとモデルを選び、依頼を送ります。

Windows のコード署名はありません。[インストール、起動時の更新、前の版への復元](docs/distribution.ja.md)をご覧ください。

## よく使う設定

| やりたいこと | 操作 |
|---|---|
| 起動時に使うサービスを選ぶ | 設定 → 一般 → 起動時のサービス |
| 画面を閉じた後も作業を続ける | 設定 → 一般 → 最後の画面を閉じたとき |
| 今使わないプロジェクトを隠す | プロジェクトを右クリックして休止。ファイルや会話は残ります |
| スマホから操作する | 表示 → スマートフォンを接続 |
| メモリ消費を確認する | 表示 → メモリ使用量 |

公式 Codex から会話を引き継ぐときは、先に公式側でその会話の作業を終えてください。プロジェクト一覧の変更は公式画面に即時反映されない場合があります。[公式版と併用する手順](docs/guide.ja.md#公式版と併用するとき)をご覧ください。

## ソースからビルドする

Rust MSVC、Visual Studio の C++ 開発環境、CMake、PowerShell 7 が必要です。

```powershell
./windows-lite/Build.ps1 -Jobs 2
./target/Lite/build/default/codex-lite-gui.exe
```

[操作・開発ガイド](docs/guide.ja.md) · [変更履歴](CHANGELOG.md) · [ベースとなった codex-gpui](https://github.com/i098/codex-gpui) · [MIT ライセンス](LICENSE)
