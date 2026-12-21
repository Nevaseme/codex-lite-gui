# Windows での Codex Lite と T3 Code の比較

2026-12-22 に Lite v0.4.1 の実装と [T3 Code v0.1.17](https://github.com/pingdotgg/t3code/releases/tag/v0.1.17) の公開ソース・同梱資料を確認しました。Lite v0.5.0 で取り入れた点を併記します。T3 Code はこの PC にインストールしていません。

| 作業 | Lite v0.5.0 | T3 Code v0.1.17 |
|---|---|---|
| Windows でチャットする | Rust と GPUI で描画。内蔵ブラウザーのページを開くときに WebView2 を起動 | [デスクトップは Electron](https://github.com/pingdotgg/t3code/blob/v0.1.17/apps/desktop/package.json)。[Web やモバイルからも同じサーバーを利用](https://github.com/pingdotgg/t3code/blob/v0.1.17/docs/user/remote-access.md) |
| AI を選ぶ | モデル欄から Codex と Antigravity の Gemini を選択。Kiro は MCP 経由の連携 | [Claude Code、Codex、OpenCode、Antigravity、Kiro、Pi、汎用 ACP など](https://github.com/pingdotgg/t3code/tree/v0.1.17#readme) |
| 過去の会話を開く | Codex と Antigravity CLI の既存のローカル履歴に対応。本文が読める場合は実行用 CLI の起動を省略。Gemini CLI や IDE の全履歴が対象になるわけではない | [取り込み元の定義は Claude、Codex、Pi](https://github.com/pingdotgg/t3code/blob/v0.1.17/packages/contracts/src/agentSessions.ts#L5)。[Antigravity は T3 用の認証で利用](https://github.com/pingdotgg/t3code/blob/v0.1.17/docs/user/providers-antigravity.md) |
| AI を途中で変える | 同じフォルダーに新しい会話を作る。入力だけ、履歴を絞る、履歴全体から選べる | [同じスレッドで切り替え、実行結果の一部も選択。省いた履歴を後で参照できる](https://github.com/pingdotgg/t3code/blob/v0.1.17/docs/user/portable-handoffs.md) |
| 複数の AI に同じ課題を試す | 個別の会話で開始。Git worktree による分離と、モデルをまたぐ同時送信は別の機能 | [モデルを複数選択し、モデルごとに worktree を分けて実行](https://github.com/pingdotgg/t3code/blob/v0.1.17/docs/user/thread-sidebar.md)。[別のモデルや端末への委任にも対応](https://github.com/pingdotgg/t3code/blob/v0.1.17/docs/user/subagents.md) |
| スマホから操作する | ChatGPT アプリの Codex 接続を使用。公式アプリと同じ実行中の会話を同時に所有できない | [専用 iOS・Android アプリや Web からホストに接続](https://github.com/pingdotgg/t3code/blob/v0.1.17/docs/user/remote-access.md) |
| 操作対象 | Windows Background、UI Automation、対応範囲内の開いた Office 資料、ブラウザー内のページを操作 | [開発画面の注釈や操作録画、別端末へのブラウザー配信](https://github.com/pingdotgg/t3code/blob/v0.1.17/docs/user/browser.md) |
| リソースの確認 | Windows の専用 RAM の現在値と、観測した合計の最大時点の内訳。表示中のみ約 500 ms 間隔 | [CPU 時間、RSS、プロセス別の最大値などを診断](https://github.com/pingdotgg/t3code/blob/v0.1.17/apps/web/src/components/settings/ResourceTelemetryDiagnostics.tsx) |

## v0.5.0 に取り入れた点

- v0.4.1 では別の AI に渡す履歴が 256 KiB を超えると、今回の入力だけを送るか手で抜粋する必要がありました。「履歴を絞って送信」を追加し、最初の依頼と直近の会話を優先します。Lite は送る本文のバイト数で制限します。T3 の初期予算の既定値は推定 16,000 トークンです。単位が異なるので両者を直接比較できません。
- プロセス別診断を参考に、どの機能で RAM が増えたかを会話画面から確認できるようにしました。合計の最大時点で内訳をそろえます。計測中はプロセスのコマンドラインや会話内容を読みません。
- 省いた履歴を別の AI が後から自動で取得する機能は設けていません。履歴の送信範囲はユーザーが決めます。複数 AI の同時実行は、CLI の同時起動によるピーク増加と利用枠の消費があるので自動では行いません。

## 性能を比較するときの注意

T3 の RSS と Lite の専用 RAM は異なる指標です。速度やメモリの優劣を判断するには、同一 PC、モデル、推論強度、CLI、MCP、履歴、課題にそろえ、実行環境と補助プロセスも含めて同じ外部計測器で測る必要があります。Lite 各版の測定結果は [変更履歴](../CHANGELOG.md) にあります。
