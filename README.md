# Codex Lite GUI

Windows 11 x64 向けの軽量な Codex クライアント。Rust と GPUI で画面を描画し、既存の Codex CLI で会話を実行します。非公式の個人用開発版です。

## 使い方

1. 既存の Codex CLI にログインしたまま、PowerShell 7 で `./windows-lite/Build.ps1` を実行します。Rust と Visual Studio の C++ ビルド環境が必要です。
2. `target/windows-lite/codex-lite-gui.exe` を開き、作業フォルダーを選びます。`codex-session.exe` は同じ場所に置きます。
3. 設定の「General」で「最後の画面を閉じたとき」を選びます。

| 動作 | 画面 | 作業の継続 | 再開 |
|---|---|---|---|
| トレイ常駐 | 非表示 | 継続 | トレイのアイコン |
| バックエンドのみ（初期値） | GUIプロセス終了 | 継続 | アプリをもう一度起動 |
| 完全終了 | 終了 | 中断前に確認 | アプリをもう一度起動 |

バックエンドの状態は `./codex-session.exe status` で確認できます。画面を閉じた後の `./codex-session.exe quit` は処理中や承認待ちには終了を拒否します。OS起動時の自動起動は追加しません。

## Windows版の構成

- [Windowsシェルとの連携](crates/app/src/windows_lite.rs) がタスクトレイ、再表示、終了時の確認を担当します。
- [セッション管理](windows-lite/src/relay.rs) が同一ユーザーのローカルソケットを通じて複数の画面を一つの Codex App Server につなぎます。重複した応答を破棄し、再接続時は未回答の要求を引き渡します。
- [履歴の読み込み](crates/app/src/routes/thread.rs) は CLI 0.146 系の応答形式にも対応します。公式版との会話の引き継ぎは前の作業の完了後に行ってください。書き込み権の解放まで待つ場合があります。
- ログイン、MCP、スキルは従来の Codex 環境を利用します。既定の CLI が別の場所にある場合は `CODEX_BIN` に実行ファイルの絶対パスを指定します。Windows版専用のサイドバー変更は `.codex-lite-state.json` に分けています。

## スマホからの利用

ChatGPTアプリのリモート操作は既存のペアリングを維持しています。Rust版単独での接続は検証中です。公式アプリ経由で操作する場合は公式版を起動したままにします。

[スマホ用Web画面](windows-lite/src/mobile.rs)は明示的に有効化した場合に限り、Tailscale Serve経由で自分の端末1台から利用できます。実機試験中の機能です。既存のServe設定があれば自動変更しません。公式版の会話一覧や認証ファイルを公開しません。

```powershell
# ビルドしたフォルダーで、自分の端末名とIPを確認
./Mobile.ps1
# 対象のスマホと作業フォルダーを明示
./Mobile.ps1 -Phone <Tailscale-IP> -Folder <作業フォルダー>
```

表示されたHTTPSアドレスをスマホで開いて1時間有効のキーを入力します。専用の新しい会話を読み取り専用のサンドボックスで始めます。PCでの確認が必要な操作もあります。終了時はコンソールで Ctrl+C を押します。

## 検証

- バックエンドのテストは `cargo test --locked --release --manifest-path windows-lite/Cargo.toml` で実行します。
- [Windowsでの動作試験](windows-lite/tests/Windows.ps1)では一時プロファイルで終了動作を確認します。
- [メモリ計測](windows-lite/Measure.ps1)は専用ワーキングセット、プライベートコミット、共有GPUメモリを区別します。公式版との比較は同一条件で行い、ビルド中や空の履歴での値は参考扱いにします。通常時のメモリ半減は目標です。

## 出典

[i098/codex-gpui](https://github.com/i098/codex-gpui/tree/68213fc341df2b7e23b0693d96f3916ecc6497c1) をベースにしています。[元のREADME](README.upstream.md)・[MITライセンス](LICENSE)。上流の配布用ワークフローは無効にしています。
