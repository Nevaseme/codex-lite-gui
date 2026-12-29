# Windows 版の導入と更新

## インストール

1. [GitHub Releases](https://github.com/Nevaseme/codex-lite-gui/releases/latest) から [CodexLite-Setup.exe](https://github.com/Nevaseme/codex-lite-gui/releases/latest/download/CodexLite-Setup.exe) を取得します。Windows 11 x64 の現在のユーザー用です。
2. セットアップを開いて自動更新の希望を確認し、「インストール」を押します。保存先は `%LOCALAPPDATA%\Programs\Codex Lite` です。管理者権限や Windows 起動時の自動実行は不要です。
3. スタートメニューの「Codex Lite」を開きます。「Codex Lite の管理」からはアプリを起動せずに更新と復元を行えます。
4. 使用するサービスの CLI を別途用意し、ログインしてください。Codex には `codex`、Gemini には `agy` を使います。既存の会話と設定については[操作ガイド](guide.ja.md)を参照してください。

Windows のコード署名はありません。発行元を確認できない旨の警告が表示される場合があります。配布元の所有者とタグを確認し、必要に応じて同じリリースの `SHA256SUMS.txt` と次の出力を照合してください。ハッシュの一致だけでは発行者の身元は証明できません。

```powershell
Get-FileHash -Algorithm SHA256 -LiteralPath .\CodexLite-Setup.exe
```

## ポータブル版

[ポータブル ZIP](https://github.com/Nevaseme/codex-lite-gui/releases/latest/download/CodexLite-windows-x64-portable.zip) を書き込み可能な空のフォルダーにすべて展開し、直下の `CodexLite.exe` を開きます。スタートメニューや「インストールされているアプリ」には登録されません。自動更新は初期状態でオフです。履歴や認証情報は通常どおりユーザープロファイルを使用します。実行ファイルだけの移動や、既存フォルダーへの ZIP の上書きは避けてください。

## 更新と復元

- 「ヘルプ → 更新と復元」で設定を変更できます。通常版は初期状態で起動時の自動更新がオンです。起動用の `CodexLite.exe` が、新しい画面を起動するときに限り更新確認を開始します。常駐サービスや定期タスクはありません。
- 手動の場合は「更新を確認」を押し、新しい安定版があれば表示されたバージョンを選びます。オフラインでもインストール済みのアプリを起動できます。
- 更新元は `Nevaseme/codex-lite-gui` の最新安定版です。配布元の URL、GitHub が提供する SHA-256 とバイト数、展開するファイル名、各ファイルのハッシュとバージョンを検査し、新しいフォルダーを用意してから起動先を変更します。
- v0.10.0 以降で「バックエンドのみ」を使っている場合、画面を閉じた後もバックエンドが動いていれば、トレイのアイコンを右クリックして「更新を確認」や「完全終了」を選べます。更新後はスタートメニューまたは `CodexLite.exe` から起動してください。
- 作業中のプロセスは終了しません。切り替わらない場合は応答・承認・スマホ操作が完了してから「設定 → 一般 → 最後の画面を閉じたとき → 完全終了」を選んで閉じ、スタートメニューまたは `CodexLite.exe` から起動します。「ヘルプ → Codex Lite について」で実行中の版を確認できます。
- 直前の配布版が保存されているときは「v… に戻す」で復元できます。復元すると自動更新はオフになります。初回インストール前に使用していた開発ビルドは対象外です。アプリが開けない場合、ポータブル版では `.\CodexLite.exe --manage` でも管理画面を開けます。
- 通常版は Windows の「設定 → アプリ → インストールされているアプリ → Codex Lite」から削除できます。ポータブル版は完全終了後に展開フォルダーを削除します。ユーザーの CLI、会話履歴、設定、作業フォルダーは保持されます。

## 開発者向け

`Cargo.toml` のワークスペース版、`Cargo.lock`、変更履歴を更新します。ローカルで v0.8.1 を検証する例です。

```powershell
./windows-lite/Build.ps1 -Jobs 2
./windows-lite/distribution/Package.ps1 -Tag v0.8.1
./windows-lite/distribution/Test.ps1 -Release target/Lite/release -Tag v0.8.1
```

Windows 標準の .NET Framework 4.x の C# コンパイラーを使います。配布するのは標準ビルドです。個人の設定、認証、モデル、外部の Windows Background エンジン、任意の Kiro AOT バイナリは含めません。既存の MCP 設定はそのまま利用できます。

`main` に反映したコミットへ `vX.Y.Z` のタグを作成してプッシュすると、[Windows release](../.github/workflows/windows-release.yml) が起動します。権限を分離したジョブでビルド、パッケージ作成、インストール・更新・復元・削除の検証を行います。公開前に GitHub の下書き上の3ファイルすべてを照合します。公開済みのリリースは上書きしません。通常のコミットごとに配布用 ZIP は作成しません。
