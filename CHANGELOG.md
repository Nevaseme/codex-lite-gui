# Changelog

All notable changes to this project are in this file.
The format follows [Keep a Changelog 1.1.0](https://keepachangelog.com/en/1.1.0/).
Each release has a section below; `tools/version.sh MAJOR.MINOR.PATCH` adds it.

## [Unreleased]

## [0.10.0] - 2026-12-29

- Windows の「バックエンドのみ」で最後の画面を閉じると、稼働中のセッションをタスクトレイから操作できます。左クリックで再表示、右クリックで作業とスマートフォンの接続状況の確認、更新の確認、完全終了ができます。
- バックエンドのトレイからは処理中や確認待ちの作業を終了できません。トレイ専用のプロセスや定期通信は追加していません。

## [0.9.1] - 2026-12-29

- Windows 版の「設定 → プラグイン」で、インストール済みの一覧と起動方法を先に表示します。MCP、アプリ、スキルやアイコンの取得中も起動方法を選べます。
- 入力欄の `@` 候補とホームの接続済み一覧は、対応する CLI でインストール済みプラグインだけを取得します。未導入のプラグインは引き続き検索できます。
- 検索カタログの取り込み時にプラグイン情報の複製を避けます。設定画面の MCP 情報からは不要なツール定義を除き、認証状態とファイルを開くための情報を残します。

## [0.9.0] - 2026-12-29

- Windows のローカルプロジェクトを ID で選択します。同じフォルダーを別名で登録しても、指定したプロジェクトで新規会話を始められます。
- 会話の右クリックメニューからプロジェクト間を移動したり、所属を外したりできます。作業フォルダーやファイルは移動しません。
- プロジェクト内での会話のドラッグによる並べ替え、更新順への復帰、個別の折りたたみを追加しました。公式版で保存されたローカルプロジェクトの会話順も読み取ります。
- 公式版と Lite で別々のローカルプロジェクトを追加した場合に、両方の登録を保持して反映します。同じ登録の競合は保留します。CLI での初回読み込みと追加読み込みの会話順も統一しました。
- 最近の会話で「プロジェクトのチャット」を非表示にした場合も、移動・所属解除と複数ルートを考慮します。公式画面への反映は引き続き任意です。[操作方法](docs/guide.ja.md#プロジェクトの整理)

## [0.8.1] - 2026-12-26

- 日本語以外の Windows で管理用ショートカットの作成が失敗する問題を修正しました。インストール時に2件のショートカットの起動先と引数を読み戻して確認します。
- v0.8.0 は配布前の検証で停止したため、v0.8.1 が最初のセットアップ版です。

## [0.8.0] - 2026-12-26（タグのみ）

- Windows 11 x64 向けのユーザー別セットアップとポータブル ZIP を GitHub Releases で配布します。
- 「ヘルプ → 更新と復元」とスタートメニューから、起動時の自動更新の切り替え、手動更新、前のバージョンへの復元ができます。
- バージョンごとにファイルを分離し、ダウンロードと展開内容を検証します。更新処理が実行中の作業を強制終了することはありません。[配布ガイド](docs/distribution.ja.md)

## [0.7.0] - 2026-12-26

- プロジェクトの連続操作を順番に保存します。右クリックで上下に移動でき、ピン留めの境界を越えるドラッグで保存順だけが変わる問題を修正しました。
- プロジェクト見出しに更新ボタンと公式版への反映状況を追加しました。反映を有効にした場合は公式版の終了後に自動で再試行し、移動先の削除や会話の所属変更と競合した場合は保留します。
- Windows の画面操作で、少し遅れて現れる結果を操作の繰り返しなしで確認します。[試験記録](windows-lite/verification/v0.7.0/README.md)

## [0.6.1] - 2026-12-24

- 長いプロファイルパスでの二重起動と、ハードリンクを作れない環境でのダウンロード保存を修正しました。
- レビューの対象リポジトリとプロジェクトの固定操作に、サイドバーと同じ所属情報と ID を使います。公式版への反映時はドライブと共有フォルダーのパス表記を照合し、対応が曖昧な場合は変更を保留します。
- Windows の Git、Python、リリースビルドでのレイアウト試験を修正しました。詳細な使い方を[操作・開発ガイド](docs/guide.ja.md)に移しました。[試験記録](windows-lite/verification/v0.6.1/README.md)

## [0.6.0] - 2026-12-23

- Windows のプロジェクト一覧で複数のルート、会話の移動、並び順の共有と独立管理、休止に対応しました。
- 公式アプリを閉じてからローカルの変更を反映する設定を追加しました。初期状態はオフです。[検証記録](windows-lite/verification/v0.6.0/README.md)

## [0.5.0] - 2026-12-22

### 履歴の引き継ぎとメモリ表示
- [T3 Code v0.1.17 との比較](docs/t3-code-comparison.md)をもとに、Codex と Gemini の切り替え時に「履歴を絞って送信」を追加しました。元の会話と今回の依頼はそのままに、渡す履歴だけを 16 KiB 以内に収めます。履歴全体の送信と、今回の入力だけを送る方法も残しています。
- 「表示」またはプロフィールの「メモリ使用量」で、画面、バックエンド、Codex、Gemini、その他の専用 RAM を調べられます。合計が最大だった時点の内訳を記録し、パネルを閉じると計測を終了します。

### Windows での検証
- 実際の画面から模擬の Codex と Gemini を両方向に切り替えました。同じ日本語と絵文字の長い履歴を使い、Gemini 側で受け取るプロンプトの UTF-8 バイト数を測りました。v0.4.1 と v0.5.0 の全文送信はともに 210,271 バイト、v0.5.0 の絞り込みは 16,584 バイトで 92.1% 減りました。引用前後の説明と今回の依頼を含みます。別の 256 KiB 超の試験でも最初の依頼と直近の回答を確認しました。
- キャンセル後の下書き復元、履歴なしの送信、再起動後の Gemini の同じ会話の再開、メモリ表示の開閉とリセットも確認しました。試験用セッションはパネルで 0.8 MiB、別の方法による専用ページの集計で 0.723 MiB でした。
- 次の値は同じ PC で計測パネルを閉じ、模擬履歴をローカル表示した状態の専用 RAM です。Codex は 40 往復、Gemini は 1 往復で、比較は同一サービスのバージョン間に限ります。表示後の 2 秒間のピークを 3 回ずつ測定しました。v0.5.0 の Codex で画面の表示完了を確認できなかった 1 回は除外し、再測定しました。

| 履歴 | v0.4.1 各回のピーク（MiB） | v0.5.0 各回のピーク（MiB） | 最大値の変化（MiB） |
|---|---|---|---|
| Codex | 60.26 / 60.05 / 59.31 | 60.15 / 60.18 / 59.35 | 60.26 → 60.18 |
| Gemini | 58.07 / 58.41 / 58.42 | 58.34 / 58.24 / 58.19 | 58.42 → 58.34 |

閲覧時の差は試行間のばらつきの範囲でした。実モデルのトークン数、推論中のメモリと速度、T3 Code の実機性能は今回計測していません。

## [0.4.1] - 2026-12-22

### 起動・会話
- Windows で空の入力欄をクリックした時点から、選択中の実行環境を準備します。自動フォーカス、履歴の表示、別の入力フォームではこの処理を行いません。
- Gemini の新規会話で ACP の対応状況を確認し、未使用の作業パスに限定した一覧照会で初期化を先行します。送信が待機中なら会話作成を優先します。再開時は本文の二重転送を減らし、Go の GC とメモリ目標を Lite の子プロセス単位で指定します。
- Codex はバックエンドの起動時に表示中の入力欄のフックだけを照会します。アカウントの認証要否が欠落したキャッシュでホーム画面が使えなくなる問題を修正しました。
- 既存の Context7 キーを利用する Windows 用 Rust 中継と、未導入ツールの自動提案を止めるオプションを追加しました。個別に指定でき、標準ではどちらも接続方法を変更しません。対象構成と戻し方は README を参照してください。

### Windows 11 x64 での確認
- 手元の PC で空の試験フォルダーから新規会話を開始し、ツール不要の同じ数表作成を依頼しました。Codex CLI 0.179.0 では GPT-6.2 Sol low、Antigravity 1.6.1 では Gemini Hydrogen low を使いました。
- 初文字から応答完了までの各時点で GUI、バックエンド、CLI、補助プロセスの専用ワーキングセットを合計し、最大値を取得しました。サンプリング間隔の中央値は約31 ms です。計測用中継、共有ページ、GPU は除外しました。コミットは専用 RAM と別に集計しています。短い試験での観測値であり、長文やツール利用時の上限を示しません。
- Enter から最初の `turn/start` または `session/prompt` の中継までを送信待ち、最初の応答本文が中継に着くまでを初回応答とします。送信待ちには CLI 内部の処理やモデル通信の時間を含みません。モデル通信は初回応答と完了時間に含まれます。
- v0.4.0 は通常設定です。v0.4.1 は Context7 軽量接続を有効、未導入ツールの自動提案を無効にしました。Codex 3回のうち先の2回は設定スイッチ追加前に同じ CLI オプションで、最後の1回は設定画面を含むビルドで測定しました。設定画面追加後の Codex はピーク 294.5 MiB、送信待ち 2,086 ms、初回応答 5,408 ms でした。Gemini の3回はすべて設定画面追加後です。

| 項目 | Codex v0.4.0 | Codex v0.4.1 | Gemini v0.4.0 | Gemini v0.4.1 |
|---|---:|---:|---:|---:|
| 専用 RAM 最大（MiB） | 711.8 | 314.8 | 337.1 | 308.1 |
| 各試行のピーク（MiB） | 706.5 / 699.5 / 711.8 | 314.8 / 311.7 / 294.5 | 306.0 / 335.3 / 337.1 | 308.1 / 268.2 / 267.4 |
| ピーク中央値（MiB） | 706.5 | 311.7 | 335.3 | 268.2 |
| 応答本文の受信開始後の最大（MiB） | 271.5 | 267.7 | 236.3 | 197.7 |
| コミット最大（MiB） | 791.8 | 379.2 | 537.3 | 514.0 |
| 初文字から CLI へ渡すまでの中央値（ms） | 2,700 | 724 | 2,641 | 2,913 |
| Enter から CLI へ渡すまでの中央値（ms） | 2,637 | 661 | 2,580 | 2,838 |
| Enter から初回応答の中央値（ms） | 7,635 | 3,676 | 7,170 | 6,538 |
| Enter から完了の中央値（ms） | 11,370 | 7,591 | 8,206 | 7,426 |

- 全体の最大値を記録した各時点で、Codex CLI は 600.1 → 148.2 MiB、GUI は 78.8 → 131.9 MiB、残りは約33 → 35 MiB でした。最大になる時刻が変わるため GUI 単体の最大値も調べ、158.5 → 132.2 MiB でした。Context7 の変更だけの途中試験では全体 741.5 MiB となり、CLI の未導入ツール提案が約205.5 MiB のカタログを読む処理も切り分けました。テスト用 CLI の導入済み一覧は提案のオン・オフとも44件で、ID 差分は0件でした。
- Gemini の全体最大時、agy は 123.4 → 89.7 MiB、GUI は 78.3 → 65.8 MiB、Node と cmd は 133.6 → 150.0 MiB でした。クリックなしで起動直後に貼り付けて即送信する試験では、送信待ちが中央値で 258 ms 延びました。v0.4.1 の最長は 3,786 ms です。3回とも先読み用の余分な一覧照会はなく、アカウント設定を含む ACP の会話作成に約 2.1〜2.9 秒かかりました。通信時間にばらつきがあり、初回応答までの差のすべてを Lite の効果とは見なせません。
- 入力欄をクリックし、約 3.5 秒後に同じ文章を挿入してすぐ Enter を押す別試験では、モデルに渡す直前で中継を停止しました。Enter から中継まで Gemini は各3回の中央値で 2,491 → 271 ms、Codex は各1回で 3,437 → 149 ms でした。クリックからの待ち時間はこの数値に含みません。先読みが始まると入力前でもメモリは増えます。
- 閲覧中は同一の模擬会話を開いて2秒間の専用 RAM 最大値を各1回測りました。Codex は40往復中の直近20件の表示で 60.06 → 59.93 MiB、Gemini は2往復で 58.55 → 59.27 MiB でした。どちらも CLI は起動しませんでした。53 MiB は努力目標です。
- 「設定」→「一般」の「未導入ツールの自動提案」でオフ・オン・オフを保存し、再起動後も操作できることを確認しました。バックエンド単独でも設定がオフ、オン、未設定の3通りで起動引数を照合しました。Context7 は公式サービスでライブラリ検索と CLI 経由のドキュメント照会を確認しました。

## [0.4.0] - 2026-12-22

### Windows 版 Codex Lite
- 完了した Codex と Gemini の会話をローカルから読み取り専用で開きます。Codex のターン索引、JSONL、Zstd 圧縮履歴、Antigravity CLI 1.6.1 の SQLite テキストに対応しました。未対応の形式では CLI からの読み込みを試みます。
- 最新の20ターンから表示し、上へスクロールすると続きを読み込みます。画面から離れたツール画像は必要なときに再描画します。Windows の空きメモリが少ない場合は先読み範囲を縮めます。
- 入力開始時に選択中のサービスを準備し、送信時にその結果を再利用します。設定変更や手動インポート、接続済みのセッションなどには引き続き CLI を使います。未送信の下書きは先読みに使いません。
- 履歴一覧はデータベースや書き込みログの更新を検知して読み直します。モデル一覧と利用状況を期限付きで保存し、実行環境に接続したら更新します。
- アイドル時は標準で120秒後から実行環境の解放を試みます。Codex CLI 0.179.0 で購読解除が完了しても会話がメモリに残る場合は、実行状況、権限確認、スマホ接続や他の画面の有無などを再確認します。

### Windows 11 x64 での確認
- CLI を呼べない試験で Codex の40ターンを20件ずつ重複なく読み、Gemini の試験会話2往復分のテキストを照合しました。待機時間を短縮した再開試験では、Codex の自動終了後も同じ会話に2件目の送信が記録されました。
- このPCで v0.3.0 と v0.4.0 を交互に起動しました。専用ワーキングセットは GUI、セッション管理、Codex、Antigravity を各試行で合計した中央値です。共有ページ、GPU、モデルのメモリ、外部サービスの応答時間は含みません。
- 各3回、完了済みの同じ2往復を表示して7秒後に測定しました。Codex は 111.65 → 63.27 MiB、起動から本文表示まで 2,210 → 388 ms。Gemini は 187.23 → 59.50 MiB、会話クリックから本文表示まで 5,248 → 168 ms。53 MiB の努力目標までの差はそれぞれ 10.27、6.50 MiB です。
- 新規ホームは 63.00 → 48.85 MiB、ローカルの試験応答から1.4秒後は 78.56 → 79.26 MiB でした（各6回）。後者は実行中のピーク値ではありません。
- Codex CLI 0.179.0 のローカル HTTP 試験では、入力開始からリクエストを受け取るまでの中央値は、2.5秒入力で 2,811 → 2,842 ms、即送信で 362 → 806 ms。Enter 以降はそれぞれ 303 → 333 ms、320 → 752 ms でした。各3回で、即送信は入力から約50 ms後に Enter を押す条件です。実際の推論は含みません。再現には `windows-lite/tests/ProjectLayout.ps1` の `-SendDelayMs 2500` と `-SendDelayMs 35` を使います。
- Gemini は実際の `agy acp` で試験会話を復元し、`session/prompt` を PC 内の計測器で受け止めました。各3回の中央値で入力開始から送信までは、即送信が 96 → 2,670 ms、2.5秒入力が 2,567 → 2,673 ms、6秒入力が 6,090 → 6,075 ms。Enter 以降はそれぞれ 39 → 2,598 ms、40 → 153 ms、65 → 53 ms。2.5秒入力の v0.4.0 は 42～1,509 ms とばらつきがありました。
- 同じ Gemini 送信試験で「クリックから表示」「表示後の固定待ち1.4秒」「入力開始から送信」の合計を各回で算出した中央値は、即送信で 4.04 → 4.19 秒、2.5秒入力で 6.91 → 4.24 秒、6秒入力で 10.49 → 7.63 秒です。この試験には計測器を挟んでおり、上の閲覧専用試験と計測条件が異なります。
- 放置の比較では待機設定を両版とも8秒に短縮し、Codex のローカル試験応答から約20秒後に測りました。各1回で 78.73 → 59.37 MiB。v0.4.0 は GUI のみになり、再び入力を始めて2.5秒後に Enter を押すと 153 ms 後に送信されました。同じ会話に2件の完了記録がありました。v0.4.0 での再試験には `-SendDelayMs 2500 -CheckIdle -ResumeTest` を使います。

## [0.3.0] - 2026-12-21

### Windows 版 Codex Lite
- Antigravity CLI のローカル会話を起動時と一覧更新時に自動で表示します。v0.2.0 より前の会話も、対象の CLI が保存していればフォルダーを選ばずに開けます。
- 読み取り専用の一覧照合をバックグラウンドで実行します。本文は会話を選択したときに元のセッションから取得します。Lite の履歴と同じ会話 ID がある場合はモデルと推論強度を残します。
- Windows のアクセシビリティ機能からサイドバーの会話名を認識できるようにしました。

### Windows 11 x64 での確認
- Antigravity CLI 1.6.1 が返した一覧と自動取得した一覧を照合し、全6件の ID が一致しました。実測1回で一覧の照合は約6ミリ秒でした。本文取得は0件で、テスト用の会話を指定すると2往復分の本文を復元できました。
- 通常起動と Gemini 専用起動の両方で、Lite に取り込んだことのない模擬会話をタイトルから開き、同じ会話に追加送信できました。再起動時のモデルと推論強度、Codex と Gemini の双方向の引き継ぎも確認しました。

## [0.2.0] - 2026-12-21

### Windows 版 Codex Lite
- Gemini の会話を終了後もサイドバーから開き、同じ会話に続けて送れるようにしました。作業フォルダーを指定して、以前の会話を取り込めます。
- 一覧に必要な情報だけを PC に記録し、本文は選んだときに Antigravity から取得します。前回のモデルと推論強度を再確認し、確認できなければ送信を止めます。
- モデル欄から Codex と Gemini を切り替えられます。送信先を変えるときは、過去のテキストを引き継ぐか、今回の入力だけを渡すかを選べます。
- GitHub のタグとアプリ内のバージョン表記を統一しました。PC では同じ場所から起動できます。

### Windows 11 x64 での確認
- 実際の Antigravity CLI で Gemini Hydrogen（低）のテスト会話を作成し、Lite を終了してから同じ会話を開きました。前の回答を繰り返すように依頼すると、同じ会話 ID で元の回答が返りました。
- 模擬環境で Gemini 専用起動時の再開、Codex との双方向の引き継ぎ、キャンセル、履歴を含めない送信を確認しました。
- 同じホーム画面で GUI とセッション管理の専用常駐メモリ合計を各2回測定しました。平均は v0.1.5（4a3d6ed）で 49.83 MiB、v0.2.0 で 49.82 MiB でした。ウィンドウ検出まではそれぞれ平均 523 ms、461 ms でした。サンプルが少なく、起動速度の改善を判断するには不十分です。CLI の推論中や会話表示中の値は含みません。

## Upstream GPUI changes before the Windows fork

### Added
- Settings ▸ Agreements for ChatGPT for Healthcare workspaces: view the OpenAI Services Agreement, and agree to the Business Associate Agreement in a HIPAA-eligible workspace. Settings ▸ Account shows the Medical credentials form (NPI, degree, license state and number, CME eligibility) when the account has a CME profile (#1056).
- Settings ▸ Cloud computer: view and delete the cloud browser's saved cookies by site or host, clear all of them, and delete its passkeys. Open it with `codex://settings/cloud-computer`; the settings list still hides it, as in the original (#1053).
- The thread header has a Share button between the chat actions and the summary button, as in Codex 26.1120. It shares the open chat, the same as Share in the chat actions menu (#1661).

### Changed
- Settings follows Codex 26.1120: the nav groups are Account, App, Data & Privacy and Integrations, the General page is one flat list with a subtitle, and switches are black and white (#1638).

### Fixed
- The Recents `Chat sidebar options` menu matches Codex 26.1120: a sliders button opens it, `Sort by` replaces `Sort chats by` and shows an icon per order, and `Show` is a submenu with `Project chats` (#1663).
- The rail Scheduled button shows a calendar with a check mark, and the sidebar `Your dot` row shows a radio dot, as in Codex 26.1120 (#1667).
- Window chrome matches Codex 26.1120: no top bar strip or inset main card, a 46 px titlebar, and the sidebar toggle with chevron Back and Forward in the sidebar's top row (#1662).
- Start WebRTC voice chat with the realtime protocol that AVAS requires (#875, #908).
- The macOS browser's link context menu no longer lists Back, Forward and Reload, as in the original. Those items show only off a link (#833).
- The Changes panel header matches Codex 26.1120: Show files sits in its own control group, and the file header uses the new Open in icon (#1639).
- The profile menu matches Codex 26.1120: the account name with its initial is the header, then Usage with the percent left, Show Pet, Personalization and Settings. Add account and Open config.toml are gone (#1664).

### Security
- Releases sign their update feeds with new keys. A Linux AppImage of 0.1.5 or earlier rejects the next update: download the new AppImage once by hand. macOS copies update as before.

## [0.1.5] - 2026-11-24

### Added
- Start a chat on a connected computer from `Work in` → `Remote`. The sidebar shows remote projects by computer and connection status (#971).
- On macOS, the artifact tab updates spreadsheets and presentations during a turn when connected to a local Artifact Session host (#1567).
- Create regular and draft merge requests from a GitLab.com repository with `glab` (#961).
- Windows MSIX builds with a configured update feed can check for updates, download a verified package, and install it on restart (#852).
- Settings ▸ Browser: choose whether to include screenshots with all browser annotations or only with drag selections (#931).
- Save files from the macOS built-in browser to Downloads. Open Settings ▸ Browser ▸ Download history to view or clear the records without deleting the files (#1563).
- Voice chat uses the microphone and speakers through WebRTC. Before, voice chat accepted and returned only text (#908).
- Install configured plugins after the onboarding role step. After setup, select Manage on the Plugins installed notice to open the role's plugin category (#1559).
- Add the macOS onboarding switches for Computer use and Computer history. They install the bundled Computer use plugin, request macOS permissions, and turn on Computer history with Memories (#1560).
- In the macOS in-app browser, allow or block sites that ask to start or toggle annotation mode (#837).
- On macOS, render MCP App widgets from completed tool calls inside the thread (#909).
- On macOS, open an inline MCP App in a named side tab. Close the tab to return the app to the thread (#953).
- Mini shows task creation and progress from an active voice chat (#875).
- Customize the Explore sidebar, pin or unpin native destinations and Security Cloud, and keep the rail order between sessions (#985).
- In the macOS in-app browser, select an element, an area, or text and add a comment. Hold Space to use the page. When multi-select is enabled, hold Shift to add another selection (#836).
- The macOS in-app browser adds page hooks for annotation: document-start scripts, page messages, and PNG capture of a page region (#832).
- The in-app browser's page context menu adds `Open in new window` on a link and `Inspect`, which opens the Web Inspector, after `Reload`. Before, the menu had neither item (#833).
- Settings ▸ Browser: a `Browsing history` row opens the built-in browser's history, with search, the `All`/`Agent`/`Other` filter, per-row and selection removal and `Clear browsing data`. The app records each page the built-in browser commits to `browsing-history.json`. Before, the page had no history (#1562).
- Open a browser page's `target=_blank` and `window.open` requests in a new browser tab (#831).
- Side tab right-click menu: `Close other tabs` and `Close tabs to the right`; closed tabs can be reopened with `⌘⇧T` (#839).
- Add the onboarding capabilities step with its `Local files` row: it asks for access to `Desktop`, `Documents` and `Downloads` in order, shows `Setting up…` while the request runs, `Setup incomplete` with `Retry` when a folder stays closed, and goes on to the app with `Continue` or `Skip`. Before, onboarding went straight from the role step to the app (#994).
- Add the onboarding starter-task step (`Start with a simple task to see how it works:`) between the role or import step and the capabilities step. It shows the account's starter tasks from `GET /onboarding/recommendations`, or the bundled tasks when the backend has none. `Leave a note on my Desktop` writes `Note from ChatGPT.txt` to the Desktop, and a plugin task runs as the first turn after setup (#1558).
- Show the thread goal above the composer, set a goal with the Goal mode, and mark the final response when the goal completes (#868).
- ChatGPT mode: a send from the Chat home starts a ChatGPT conversation and streams the reply into the conversation view; a follow-up continues the same conversation. Before, the send started a local Codex thread (#1529).
- ChatGPT mode: a send from the Work home starts a ChatGPT Work conversation (`conversation_origin: "tpp"`). Before, the send started a local Codex thread (#1530).
- ChatGPT mode: the Chat composer loads the account's ChatGPT model list (`GET /models`) and shows the default model's label on the `Select ChatGPT model` trigger, with the `Thinking effort` tooltip. A failed load keeps the `Could not load ChatGPT models` state (#1541).
- ChatGPT mode: the `Select ChatGPT model` trigger opens the account's version list; a click on a version selects it, puts a check on it and shows its label on the trigger (#1542).
- ChatGPT mode: the Chat composer's `/` menu has the `Model` command (`Change from {model}`); its submenu lists the account's model options with a check on the selection, and a pick changes the selection (#1545).
- ChatGPT mode: when the account has internal models, the `Select ChatGPT model` list ends with the `Internal models` submenu: a search field, the models whose title or slug matches, else `No internal models found`; a pick selects the model (#1543).
- ChatGPT mode: a model that reached its limit in a Chat conversation (`conversation_detail_metadata`'s `model_limits`) disables its row in the `Select ChatGPT model` list and the `Internal models` submenu, with the original's tooltip (`Limit reached. Try again after …`) (#1544).
- ChatGPT mode: a Chat turn sends the selected model and its thinking effort in the `/f/conversation` body (`model`, `thinking_effort`). Before, every Chat turn sent `auto` (#1546).
- Rail `Space`: the landing shows the account's private Pages under the Spaces, from `GET /pages?surface=private`, newest `last_used_at` first, with the load-error retry and the empty state. Create page and its `Create pages in Space` templates are tracked in #1595 (#979).
- Rail `Space`: the landing has the page list's tab bar between the Space cards and the list. `Suggested` shows the newest 12 Pages and `Pages` the loaded list; `All`, `Pinned`, `Files` and `Sites` show disabled until their own sources load. A row's icon takes the `document_type` tint, and a hovered row clears its divider and the divider above it (#1598).
### Fixed
- Stop the app from trying to open its own executable when it starts from an absolute path (#1575).
- Show installed plugin logos in the Customize sidebar, with theme-aware images and app icons when no plugin logo is available (#1505).
- Parity gate: the Mac run prints the free space and removes the `/tmp/cgx-parity.*` scratch directories an earlier run left behind, so it no longer fails with `No space left on device`.
- ChatGPT mode: the Chat composer shows the `Select ChatGPT model` picker in its `Could not load ChatGPT models` state, not the Codex model and effort control (#1524).
- ChatGPT mode: a Work send gets a reply. It sends the Work model `gpt-5.6-luna`, as the original does; before, the backend refused the `auto` model with 422 `conversation_model_origin_mismatch` (#1534).
- ChatGPT mode: the composer under a ChatGPT conversation is the composer of its home: `Ask ChatGPT` with the Chat controls, or `Work with ChatGPT`. Before, it showed `Work with Codex` with the Codex controls (#1538).
- ChatGPT mode: the Chat composer's `/` menu lists only the ChatGPT commands (`Model`). Before, it also listed the Codex commands, such as `Code review`, `Thread memory` and `Plan mode`, and the Codex skills (#1550).

### Security
- Update `rusqlite` to 0.41 (bundled SQLite fix, RUSTSEC-2026-0459), `pulldown-cmark`, `rustls-webpki`, `webpki-roots`, `rustix` and `heapless` to their patched releases.
- Update `url` to 2.5.9 to fix RUSTSEC-2026-0592, a stack overflow on nested `blob:` URLs.

## [0.1.4] - 2026-11-13

### Fixed
- Keep ChatGPT chats out of the sidebar's Codex `Recents` list (#1491).
- Release workflow: re-run a tag, find the macOS signing identity, and fix the Windows upload shell (#1489).

## [0.1.3] - 2026-11-12

### Added
- Parity gate: dark rows render with the original app's dark neutrals, because the dark references come from the original; the shipped theme keeps the darker dark neutrals (#1481). Closes #1484.
- License the repository under MIT: add `LICENSE` and `CODE_OF_CONDUCT.md`, and set `license = "MIT"` in the workspace manifest.
- Show the composer's `Review hooks` button when hooks of the chat's folder need approval. The button opens the `Review hooks` dialog, which allows all or the selected hooks. Before, these hooks failed with `hook approval required` and the app showed no prompt.

### Fixed
- Darken the dark-mode window, main panel and sidebar a little, and let more of the macOS window material show through the sidebar. Light mode does not change. This is an intended difference from the original app.
- Open Settings in the main window when Mini or the hotkey window has focus, and from windows without a Settings page (About, plan summary). Before, `⌘,` and `Codex ▸ Settings…` did nothing there.
- Keep every Changes file card at the width of the panel. A long diff line now scrolls inside its own card; before, the whole file list scrolled sideways, which clipped the other cards on the left and left blank space on the right.
- Match the side panel's `New tab` page to the original: rows on a soft fill in a two-column grid, the original icons and shortcut chips, a `Side chat` row, and the original row order. `Terminal` now opens a side tab, and its `…` menu holds `Open bottom terminal`.
- Make the composer effort slider follow a drag stop by stop, and fill the track with the original's blue-to-purple gradient at the Ultra stop, with a purple effort label. Paint the Speed bolt in the toggle's color (gray for Standard, blue for a speed, purple at Ultra) and show the outline, filled or double bolt for Standard, Fast and Ultrafast, as the original does.
- Stop the Customize sidebar from lagging with many installed plugins. A hover or scroll in the sidebar now renders the sidebar again, not the whole Plugins or Skills page.
- Let the thread show through the 32 px fade above the composer, as in the original. Before, the fade painted a solid bar that cut off the transcript and the `Scroll to bottom` button above the composer.

## [0.1.2] - 2026-11-08

### Added
- Build and test the app on Windows (`x86_64-pc-windows-msvc`) in CI. Read the home directory from `USERPROFILE` when `HOME` is unset, run the app-tools socket through `uds_windows`, remove worktrees from the main checkout, and keep the single-instance message from being lost.
- Publish the macOS arm64 zip and a `.dmg` with each release, built on the self-hosted Apple-silicon runner (replaces the universal zip).
- Add a Performance section to the README with measured start time, memory, CPU, size and scroll figures against the original Codex app.
- Add a Performance section to the README with start time, memory, CPU and size figures against the original Codex app, re-measured with n=5 interleaved runs and split by thread state. `tools/bench/run.sh` reproduces the start, memory and CPU rows on a Mac.
- Add `Files`, `Plugins` and the run-location button to the Work home rail. `Files` lists the recent Library files (`POST /files/library`), searches them by name after a 300 ms debounce, and attaches a picked file (45 MiB at most) to the composer. `Plugins` lists the connected plugins (`plugin/list`), inserts or removes their mention chips, and opens the plugin directory from `Connect plugins` ▸ `Browse all plugins`. The run-location menu (`Where should this chat run?`) keeps Work on this computer; `In the cloud` is disabled.
- Add `Browse all` to the Work home `Files` menu. It opens the `Add from Library` dialog: search the Library (up to 50 files), switch between list and grid, `Upload files`, pick files (`{count} selected`) and `Add to chat`. It has loading, `Unable to load Library files` with `Retry`, `No recent files yet` and `No matching files` states.
- Show the green `Awaiting approval` pill and the blue dot on a sidebar chat row while its thread waits for an approval (`thread/status/changed` with the `waitingOnApproval` active flag); both go when the flag clears or the thread goes idle.
- Open a thread's latest plan in its own window (the original's `/plan-summary` page): Command-click Thread summary ▸ `Plan`. The window draws the plan with the thread's markdown in a `Plan` card; a plain click still opens the `Plan` side panel tab.
- Add `Files`, `Plugins` and the run-location button to the Work home rail. `Files` lists the recent Library files (`POST /files/library`), searches them by name after a 300 ms debounce, and attaches a picked file (45 MiB at most) to the composer. `Plugins` lists the connected plugins (`plugin/list`), inserts or removes their mention chips, and opens the plugin directory from `Connect plugins` ▸ `Browse all plugins`. The run-location menu (`Where should this chat run?`) keeps Work on this computer; `In the cloud` is disabled.
- Read `configRequirements/read` and disable the permission options that `requirements.toml` or `config.toml` do not allow, with the original's tooltips, and show `Managed` when no option is allowed.
- Show the original's `This request requires additional safety checks, which can take extra time.` line under a running turn when the app-server sends `autoApprovalReview/strictReviewRequired`; it goes away when the turn ends.
- Open a chat's scheduled task card in a side panel tab, as the original's automation tab does: a suggestion shows `Cancel` and `Create scheduled task` (`Apply changes` for an update of an existing task), and a saved task stays in the tab with `Save` and `Open settings`, which opens the task on the Automations page.
- Open a file link to an artifact (`.pdf`, `.tex`, `.csv`, `.tsv`, `.ipynb`, `.docx`, `.pptx`, `.xlsx`) in its own artifact tab, as the original's `artifact` tab kind does. On a PDF there, drag a region or click a point to annotate the page, then send the annotations with Send or Cmd+Enter as one `artifact-direct-comment` turn. Office files show `This document type cannot be viewed here yet`.
- Open a thread's pull request in a `PR #n` side panel tab from the branch actions' `View PR` (`Open in GitHub` still opens the browser). The tab shows the GitHub detail: status, branch, reviewers, comments, checks, description and code changes. It also offers `Ready for review`, `Convert to draft` or `Reopen`, which run `gh pr ready`, `gh pr ready --undo` or `gh pr reopen` through app-server `process/spawn`.
- Edit files in the Files tab: double-click a line to edit at that line. Edits save to disk 3 s after they start or on `⌘S` through the host's `write-file`, which refuses to overwrite a file that changed on disk since it was read (`Could not save file`). Closing a tab saves first; a failed save asks `Discard file changes?` (`Continue viewing` / `Discard changes`). A text file over 10 MiB opens read-only with `Large file opened read-only`.
- Open the `Your dot` page from the sidebar: the app reads `/accounts/check` and opens an available dot on ChatGPT. Otherwise the page shows `Couldn't load your dot` with `Try again`, as the desktop original does. The sidebar hides `Your dot` when the account check reports no dot.
- Turn on annotation mode in the in-app browser with the `Annotate` button or `⌘⇧.`. A toolbar under the page shows `Annotating · N`, sends the pending browser annotations as one turn, discards them after `Discard all pending annotations?`, or leaves the mode and keeps them.
- Open the native `/profile` page from Settings ▸ `Profile` and the command menu. It reads `GET /profiles/me/page` and shows the avatar, name, `@username` and bio, the stats strip, the `Token activity` chart (`Daily`, `Weekly`, `Cumulative`), `Top plugins` and `Insights`, with the original's unavailable and `Retry` states.
- Add the Library to Space: `Files` opens `Space › Library` with the `All`, `Folders` and `Favorites` tabs from `/files/library/nodes` and `/files/library/favorites`. Folder rows open the folder, and the breadcrumbs go back. `Add to Favorites` / `Remove from Favorites` and `Delete` (to Trash) act on file rows. `Trash` lists the trashed files with `Restore` and `Empty file trash` (after `Delete forever?`).
- Open a terminal on a cloud environment setup page: it runs a login shell in the thread's environment on the durable app-server (`command/exec` with a pseudo-terminal, `command/exec/write`, `command/exec/terminate`), in the directory `environment/info` reports. It shows the original's `Waiting for environment…`, `Opening terminal…`, `Connecting…`, `Input may be incomplete` and `Environment changed` (`New terminal`) states. A lost connection opens a fresh shell after 1, 2 and 4 s (`Reconnecting…`), then shows `Couldn’t reconnect`; that state and `Shell exited` offer `Retry`.

### Fixed
- Keep a fast scroll smooth in a thread that shows the branch summary, git phase or worktree status row above its turns. Before, each turn saved the size of the row before it, so off-screen turns stood in at the wrong height and the view jumped or went blank.

## [0.1.1] - 2026-11-06

### Added
- Start a cloud task from Home's `Cloud` mode with no saved environment: the project's tracked and untracked files, uncommitted edits included, are packed into a tarball and uploaded through `/wham/worktree_snapshots/upload_url` and `finish_upload`, and `POST /wham/tasks` starts from that `local_worktree` snapshot. Local files and the Git index are only read; a failed step restores the draft.
- List the current thread's enabled, callable connectors in composer mentions and insert their `app://` links.
- Open the Projects page from the Explore menu (`/projects`): the app-server's projects (`project/list`) with `Search projects`, the `Name` and `Updated` sort, `Create`, `Edit project` (`project/update`), `Start new chat in project`, and the empty, no-match and load-error states.
- Search the Plugins directory through the server: typing in the search box sends the original's `plugin/search` (`searchTerm`, `scope`, `cwds`, `limit` 50) after its 200 ms debounce, shows the returned catalog cards, and loads the next page from `See more` with the server's `nextCursor`; a server without the method keeps the local filter and reports the error.
- Add the Settings ▸ Mini & Pets page (also `codex://pets/install`): Show or Hide mini, a preview of the chosen pet over the Mini bar, a Customize dialog with the pet size slider (80–224, Reset to 112), and a My pets grid with None, the bundled pets and custom pets from `$CODEX_HOME/pets`, plus Refresh and Create pet (installs and enables the Hatch Pet skill and starts a chat with it).
- Add the Settings ▸ Code Review page (also `codex://settings/code-review`) on the ChatGPT backend's `/wham/settings` review service: personal automatic review, trigger, exhaustive review and credits, Security review preferences, the repository list with search and paging, and each repository's review, security review, threat model, path rules and AGENTS.md link.
- Browse a connected SSH host's folders when adding a folder to a remote project in `File > New Project...`: `Add` with an empty path lists the host's folders (`fs/readDirectory`), and `Choose` adds the folder.
- Open the local environment editor from `codex://settings/local-environments/create?workspaceRoot=…&configPath=…`, as the original `local-environments/create` route does: Settings ▸ Worktrees ▸ Environments opens with the new environment editor for that project.
- Add `Disable Git-based diffs` to Settings ▸ Git: with it on, the Changes panel shows only `Last Turn`, hides `View branch diff`, and runs no git repository discovery (`git-review-mode` = `last-turn-only`).
- Search settings rows: the Settings search lists matching row titles and descriptions under `Matching settings` and opens their page, and a `Clear settings search` button clears the query.
- Show `Hook stats` in a finished turn's actions when hooks ran (`hook/started`, `hook/completed`): the dialog counts runs, blocked and failed runs, and lists each run's status, event and source, opening to its status message and output.
- Show each turn's hook runs inside its turn (`hook/started`, `hook/completed`): a `Running <event> hook` row becomes `Ran <event> hook` when the run completes, with its status message and output under it; another thread's hook runs stay out.
- Sign in through an enterprise gateway with its native OAuth handoff, completion status, and cancellation flow.
- Open any settings page from `codex://settings/<slug>` links (`git-settings`, `mcp-settings`, `hooks-settings`, `agent`, `local-environments` and the rest of the original slugs, plus the `work-settings` and usage-tab aliases); unknown slugs open General.
- Show external agent import progress as imported and failed item counts in the import view.
- Open a `New tab` page from the side panel's and the titlebar's `New tab` buttons: `Tools` (Changes, Terminal with `Open bottom terminal`, Browser) and `Recents` (recently opened files). A pick replaces the `New tab` tab.
- Add `Fix checks` under a pull request's failing checks and `Address comments` with optional guidance under its review comments: each starts a new chat that checks out the pull request branch and fixes it.
- Add the Settings ▸ Computer history page on macOS (also `codex://settings/chronicle`): turn the recorder on through the consent and Memories dialogs, pause or resume it, choose excluded or included apps and websites, and browse, reveal, delete or clear the History read from its memory summaries, with suggested skills and `Ask about your history`.
- Show the original's `Restart to apply workspace settings` prompt when the polled org policy (`in_app_updates`) flips under a running app; `Restart` re-execs the app in place.
- Add the Settings ▸ Parental controls page (also `codex://settings/parental-controls`) on the ChatGPT backend's `/amphora` family service: see family members, invite a parent or teen by email or phone, answer a pending invitation, resend or cancel an invitation, unlink accounts, and read graduation notices.
- Set the in-app browser's default site permissions (Browse, Download, Upload), history access and full CDP access on Settings ▸ Browser; they persist to `browser_use` in `config.toml`, and custom site permissions are listed.
- Run the selected local environment's actions from the thread: `Run: {action}` and an `Actions` menu in the header, `⌘⇧D` for the first and `environmentAction1`–`9` shortcut slots; each command runs in a new terminal tab.
- Add the Settings ▸ Trusted contact page (also `codex://settings/trusted-contact`): invite a contact with the ChatGPT backend's `/trusted_contact` service, see Pending or Active, resend the invitation, and remove the contact.
- Add the Settings ▸ Security page at `codex://settings/security`: create or change the account PIN that guards locked chats (`/locked_chats/...`), open the PIN reset in the browser, and turn lockdown mode on or off.
- Add the Settings ▸ Ads controls page (also `codex://settings/ads-controls`): the paged ads history and topics from the ChatGPT backend, the `Personalize ads` switch, `Turn on ads` when ads are off, and `Delete ads data` with a confirmation.
- Add the Settings ▸ Passwords page (also `codex://settings/passwords`): set up or disconnect 1Password through the ChatGPT backend, and search, inspect and delete the saved passwords.
- Add the legacy Codex Cloud `Preferences` tab (`/settings/cloud-environments?tab=preferences`): the `Diff view` (Unified or Split) choice and a `Branch format` pattern with the original's placeholder validation, saved to `/wham/settings/user`.
- List a thread's subagents in Thread summary and open them in a `Subagents` side panel tab: `Active` and `Done` sections, and a detail view with the model, delegated task, status and final response.
- Migrate a legacy Codex Cloud environment from its detail page with `Migrate`, as in the original: the app converts it through `legacy_environment_id` with `start_onboarding` and opens the setup chat. The list shows the `A new Codex Cloud experience is here` notice.
- Bind the Configure and Skills commands in keyboard shortcuts, command search, and the command menu.
- Show the original's Worktrees save toasts: worktree root, upstream refresh, automatic deletion and auto-delete limit saves or failures, `Failed to delete worktree`, and the pinned-chat delete notice.
- Right-click a side panel tab for `Move to left pane` / `Move to right pane` (and `Move to bottom pane` on the terminal tab), and reopen the last closed tab with `⌘⇧T`.
- Show `<name> marketplace upgraded` or `Failed to upgrade marketplace` after `Upgrade`, and `Could not save MCP server` or `Could not uninstall MCP server` toasts when an MCP server change fails.
- Add `Create PR` and `Create draft PR` to a cloud task's header: they post the diff turn to `/wham/tasks/{task}/turns/{turn}/pr` and then show `View PR` with the opened pull request.
- Show web searches, subagent calls, generated and viewed images, memory citations and the `Continued from chat` fork divider in the thread, and show a sent message's images, file mentions and skills, which Edit message now keeps.
- Add Back, Next and Reload to the in-app browser toolbar with `⌘←`, `⌘→`, `⌘R`, `⌘⇧R` and `⌘L`, a load indicator, and the original's `This site can't be reached` error page with Reload.
- Right-click a page in the in-app browser for the original's context menu: `Open in new tab`, `Open in external browser` and `Copy link address` on a link, then `Back`, `Forward` and `Reload`. Editable text and selections keep the system menu.
- Add `Filter generated files` to the Changes file tree options: it hides files that `.gitattributes` marks `linguist-generated` from the tree and the diff list.
- Add Thread summary ▸ `Sources` and its `Sources` side panel tab: the files the chat was given, read, created or updated, its web searches and opened pages, and its tool use counts.
- Make Settings ▸ General ▸ `Full access` control the composer: turning it off removes `Full access` from the permissions menus, and turning it on asks `Make Full Access available?` first. The choice persists as host `show-full-access-in-composer`.
- Show each hook's trust state in Settings ▸ Hooks: `Trust` explains `New hook` or `Hook changed since last trusted`, the switch explains `Disabled until hook is trusted` or `Managed hooks are always on`, and `Open config file` opens the hook's `sourcePath`.
- Settings ▸ `Filter settings by host`: while a remote host is connected, a dropdown beside the Settings title picks the host whose `config.toml` the Configuration page reads and writes.
- Add the internal debug panel on Ctrl+D or Help ▸ `Show Local Trace` with build revision, trace state and uptime, and Help ▸ `Start Performance Trace` to toggle trace recording.
- Forward a second launch's deep links and supported paths to the running Linux or Windows app, then focus its window.
- Write a rotating `logs/app.log` in the user data directory, mirror app diagnostics into it, and add `Export logs` that saves the last three logs as a zip.
- Show the signed-in account in the profile menu (the ChatGPT email, or `Logged in with API key`) and add `Add account` / `Sign in with ChatGPT`, which opens the sign-in screen with `Cancel` to keep the current account.
- Choose the integrated terminal shell in Settings from the shells in `/etc/shells`; new terminal tabs start it (`desktop.integratedTerminalShell`).
- Keep a separate composer draft for each chat: switching chats keeps the text, chips and attachments of each one, and the text returns after a restart.
- Save panic reports with a backtrace to `last-crash.txt` in the user data directory, and prefill the feedback dialog with the last crash on the next launch.

- Add Windows sandbox readiness, setup actions, and completion feedback on Home.
- Drag existing files from the Changes file list and workspace file tree to other apps with their native file icon.
- Show the New Window, Full view, Browser, and Send Feedback actions in the native menu.
- Add a `newWindow` action that opens a new primary window on Home.
- Run `environmentAction1` through `environmentAction9` in the active terminal.
- Open the failed recording from a dictation failure notice in Settings ▸ Voice, with `Retry`, `Download audio` and `Show all recordings`, and show a voice or dictation shortcut capture failure under its row, with the original's conflict and fallback messages.
- Open the Images page from the Explore menu: a grid of the account's Library images (`/files/library/nodes`, `categories=image`) with thumbnails, and loading, error with Try again, and empty states.
- Open the GPTs page from the Explore menu: `My GPTs` (`/gizmos/bootstrap`) and the `GPT catalog` (`/public-api/gizmos/discovery`); a row opens the GPT's page (`/gizmos/{id}`) with its author, description and conversation starters.
- Add Settings ▸ `Debug` (debug builds, or `CODEX_GPUI_DEBUG_MENU=1`): the `GPU Tearing Debug` switches turn scroll fade masks, backdrop blur, motion or squircle corners off for the session.
- Add Settings ▸ `File type handlers`: one row per file extension an installed plugin's MCP tool declares as a `file` entrypoint, with a `Built-in` or plugin viewer menu saved in the `preferred-file-viewers` host setting, plus loading, `Couldn’t load file handlers` with Retry, and empty states.
- Add Settings ▸ `Appshots` on macOS: press both ⌘, ⌥ or ⇧ keys to capture the frontmost window into the current chat, a new chat or a visible Mini, with destination and sound settings.
- Show an image or PDF in the Files tab as a preview (PDFs with page arrows), not as text lines that fail with `Could not open file`.
- Open the latest plan from Thread summary ▸ `Plan` in an editable `Plan` side panel tab that saves to `$CODEX_HOME/plans/<thread>/<plan item>/PLAN.md`.
- Start a cloud task from Home: `Work in` > `Cloud` with an environment picker posts `/wham/tasks` and opens the task page.
- Add Home's starting branch picker and local environment picker for `New worktree` starts.
- Show Home task suggestions from the ChatGPT backend under the composer; a card fills the composer, and its `×` dismisses it.
- Show the Home rate limit reset and subagents banners, with `See resets`, `Try now` and dismissal that the app remembers.
- Show the `We couldn't load your account` page when `account/read` fails, with `Reload` and `Sign out`.
- Add the Recents header's `Chat sidebar options` menu as the original draws it: `Organize sidebar` (By project, In one list), `Sort chats by` (Last updated, Manual order), `Show` ▸ `Projects` and `New section`. The choices are saved.
- Add the sidebar `Cloud` group: the account's current cloud tasks from `/wham/tasks/list`, with a spinner while a task runs and the unread dot. A click opens the task.
- Add the Files tab `Find in file…` bar (⌘F, Enter and ⇧Enter, match count), the Markdown live preview as the original's file editor draws it with `View source` / `View preview` and `Copy Markdown`, several file tabs with one preview tab that the next opened file replaces until pinned, a hover card with the path of a file tab, and the `Open` split button with the preferred app, its menu of open-in apps, `Open in folder` and `Save as…`.
- Open the Maps page from the Explore menu: the ChatGPT backend `/local/home` prompt suggestions and map, with loading, error with Try again, and empty states.
- Store app state, host settings, notification sounds and the QA profile in the per-OS user data directory (`%APPDATA%` on Windows, XDG config on Linux).
- Show generated images in the chat, and open one in an `Image view` side panel tab with a click.
- Add the sidebar project row menu (`...` button or right-click): `Pin`/`Unpin` (pinned projects list first), `Edit project` in the project form, `Mark all as read`, `Archive chats` and `Remove project` with its confirmation. Files and chats stay on disk.
- Add `Choose emoji`/`Change emoji` to `Rename chat`: the chat's emoji shows before its sidebar title and is saved in `sidebar-thread-metadata`. A chat row in a custom section offers `Remove from section` in place of `Pin chat`.
- Add `Toggle Git blame` to the command menu: the file viewer shows the author, commit summary, short SHA and date for the active (clicked or cited) line from the host's `git blame`.
- Show `Queue paused because you interrupted` with `Resume` over a queue that an interrupted turn left, and ask to clear the queue or keep it when a new message is sent.
- List installed plugins in the `@` mention list's `Plugins` section, with `Loading plugins...` while `plugin/list` runs; a picked plugin becomes a chip and sends `[@name](plugin://id)`.
- Add `/new` and `/resume` to the hotkey window composer: `/new` returns to the hotkey window home, and `/resume` lists recent chats to continue.
- Wire the answer actions: `Read aloud` speaks the response with the system voice (a second press stops it), and `Rate response` sends the picked option as `feedback/upload`.
- Add `Sketch` to `/` and `@`: a drawing canvas over the composer that attaches the drawing as a PNG image.
- Add the sidebar project row menu (`...` button or right-click): `Pin`/`Unpin` (pinned projects list first), `Mark all as read` and `Archive chats` next to the existing `Edit`, `Move up` and `Remove project`.
- Route plugin, skill, MCP app, and pet-install deep links to their native pages.
- Route shared-thread, ChatGPT, browser, Space, and Codex app links to native destinations.
- List matching chats in a `Chats` section of the `@` mention list from `thread/search`, and let a sidebar chat dragged onto the composer show `Drop to reference chat`. A chat chip sends its id under `## Referenced chats with Codex:`.
- Check for updates in the background every hour, send the original's appcast parameters (installation id, architecture, version, beta, macOS version and plan), and add a `Beta updates` setting.
- Open Explore ▸ `Security Cloud` as a native read-only page with the Findings, Repositories and Scans of the `codex_security_cloud` app, read through app-server.
- Show the update banner in the sidebar: the new version, download progress, `Restart to update` once the update is ready, `Read more` for the release notes, and a dismiss button.
- Give new chats the `read_thread_terminal` tool, so the model can read the chat's terminal output and prompt, shown as `Reading chat terminal`.
- Recall sent prompts with Up and Down in an empty composer, as the original's prompt history does; the last 20 prompts persist across restarts.
- Release builds are signed with the hardened runtime, notarized and stapled when the Developer ID secrets are set, and ship a signed DMG next to the zip.
- List each expanded sidebar project's chats under its folder, with `Show more` paging, `No chats`, and the unread dot on a collapsed folder; an open thread in the focused window is read at once.
- Send the `ultrafast` service tier when the `Speed` submenu or `/ultrafast` picks Ultrafast, and show Ultrafast as the current speed.
- Block sending images with a model whose `inputModalities` has no `image`, with the original's `Remove images or switch models to send this message`.
- Make the Code Review detail's `Chat` start a projectless chat named after the pull request, open it with the original's prompt in the composer, and link it as `Open chat` through the original's `pull-request-chat-associations-v2` store.
- Package Windows builds as an MSIX that registers the `codex:` protocol through `tools/package-windows.ps1`, signed when a certificate secret is set, and attach it to the GitHub release.
- Add the `Toggle rich preview` button to the standalone diff window header.
- Release the macOS bundle as one universal (arm64 and Intel) zip.
- Build the Linux app with the Wayland and X11 window backends, and smoke-open the primary window in CI.
- Publish a signed Sparkle `appcast.xml` and SHA-256 checksum with each release, and add an Automatically check for updates switch to General settings.
- Install newer macOS releases in the background after the feed check, verify the checksum and app signature, keep the previous app, and relaunch without focus.
- Add `/memories` and its `Chat memories` dialog while the `memories` feature is on: `Generate memories` sets the open chat's memory mode with `thread/memoryMode/set`, and on Home both switches apply to the next chat.
- Show `$…$` and `$$…$$` math in agent answers as Unicode math text, with display math centered on its own line; copying a selection keeps the TeX source.
- Add `Usage` with the remaining primary limit, `Personalization`, `Open config.toml` and, on the Free and Go plans, `Upgrade for higher limits` to the profile menu.
- Package Linux builds as a `.deb` and an AppImage with a `codex://` URL handler through `tools/package-linux.sh`, and attach both to the GitHub release.
- Make the model picker's `Reset to default` remove the `model` and `model_reasoning_effort` overrides from `config.toml` and select the recommended model.
- Self-update the Linux AppImage from a signed `latest.json` release manifest: check every 6 hours, verify SHA-256 and Ed25519, then swap the file and relaunch on install.
- Start a text realtime voice chat on the open thread (`thread/realtime/start`, `appendText`, `stop`) with a transcript card and error and closed states.
- Watch the repository and read its root through the host bridge (`fs/watch`, `fs/changed`, `command/exec`) in windows on a remote host.
- Bridge MCP App widget `tools/call` and event subscriptions to `mcpServer/tool/call` and `mcpServer/event/stream/*`, and route stream notifications back to the widget.
- Open long threads with their newest turns, page older ones with `Load earlier messages`, and make find call `thread/searchOccurrences` to page in matching turns.
- Open a site's details from its Sites row (`/sites/:projectId`, `GET /websites/{project_id}`), with `Visit`, `Edit` (a new chat that mentions the site) and `Sites` back.
- Add named permission profiles, per-category approval settings, writable folder selection, automatic review notices, and `/approve` for one denied retry.
- Restrict human-only approval cards to the server's offered one-time decisions.
- Add `scripts/live-preview.sh`, a live preview for the Linux host: it rebuilds on every source change, re-renders Home, Usage and Settings headless, and serves a page that swaps changed images and shows the compile error on a failed build.
- Send browser annotations with the next turn under `# Browser comments:`, after the diff comments and with the same comment numbers as the original app.
- Switch the sidebar and Home with the ChatGPT and Work modes: the ChatGPT wordmark, the account's ChatGPT conversations in Recents from `GET /conversations`, the `Chat | Work` tabs, and the Chat or Work headline and composer placeholder.
- Annotate PDF and image previews in Changes: click a point or drag a region, comment on it, and send the batch with Send or Cmd+Enter as one `artifact-direct-comment` turn.
- Open an in-app browser tab in the thread side panel with ⌘T or a link's `Open in` ▸ `New tab`: an address bar (URL, host or web search) over a real WKWebView page, with the page title as the tab label.
- Keep file change cards after Undo and add Reapply through the host Git worker, without changing conversation history.
- Add a background macOS check for minimize, zoom, hide, quit, and the 480×600 window minimum, with safe call-level checks for Hide Others and Show All.
- Open the Sites page from the rail: the owned sites list from the ChatGPT backend `/websites`, with loading, error with Retry, and empty states.
- Stream reasoning summaries under `Thinking`, show context compaction progress and completion, add the composer context window indicator, and add the `Hide thinking` and `Show raw thinking` configuration switches.
- Wire the Recents row context menu: Section (with custom sections and New section…), Fork chat, Copy deeplink, Copy as Markdown, Copy working directory, Open in new window, and Permanently delete with its `Delete task?` confirmation.
- Prove that the rail `Code Review` item opens the Code Review page with a native flow test.
- Keep refused follow-up messages in the queue tray with Retry, preserving their input, chat, draft and local row actions.
- Manage plugin sharing: set discoverability, edit access targets, copy the share link, update a shared version, and unshare.
- Start normal chats and forks in managed worktrees, retain the selected checkout, and fork selected turns with the server's history boundary.
- Run explicit `!` shell commands in Full access chats after a native warning confirmation; keep sandboxed drafts disabled and separate from the terminal panel.
- Add plan mode: `/plan-mode`, the `@` menu row and the footer `Plan` chip turn it on and off, turns send the `plan` collaboration mode, a resumed chat keeps it, and plan text and step progress show in the chat. Restore an edited queued message's place across every queue page.
- Show the original tooltips on the composer's permissions, model, `Dictate`, and `Start new voice chat` buttons, and open each footer tooltip when Tab focuses its button.
- Notify ordinary chat completion, approval requests, and questions with the saved focus, alert, and sound preferences.
- Open Space (`/space`) from the rail: the account's Spaces from `GET /spaces/v2`, with search, empty, no-match, and `Could not load spaces` / `Try again` states.
- Add `/goal` controls to set, inspect, pause, resume, and clear a chat goal, plus per-thread `/memory` controls.
- Show `Unable to send message` with the reason and `OK` when a composer submit waits for file uploads.
- Draw the 2 px keyboard focus ring on the mobile setup buttons.
- Draw the 2 px keyboard focus ring on the diff card's `Undo` and `View changes` buttons in a chat.
- List the Configuration page's available reasoning efforts from the host's model catalog, filter the composer's effort choices by them, show which config layer sets each value, and open the host's actual user `config.toml`.
- Add the Configuration settings page: the `config.toml` approval policy, sandbox, network access, web search, output detail, and reasoning summary controls, the available reasoning efforts, the Codex dependencies switch, and Open config.toml.
- Add the advanced Appearance settings: theme presets, colors, contrast, fonts, translucent sidebar, theme import and copy, separate light and dark modes, font sizes, diff markers, reduced motion, pointer cursors, font smoothing, the macOS Dock icon, and Reset to default.
- Add optional keyboard-accessible documentation links to confirmation dialogs without accepting or cancelling the pending action.
- Add saved, revision-scoped Mark as viewed controls for Branch diffs.
- Keep mode-switch commands out of the keyboard shortcuts dialog while preserving their key bindings.
- Register global shortcuts on Linux and Windows, including hold and release events.
- Bind the chat and panel commands: open a side-chat fork, copy the last assistant code block or browser-page URL, fork, delete, copy Markdown, search chats, focus composers and toggle panels.
- Route native Codex links with thread host and access state, project selection, SSH setup, source-specific task editing, and window-owned OAuth callbacks.
- Notify completed automation runs and show the Scheduled unread dot from saved run state.
- Add working Notifications settings: system permission, turn mode, alert switches, sound with import and preview, and ChatGPT channels.
- Show the crash page with Try again when the app-server cannot start, and keep unsent composer drafts when Try again restarts it.
- Show scheduled previous runs with saved read state, mark-all-as-read, and confirmed bulk archive with partial-failure reporting.
- Preview remote plugin skills from server markdown and reconcile plugin suggestions when connectors connect.
- Add the native `File` > `New Project…` form with a name, marker, ordered source folders, and a device picker.
- A contributing guide, issue and pull request templates, a security policy, and this changelog.
- Add one workspace version, a version bump script, and a tag release workflow that publishes the macOS arm64 zip.
- Add the native `/first-run` tour with the IDE, cloud, code, and autonomy pages and the original noise background.
- Add native feedback upload and ZIP saving, Markdown transcript export, and conversation recap commands.
- Add native Code Review search, filters, and pull request details.
- Add Storage usage measurement and safe review before deleting old local chats.
- Add Import settings for Claude Code and Cursor, with saved sync choices and preserved imported workspaces.
- Add the native Security workbench for scans, repository history, finding triage, remediation, and source viewing.
- Add Settings > Connections with saved SSH hosts, SSH discovery, remote-control setup, and `codex://settings/connections/<tab>` deep links.
- Add the searchable General `Language` menu, which saves `desktop.localeOverride` and clears it with `Auto detect`.
- Localize native menus using the selected app language or the system locale.
- Add the Git settings page controls and the Worktrees settings page with General and Environments tabs, saved worktree preferences, and local environment editing.
- Show the Plugins and Skills directories in the original `Customize` sidebar, with the original header, scope pills, and two-column skill rows.
- Add the Cloud environment UI with repository selection and saved setup flows
- Bind `⇧⌘C` to copy the open chat's newest managed worktree root, else its working directory; bind `⌥⇧⌘C` to copy the conversation file path from `thread/read`.
- Add signed native updates with download progress, installation, relaunch, and organization policy controls.
- Restore `View` > `Toggle Bottom Panel` and `View` > `Open Terminal` in the macOS menu bar, in the original order.
- Open system HTTP and HTTPS links in the in-app browser; opt into macOS handler registration with `CODEX_GPUI_DEFAULT_BROWSER=1`.
- Add `Group by` (`Project` or `None`) to the Archived chats filter menu; `None` shows every archived chat in one list without project headers.

### Fixed
- List the Settings nav rows as the original does: `Ads controls` only with Statsig gate `665873859`, `Debug` only with gate `2423536643` or `CODEX_GPUI_DEBUG_MENU=1` (debug builds no longer show it), and `File type handlers` only while a plugin file viewer exists or its page is open. Paint a disabled settings switch at 60% as one Skia layer, as Settings ▸ General's `Default permissions` shows.
- Match the original profile menu: the account name and plan header, `Usage` with the percent left, `Show Pet`, `Settings` with their shortcuts, a `Help` flyout with What's new posts, setup, guide and privacy links, and `Log out`.
- Draw the Help ▸ What's new timeline as the original does: one segment per post, through the dot centers, from 8 px below each dot to 8 px above the next.
- Hide the whole Home sidebar, including the header, `New chat` and `Your dot` rows, with the panel when it collapses, and fit project and Recents titles to a resized panel instead of a fixed 264 px width.
- Name this computer "PC" on Windows and Linux in Settings ▸ Connections (`Control this PC`, `Devices that can control this PC`, `Keep this PC awake`, `SSH connections from this PC`), as the original does; macOS keeps "Mac".
- Show the ChatGPT home's one-row composer pill (`+`, `Ask ChatGPT`, model, microphone, voice) without the permissions chip, and place the headline and pill at the original's `42svh` composer line.
- Open the original's project menu from the Home `Choose project` chip: `Search projects`, the projects with a check on the selected one, `New project`, and `Don't work in a project`, instead of a folder dialog.
- Show a command approval as the original's `Terminal` card in place of the composer: the reason as title, the command in a code box, and `Deny` and `Allow once` with their `Esc` and return keys. Offer `Allow similar commands` only when the request proposes a command prefix.
- Draw the Appearance Background and Foreground hex inputs at 12 px, as the original does.
- Open and close the thread's activity groups, reasoning, MCP and command rows over the original's 300 ms `ease-enter` height and opacity track, instead of at once.
- Put the site's favicon before an external markdown link, with the original's globe until the image loads, and fetch remote images such as favicons and avatars over HTTP.
- Show the Appearance `Mode` choice as the original's System, Light and Dark preview tiles instead of a text segmented control.
- Match the original fill, text size and padding of the Appearance theme, accent and font pickers.
- Use the original's compact 44 px rows in the Appearance theme cards.
- Draw the Appearance theme Import and Copy buttons at the original's 32 px, so the Theme row is 48 px tall.
- Show the text overflow icon on a code block's `Enable word wrap` button, and the wrap icon only while wrap is on, as the original does.
- Show the Appearance theme picker's Codex themes in a `Codex themes` flyout submenu beside `ChatGPT`, with 24 px theme icons, as the original does.
- Fold a running turn's interim messages under `Working for` once its final answer starts, as the original does.
- Match the original permissions menu: the `Learn more` link, row icons, the current mode's check, the orange `Full access` row, its 417 px width and position, and the open trigger fill.
- Show the full `Auto diff: switch to unified diff` label in the Changes options menu, as the original does; it lost its last letters to an ellipsis.
- List `Toggle navigation panel` in the Search palette on every route, as the original does; it showed only while a navigation panel was open.
- Start the text of a Search palette command that has no icon at the group heading, as the original does; it was indented by an empty icon slot.
- Match the original `Work in` menu: the `Work in` label, row icons, `Cloud` above `Remote`, the 280 px width and position, and `New worktree` only while a project is selected.
- Show `Mark as unread` in the Search palette only while a chat is open, as the original does; Home no longer lists it.
- Show tool activity labels in full when they fit, as the original does, instead of `Read math....`.
- Show the original's two rows in the `Codex ⌄` mode menu, `ChatGPT` and `Codex` with their descriptions and no shortcut text, and fill the trigger while the menu is open.
- Keep the macOS window buttons centred in the top bar at every zoom level, as the original does; they stayed at the 100% position.
- Use the original icons in the composer `+` menu: the gray paperclip, folder, target, light bulb and green scribble.
- Size the model list rows and header as the original does, and mark the current model with a check instead of a filled row.
- Space the Skills page sections as the original does, and show the See-more label in the original weight and color.
- List `Show Mini` in the Search palette on Home too, as the original does; it showed only while a chat was open.
- Show the original slash menu icons for Goal, MCP, Model, Pet, Plan mode, Reasoning, Sketch and Ultrafast, and a right chevron on the commands that open a submenu.
- Show reads of a skill's `SKILL.md` as `Loaded a tool` or `Loaded tools` with the wrench icon in the activity group summary, as the original does.
- Show the thread's day-and-time separator only where the original does: above the first message once it is over an hour old, and after an hour (message) or ten minutes (answer) since the last answer. A fresh thread no longer shows `Today 9:33 PM`; older days read `Wednesday`, `Wed, Oct 14 at 9:54 PM` or `Oct 14, 2025 at 9:54 PM`.
- Show the original's two mode switch items, `ChatGPT` (`Create, learn, and explore`) and `Codex` (`Build, debug, and ship`), without shortcut keys or a separate `Work` row, at the original's size and position.
- Show the `menu` vibrancy material behind the rail, titlebar and sidebar of the focused macOS main window, as the original app does, and keep the opaque surface while the window is not focused.
- Raster moving shapes about twice as fast and remove GPUI's 30 fps cap on unfocused windows, so the sidebar animation runs at 87–107 fps after its first toggle (was 35–54).
- Ignore app list updates while the Plugins page is loading, so large account catalogs can finish loading.
- Connect MCP and skill commands to the existing settings and mention actions, and refresh skill lists after changes.
- Fade the top 24 px of an open tool activity list, icons included, as the original's `vertical-scroll-fade-mask` does.
- Hide the mobile setup artwork below 1024 px, so the setup column stays centered in the main surface.
- Read and save image attachments on the selected host, and keep the draft when an image cannot load.
- Install, read and uninstall remote catalog plugins from the Plugins directory by their `remotePluginId`, as the original does; the plain name returned 404 and the catalog ID left the plugin installed.
- Correct the Home `+` Add files and more row in `docs/flows.md`: the button opens the original Add menu; four of its actions are not wired.
- Match Home at narrow windows: icon-only utility chips, the full-width composer, no titlebar New chat, and the 40 px light composer shadow below 640 px.
- Match the original Mobile setup allow-host step: the `Set up Remote` header, balanced heading and description lines (`text-wrap: pretty`), and the Allow button width.
- Start a guided native conversation from a scheduled-task suggestion, keep the Scheduled sidebar, and report start failures without creating a task.
- Keep context-only commands out of the live Keyboard shortcuts dialog while retaining them in Settings.
- Show Login when the account read fails, and keep Coding Home available when access-inputs fails.
- Share Mark as unread state between the chat command, its shortcut, and the sidebar menu.
- Open Home on launch, as the original does, instead of the last saved page; window size, sidebar, theme and an unfinished onboarding page stay.
- Show saved hourly and minute intervals in scheduled task rows without changing daily or weekly labels.
- Raster a shown Code Review pull request in the page's tile grid, as the original does, so its status glyph and the main panel's corners match the original, and paint the author avatar's white fill as its box background.
- Paint the Code Review tabs, search toolbar and pull request list in the original's composited layers, so their icon and pill edges match the original pixel for pixel.
- Place the Git review file tree's `+N`/`-N` line counts on the original's SVG text baseline.
- Paint a short Plugins or Hooks settings page without a composited layer, as the original does, so the empty Hooks page matches its text, card corners and disabled reload button.
- Let the Git review header's capsule shadows reach the large-diff notice area, as in the original.
- Show `Enter full view` and the tab-count `Show tabs` in the titlebar when a narrow window hides the side panel, and match the original's code span pills and scroll limits.
- Show a screenshot or pasted image in the composer as the original's attachment card: squircle clip, hover ring, hover remove button, and Chromium's image filtering.
- Match the original Home logo, zoom banner and titlebar buttons at 90% and 110% zoom.
- Draw the bottom terminal panel's tab close glyph once, and snap a selected tab at a fractional position to the device grid as the original does.
- Paint the bottom terminal panel's tab strip, `Open new terminal` and `Reload` pills, and the workspace warning tint as the original rasters them.
- Paint the Code Review detail section in its own opaque composited layer, as the original does, so the `Summary` and `Chat` pill edges match.
- Show the original Steer, Delete, and menu icons on queued messages, and place the queued-message menu where the original opens it.
- Match the original Keyboard shortcuts dialog list, search field, keycaps and close icon, and the original Keyboard settings row, menu check and search text offsets.
- Use one local environment parser for Settings and worktree setup, reject stale saves without losing external edits, and keep a disabled environment selection.
- Use each window's current account for dictation and stop stalled transcription requests after 60 seconds.
- Reuse shared bootstrap data for Security startup without extra policy requests or navigation catalog reads.
- Apply the shared feature and account access checks to activity entry points, and use the configured activity shortcut.
- Keep the diff scroll position while typing a Find query that already has a match on screen, and when expanding context, instead of re-centring the first match.
- Preserve titled-thread identity in the titlebar and derive compositor tiles from painted bounds.
- Replay Skia's pinned scanner operations for legacy hairline icon strokes through a new versioned `skia-hairline-sys` package.
- Preserve page-frame occlusion under opaque scrolling content at rounded surface corners.
- Draw the Code Review open-request status dot as the original sub-pixel SVG circle.
- Group the diff find bar in one composited layer and paint its icons under the bar's rounded overflow clip, as the original does.
- Clip the diff line-number gutters to the scroller so scrolled-out rows no longer paint over the panel header.
- Measure text x-height at the requested optical size on macOS so CoreText metrics match the rendered font size
- Space the Code Review list row's branch and diff stats 8 px apart, as the original does, so long branch names keep the same visible letters.
