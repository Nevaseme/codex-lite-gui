# Codex Lite GUI

Windows 11 x64 向けの非公式クライアントです。Rust と GPUI で動作し、Codex と Gemini の会話を同じ画面で扱えます。

## はじめに

1. 使いたいサービスの CLI を用意してログインします。Codex は `codex`、Gemini は Antigravity CLI の `agy` を使います。
2. `codex-session.exe` と同じフォルダーの `codex-lite-gui.exe` を開きます。
3. 作業フォルダーと入力欄下のモデルを選び、依頼を送ります。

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
