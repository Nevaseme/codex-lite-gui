//! UI strings only. Protocol identifiers, command names and user content stay intact.
use gpui::SharedString;
use std::sync::atomic::{AtomicBool, Ordering};

static JAPANESE: AtomicBool = AtomicBool::new(cfg!(all(windows, not(test))));

pub fn set_locale(locale: &str) {
    JAPANESE.store(
        locale.split(['-', '_']).next() == Some("ja"),
        Ordering::Relaxed,
    );
}

pub fn enabled() -> bool {
    JAPANESE.load(Ordering::Relaxed)
}

pub fn tr(s: &str) -> &str {
    if enabled() {
        translation(s).unwrap_or(s)
    } else {
        s
    }
}

pub fn label(s: impl Into<SharedString>) -> SharedString {
    let s = s.into();
    if enabled()
        && let Some(value) = translation(&s)
    {
        return value.into();
    }
    s
}

fn translation(s: &str) -> Option<&'static str> {
    Some(match s {
        "New chat" => "新しいチャット",
        "Your dot" => "dot",
        "Home" => "ホーム",
        "Space" => "スペース",
        "Scheduled" => "スケジュール",
        "Plugins" => "プラグイン",
        "Done" => "完了",
        "Customize" => "カスタマイズ",
        "Unpin" => "ピン留めを外す",
        "Pin to sidebar" => "サイドバーに固定",
        "Main" => "メイン",
        "Loading projects…" => "プロジェクトを読み込み中…",
        "Projects couldn't be loaded" => "プロジェクトを読み込めませんでした",
        "No projects" => "プロジェクトなし",
        "Projects" => "プロジェクト",
        "Paused projects" => "休止中のプロジェクト",
        "Pause project" => "プロジェクトを休止",
        "Restore project" => "プロジェクトを戻す",
        "Restore" => "戻す",
        "Move up" => "上へ移動",
        "Move down" => "下へ移動",
        "Archive chats" => "会話をアーカイブ",
        "Remove project" => "プロジェクトを一覧から削除",
        "Archived" => "アーカイブ済み",
        "Recents" => "最近のチャット",
        "Pinned" => "ピン留め済み",
        "Cloud" => "クラウド",
        "Retry" => "再試行",
        "Search" => "検索",
        "Settings" => "設定",
        "Profile" => "プロフィール",
        "Loading chats…" => "チャットを読み込み中…",
        "No chats" => "チャットはありません",
        "Usage" => "使用状況",
        "ChatGPT conversations" => "ChatGPT の会話",
        "Could not load ChatGPT history" => "ChatGPT の履歴を取得できません",
        "Create, learn, and explore" => "質問・相談・文章作成",
        "Build, debug, and ship" => "コード編集・実行・テスト",
        "What should we build?" => "何を作りましょうか？",
        "What should we work on?" => "何に取り組みましょうか？",
        "Do anything" => "何でも聞いてください",
        "Ask" => "質問する",
        "Ask ChatGPT" => "ChatGPT に質問する",
        "Work with ChatGPT" => "ChatGPT と一緒に作業を進める",
        "Work with Codex" => "Codex と一緒に作業を進める",
        "This computer" => "このコンピューター",
        "Choose project" => "プロジェクトを選択",
        "Change project" => "プロジェクトを変更",
        "Select a project to run your chat in" => "チャットで使用するプロジェクトを選択",
        "Subagents in Codex" => "Codex のサブエージェント",
        "Delegate work to subagents that work in parallel. Note: may increase token usage." => {
            "サブエージェントに作業を分担させます。トークン使用量が増える場合があります。"
        }
        "Try now" => "試してみる",
        "Setting up…" => "設定中…",
        "Set up Windows sandbox" => "Windows サンドボックスの設定",
        "Choose how to configure the protected environment" => {
            "保護環境の設定方法を選択してください"
        }
        "Run as administrator" => "管理者として実行",
        "Without administrator" => "管理者権限なしで実行",
        "Ask for approval" => "承認を求める",
        "Approve for me" => "代わりに承認",
        "Full access" => "フルアクセス",
        "Custom" => "カスタム",
        "Custom (config.toml)" => "カスタム (config.toml)",
        "Managed" => "管理対象",
        "Always ask to edit external files and use the internet" => {
            "外部ファイルの編集やインターネットの使用時に毎回確認します"
        }
        "Only ask for actions detected as potentially unsafe" => {
            "危険な可能性があると判定された操作だけ確認します"
        }
        "Unrestricted access to the internet and any file on your computer" => {
            "インターネットと PC 上の全ファイルへのアクセスを制限しません"
        }
        "Uses permissions defined in config.toml" => "config.toml に定義された権限を使います",
        "Uses the selected permission profile" => "選択した権限プロファイルを使います",
        "Uses permissions resolved from your configuration" => "構成に基づいた権限を使います",
        "Select model" => "モデルを選択",
        "Reset to default" => "既定に戻す",
        "Recommended set of models" => "推奨モデル",
        "How should ChatGPT actions be approved?" => "ChatGPT の操作をどのように承認しますか？",
        "Learn more" => "詳細を見る",
        "Reason" => "理由",
        "Allow once" => "今回のみ許可",
        "None" => "なし",
        "Minimal" => "最小",
        "Light" => "低",
        "Medium" => "中",
        "High" => "高",
        "Extra High" => "超高",
        "Max" => "最大",
        "Ultra" => "ウルトラ",
        "Persistent" => "継続",
        "Thinking effort" => "推論レベル",
        "Select effort" => "推論レベルを選択",
        "Add files and more" => "ファイルを追加など",
        "Change permissions" => "権限を変更",
        "Plan" => "プラン",
        "Create a plan" => "プランを作成",
        "Start new voice chat" => "音声チャットを開始",
        "Clear goal" => "目標をクリア",
        "Goal" => "目標",
        "Send" => "送信",
        "Stop" => "停止",
        "Cancel" => "キャンセル",
        "Close" => "閉じる",
        "Copy" => "コピー",
        "Copied" => "コピー済み",
        "Paste" => "貼り付け",
        "Cut" => "切り取り",
        "Undo" => "元に戻す",
        "Redo" => "やり直す",
        "Save" => "保存",
        "Remove" => "削除",
        "Delete" => "削除",
        "Archive" => "アーカイブ",
        "Rename" => "名前を変更",
        "Open" => "開く",
        "Open folder" => "フォルダーを開く",
        "New project" => "新しいプロジェクト",
        "Add project" => "プロジェクトを追加",
        "Show more" => "さらに表示",
        "Show less" => "表示を減らす",
        "Sign out" => "ログアウト",
        "Sign in" => "ログイン",
        "Back" => "戻る",
        "Next" => "次へ",
        "Forward" => "進む",
        "Reload" => "再読み込み",
        "Reload page" => "ページを再読み込み",
        "Start browsing" => "ブラウザーを開く",
        "Enter a URL to open a page" => "URL を入力してページを開く",
        "Search or enter URL" => "検索または URL を入力",
        "Open in browser" => "ブラウザーで開く",
        "This site can't be reached" => "このサイトにアクセスできません",
        "Try:" => "次の操作をお試しください",
        "Checking the connection" => "ネットワーク接続を確認する",
        "Checking the proxy, firewall, and DNS configuration" => {
            "プロキシ、ファイアウォール、DNS の設定を確認する"
        }
        "Details" => "詳細",
        "Loading…" => "読み込み中…",
        "Working…" => "作業中…",
        "Thinking…" => "考え中…",
        "Approve" => "承認",
        "Reject" => "拒否",
        "Continue" => "続行",
        "Submit" => "送信",
        "Yes" => "はい",
        "No" => "いいえ",
        "Account" => "アカウント",
        "Parental controls" => "保護者による管理",
        "Trusted contact" => "信頼できる連絡先",
        "Usage & billing" => "使用状況と請求",
        "App" => "アプリ",
        "General" => "一般",
        "Appearance" => "外観",
        "Notifications" => "通知",
        "Voice" => "音声",
        "Configuration" => "構成",
        "Personalization" => "パーソナライズ",
        "Mini & Pets" => "ミニとペット",
        "Keyboard shortcuts" => "キーボードショートカット",
        "Debug" => "デバッグ",
        "Data & Privacy" => "データとプライバシー",
        "Security" => "セキュリティ",
        "Import" => "インポート",
        "Archived chats" => "アーカイブ済みのチャット",
        "Ads controls" => "広告の管理",
        "Storage" => "ストレージ",
        "Device storage" => "デバイスのストレージ",
        "Data controls" => "データコントロール",
        "Agreements" => "契約",
        "Teams" => "チーム",
        "Integrations" => "連携",
        "File type handlers" => "ファイルの関連付け",
        "Passwords" => "パスワード",
        "Computer use" => "コンピューター操作",
        "Computer history" => "コンピューターの履歴",
        "Browser" => "ブラウザー",
        "Cloud computer" => "クラウドコンピューター",
        "Coding" => "コーディング",
        "Hooks" => "フック",
        "MCP servers" => "MCP サーバー",
        "Connections" => "接続",
        "Code Review" => "コードレビュー",
        "Worktrees" => "ワークツリー",
        "Matching settings" => "一致した設定",
        "No results found" => "該当する項目はありません",
        "Search settings" => "設定を検索",
        "Reset" => "リセット",
        "Default" => "既定",
        "On" => "オン",
        "Off" => "オフ",
        "Permissions" => "権限",
        "Use Codex configuration" => "Codex の設定に従う",
        "Read only" => "読み取り専用",
        "File Explorer" => "エクスプローラー",
        "Notepad" => "メモ帳",
        "Choose permissions for new local Codex chats. Existing chats keep their permissions." => "新しいローカルの Codex チャットに適用します。既存のチャットの権限は変わりません。",
        "The connected host has not provided alternative permission profiles." => "接続先から選択可能な権限が提供されていません。Codex の権限設定を確認してください。",
        "Fast" => "高速",
        "Ultra fast" => "超高速",
        "Choose the speed for new Codex chats" => "新規チャットの速度です。高速モードは利用枠を多く消費する場合があります。",
        "Choose where to open local files. Folders open in File Explorer." => "ローカルファイルの開き方を選択します。フォルダーはエクスプローラーで開きます。",
        "Move to project" => "プロジェクトに移動",
        "Remove from project" => "プロジェクトから外す",
        "Sort chats by last update" => "会話を更新順に戻す",
        "Unavailable in Lite on Windows" => "Windows 版 Lite では未対応",
        "Default permissions" => "既定の権限",
        "Show Full access in the composer" => "入力欄の選択肢に「フルアクセス」を表示",
        "By default, ChatGPT can read and edit files in its workspace. It can ask for additional access when needed" => {
            "既定ではワークスペース内のファイルの読み取りと編集が可能です。必要に応じて追加の権限を求めます"
        }
        "When ChatGPT runs with full access, it can edit any file on your computer and run commands with network, without your approval. This significantly increases the risk of data loss, leaks, or unexpected behavior. <a>Learn more</a> about elevated risks." => {
            "承認なしで PC 上の全ファイルを編集し、ネットワークを使うコマンドも実行できます。データの消失、漏えい、予期しない動作のリスクが大幅に高まります。<a>リスクの詳細</a>"
        }
        "Folder for chats outside projects" => "プロジェクト外のチャットの保存先",
        "Choose where new chats outside projects store their files" => {
            "プロジェクト外で開始したチャットのファイルを保存する場所を選択します"
        }
        "Default file open destination" => "ファイルを開く既定のアプリ",
        "Where files and folders open by default" => "ファイルやフォルダーを開くアプリを選択します",
        "Default app" => "既定のアプリ",
        "App language" => "アプリの言語",
        "Choose the language for menus and controls" => "メニューと操作項目の言語を選択します",
        "Search languages" => "言語を検索",
        "Show in menu bar" => "メニューバーに表示",
        "Confirm before closing a window" => "ウィンドウを閉じる前に確認する",
        "Warn when a tab-close shortcut would close the window" => {
            "タブを閉じるショートカットでウィンドウも閉じる場合に確認します"
        }
        "Full view by default" => "既定で全体表示",
        "Open content tabs in full view in new chats" => {
            "新しいチャットでコンテンツタブを全体表示します"
        }
        "Bottom panel" => "下部パネル",
        "Show the bottom panel control in the app header" => {
            "ヘッダーに下部パネルの切り替えボタンを表示します"
        }
        "Default terminal location" => "ターミナルの既定の位置",
        "Choose where the terminal shortcut and environment actions open terminal tabs" => {
            "ショートカットや環境の操作から開くターミナルの位置を選択します"
        }
        "Bottom" => "下部",
        "Right" => "右側",
        "Integrated terminal shell" => "統合ターミナルのシェル",
        "Choose which shell opens in the integrated terminal." => {
            "統合ターミナルで使用するシェルを選択します"
        }
        "No shells available" => "利用可能なシェルはありません",
        "Prevent sleep while running" => "実行中のスリープを防ぐ",
        "Keep your computer awake while ChatGPT is running a task" => {
            "タスクを実行している間、PC のスリープを防ぎます"
        }
        "Compress local chat history" => "ローカルのチャット履歴を圧縮",
        "Save disk space by compressing older local chat history. Restart ChatGPT to apply changes." => {
            "古いチャットの履歴を圧縮してディスク領域を節約します。変更はアプリの再起動後に反映されます"
        }
        "Speed" => "速度",
        "Choose how quickly ChatGPT runs across chats, subagents, and compaction" => {
            "チャット、サブエージェント、コンテキスト圧縮の処理速度を選択します"
        }
        "Standard" => "標準",
        "Homepage suggestions" => "ホームの提案",
        "Suggest what to do next by searching project files and connected apps" => {
            "プロジェクト内のファイルや連携アプリから次の作業を提案します"
        }
        "Open source licenses" => "オープンソースライセンス",
        "Third-party notices for bundled dependencies" => "同梱する依存ライブラリの著作権表示",
        "View" => "表示",
        "Allow ChatGPT to use installed plugins" => "インストール済みプラグインの使用を許可します",
        "Beta updates" => "ベータ版の更新",
        "Get early versions before they reach everyone" => "正式配信前のバージョンを受け取ります",
        "Composer" => "入力欄",
        "Show predictions" => "入力候補を表示",
        "Predict your next message based on the conversation" => {
            "会話に基づいて次の入力内容を予測します"
        }
        "Plain text composer" => "プレーンテキスト入力",
        "Keep code, Markdown, and links as literal text while writing messages" => {
            "入力中のコード、Markdown、リンクをそのまま表示します"
        }
        "Show context window usage" => "コンテキスト使用量を表示",
        "Show educational tips" => "操作のヒントを表示",
        "Send shortcut" => "送信ショートカット",
        "Choose when Enter sends a prompt or inserts a new line" => {
            "Enter キーで送信または改行する条件を選択します"
        }
        "Follow-up behavior" => "実行中の追加メッセージ",
        "Queue follow-ups while ChatGPT runs or steer the current run. Press Ctrl+⏎ to do the opposite for one message" => {
            "追加メッセージをキューに入れるか、進行中の作業に反映します。Ctrl+Enter で一度だけ逆の動作にできます"
        }
        "Queue" => "キューに追加",
        "Steer" => "実行中に反映",
        "Popout Window" => "ポップアウトウィンドウ",
        "Popout Window hotkey" => "ポップアウトのホットキー",
        "Set a global shortcut for Popout Window. Leave unset to keep it off." => {
            "ポップアウト用のグローバルショートカットを設定します。未設定の場合は無効です"
        }
        "Default to standalone chat" => "既定で単独チャットを開始",
        "Start new chats outside of any project" => "プロジェクト外で新しいチャットを開始します",
        "Pages" => "ページ",
        "Smart punctuation" => "句読点の自動変換",
        "Automatically format quotes, dashes, ellipses, arrows, and math symbols as you type" => {
            "入力時に引用符、ダッシュ、省略記号、矢印、数学記号を自動変換します"
        }
        "Full width pages" => "ページを全幅で表示",
        "Use the full page width, just for you" => "自分の画面でページの横幅をすべて使います",
        "Content font size" => "コンテンツの文字サイズ",
        "Adjust the base size used for pages" => "ページの基本文字サイズを調整します",
        "Toys" => "お楽しみ",
        "Confetti cannon" => "紙吹雪",
        "Show confetti in the app when you ask!" => "リクエストに応じてアプリに紙吹雪を表示します",
        "Audio visualizer" => "オーディオビジュアライザー",
        "Animate conversation rails with system audio. Audio is processed on your device, never saved or uploaded." => {
            "システム音声に合わせて表示を動かします。音声は端末内で処理し、保存やアップロードはしません"
        }
        "Allow devices to control this computer?" => "この PC のリモート操作を許可しますか？",
        "This lets authorized devices, such as your phone, connect to ChatGPT and control this computer remotely" => {
            "許可したスマートフォンなどから ChatGPT を通じて、この PC をリモート操作できるようになります"
        }
        "Turn on Multi-Factor Authentication" => "多要素認証を有効にする",
        "To enable this feature, you’ll need to turn on Multi-Factor Authentication for your ChatGPT account" => {
            "この機能を使用するには ChatGPT アカウントで多要素認証を有効にしてください"
        }
        "Approve on your device to control this Mac remotely" => {
            "リモート操作を許可するにはスマートフォンで承認してください"
        }
        "Scan to continue setup in ChatGPT" => "コードを読み取り、ChatGPT で設定を続けてください",
        "You’re connected" => "接続しました",
        "Make the most out of your new connection. You can change these later in Settings." => {
            "接続の設定は後から変更できます"
        }
        "Remote" => "リモート",
        "Scan QR code to set up a new phone or manage existing connections" => {
            "QR コードを読み取ってスマートフォンを追加するか、既存の接続を管理してください"
        }
        "Connect a device to this Mac" => "この PC に端末を接続",
        "Connect your phone to this Mac" => "この PC にスマートフォンを接続",
        "Connect a device to this PC" => "この PC に端末を接続",
        "Connect your phone to this PC" => "この PC にスマートフォンを接続",
        "Continue chats from the ChatGPT desktop app on your phone or another device" => {
            "スマートフォンの ChatGPT アプリなどから、この PC の作業を続けられます"
        }
        "Allow" => "許可",
        "Couldn’t enable remote control. Try again" => {
            "リモート操作を有効にできませんでした。もう一度お試しください"
        }
        "Phone" => "スマートフォン",
        "Computer" => "パソコン",
        "Click Add in the Settings > Connections > Control other devices tab on your other computer and enter this code" => {
            "もう一方の PC で「設定」→「接続」→「他の端末を操作」→「追加」を選び、このコードを入力してください"
        }
        "Loading pairing code" => "ペアリングコードを取得中",
        "Refresh pairing code" => "コードを再発行",
        "Manage connections" => "接続を管理",
        "Continue on chatgpt.com" => "chatgpt.com で続ける",
        "Set up Remote" => "リモート操作を設定",
        "Keep this Mac awake" => "この PC のスリープを防ぐ",
        "Keep this PC awake" => "この PC のスリープを防ぐ",
        "Prevent sleep when this computer is plugged in and remote access is enabled" => {
            "電源に接続しリモートアクセスが有効な間、スリープを防ぎます"
        }
        "Allow connections" => "接続を許可",
        "Authorized devices on your ChatGPT account can discover and control this device" => {
            "ChatGPT アカウントで認証済みの端末がこの PC を検出して操作できます"
        }
        "Loading device list" => "端末一覧を取得中",
        "Authorized device" => "認証済みの端末",
        "Revoke access" => "アクセス権を取り消す",
        "Add" => "追加",
        "Add device to control this PC remotely" => "操作を許可する端末を追加",
        "Control this PC from your phone or other device" => {
            "スマートフォンなどからこの PC を操作します"
        }
        "Devices that can control this PC" => "この PC を操作できる端末",
        "Other settings" => "その他の設定",
        "Prevent sleep when computer is plugged in and remote access is enabled" => {
            "電源に接続しリモートアクセスが有効な間、スリープを防ぎます"
        }
        "Couldn’t load devices" => "端末を読み込めませんでした",
        "Refresh" => "更新",
        "Loading SSH connections…" => "SSH 接続を取得中…",
        "SSH connections from this PC" => "この PC からの SSH 接続",
        "Connected" => "接続済み",
        "Connecting" => "接続中",
        "Connection failed" => "接続に失敗しました",
        "Disconnected" => "未接続",
        "Disconnect" => "切断",
        "Connect" => "接続",
        "Edit connection" => "接続を編集",
        "Restart connection" => "再接続",
        "Log out" => "ログアウト",
        "No devices added yet" => "端末はまだありません",
        "No SSH connections found" => "SSH 接続が見つかりません",
        "WSL connections" => "WSL 接続",
        "Devices you can control from this PC" => "この PC から操作できる端末",
        "Add SSH connection" => "SSH 接続を追加",
        "Connect to a remote device through SSH connection" => "SSH でリモート端末に接続します",
        "Control this PC" => "この PC を操作",
        "Control other devices" => "他の端末を操作",
        "Connection actions" => "接続の操作",
        "Theme" => "テーマ",
        "Layout" => "レイアウト",
        "Font size" => "文字サイズ",
        "Code font size" => "コードの文字サイズ",
        "System" => "システム",
        "Dark" => "ダーク",
        "Auto" => "自動",
        "Always" => "常に",
        "Never" => "しない",
        "Language" => "言語",
        "Search chats" => "チャットを検索",
        "Search files" => "ファイルを検索",
        "File" => "ファイル",
        "Edit" => "編集",
        "Help" => "ヘルプ",
        "Open browser" => "ブラウザーを開く",
        "New browser tab" => "新しいブラウザータブ",
        "Open terminal" => "ターミナルを開く",
        "Toggle sidebar" => "サイドバーを切り替え",
        "Hide sidebar" => "サイドバーを隠す",
        "Show sidebar" => "サイドバーを表示",
        "Open settings" => "設定を開く",
        "Back to app" => "アプリに戻る",
        "Open in new window" => "新しいウィンドウで開く",
        "New window" => "新しいウィンドウ",
        "New thread" => "新しいスレッド",
        "Terminal" => "ターミナル",
        "All" => "すべて",
        "Notifications and sounds" => "通知とサウンド",
        "Select all" => "すべて選択",
        "New tab" => "新しいタブ",
        "Close tab" => "タブを閉じる",
        "Close window" => "ウィンドウを閉じる",
        "Show details" => "詳細を表示",
        "Hide details" => "詳細を隠す",
        "Try again" => "もう一度試す",
        "Open in Explorer" => "エクスプローラーで開く",
        "Copy path" => "パスをコピー",
        "Copy link" => "リンクをコピー",
        "Share" => "共有",
        "Files" => "ファイル",
        "Changes" => "変更",
        "Review" => "レビュー",
        "Run" => "実行",
        "Run command" => "コマンドを実行",
        "Apply" => "適用",
        "Add files" => "ファイルを追加",
        "Attach files" => "ファイルを添付",
        "Always allow" => "常に許可",
        "Deny" => "拒否",
        "Dismiss" => "閉じる",
        "Loading" => "読み込み中",
        "Show all" => "すべて表示",
        "More" => "その他",
        "Agent" => "エージェント",
        "Local" => "ローカル",
        "Collapse" => "折りたたむ",
        "Expand" => "展開",
        "Search results" => "検索結果",
        "History" => "履歴",
        "Tools" => "ツール",
        "Skills" => "スキル",
        "Open in new tab" => "新しいタブで開く",
        "Clear" => "クリア",
        "Open externally" => "外部ブラウザーで開く",
        "Address bar" => "アドレスバー",
        "Open link" => "リンクを開く",
        "Open in default browser" => "既定のブラウザーで開く",
        "Pick up where you left off" => "作業を引き継ぐ",
        "Continue any chat or project from the ChatGPT desktop app" => {
            "PC のチャットやプロジェクトをスマートフォンで続ける"
        }
        "Stay in the loop" => "進捗を受け取る",
        "Get notified when ChatGPT finishes a task or needs your attention" => {
            "作業の完了時や確認が必要なときに通知を受け取る"
        }
        "Start something new" => "新しい作業を始める",
        "Just send a message to start a chat on your desktop" => {
            "スマートフォンからメッセージを送って PC で作業を始める"
        }
        "Later" => "後で",
        "Get started" => "設定を開始",
        "ChatGPT can access your desktop—including files, apps, and your browser—to complete tasks you send from your phone. This can introduce security risks. Only connect devices that you own and trust." => {
            "スマートフォンからの指示で ChatGPT が PC のファイル、アプリ、ブラウザーにアクセスできます。セキュリティ上のリスクがあるため、自分が所有し信頼できる端末のみ接続してください。"
        }
        "Couldn’t check security requirements. Try again" => {
            "セキュリティ要件を確認できませんでした。もう一度お試しください"
        }
        "Enable computer use" => "コンピューター操作を有効にする",
        "Let ChatGPT control apps on your Mac" => "ChatGPT にアプリの操作を許可する",
        "Use your Mac apps while locked" => "ロック中もアプリを使用する",
        "Control Mac apps from your phone." => "スマートフォンからアプリを操作します",
        "Pairing code expired" => "コードの有効期限が切れました",
        "Remote access ends when the Lite backend exits." => {
            "Lite のバックエンドを終了するとリモート接続も終了します。"
        }
        "Start from scratch" => "最初から作成",
        "Use an existing folder" => "既存のフォルダーを使用",
        "Open files in" => "ファイルを開くアプリ",
        "Search the web or enter a URL" => "ウェブ検索または URL を入力",
        "Show in Explorer" => "エクスプローラーで表示",
        "Copy Image" => "画像をコピー",
        "Save Image As…" => "名前を付けて画像を保存…",
        "Search or enter a URL" => "検索または URL を入力",
        "Browsing history" => "閲覧履歴",
        "View and manage pages visited in the built-in browser" => {
            "内蔵ブラウザーで開いたページを確認、管理します"
        }
        "Search browsing history" => "閲覧履歴を検索",
        "Manage" => "管理",
        "All-time history" => "すべての履歴",
        "Remove selected" => "選択した履歴を削除",
        "Remove from history" => "履歴から削除",
        "No matching pages" => "該当するページはありません",
        "Try searching for a different page or address" => {
            "別のページ名やアドレスで検索してください"
        }
        "No browsing history yet" => "閲覧履歴はまだありません",
        "Pages visited in the built-in browser will appear here" => {
            "内蔵ブラウザーで開いたページが表示されます"
        }
        "No agent visits" => "エージェントの閲覧履歴はありません",
        "Choose a different visit source to see more history" => "別の閲覧元を選択してください",
        "No other visits" => "その他の履歴はありません",
        "Clear history" => "閲覧履歴を削除",
        "Delete data" => "削除",
        "Only the list of visited pages will be cleared. Cookies and site data are kept." => {
            "閲覧したページの一覧だけを削除します。Cookie やサイトデータは残ります。"
        }
        "Mode" => "モード",
        "Advanced" => "詳細設定",
        "UI font size" => "UI の文字サイズ",
        "Adjust the base size used for ChatGPT" => "アプリの基本文字サイズを調整します",
        "Adjust the base size used for code across chats and diffs" => {
            "チャットと差分のコードの文字サイズを調整します"
        }
        "Reduce motion" => "視差効果を減らす",
        "Reduce animations or match your system" => {
            "アニメーションを減らすか、システム設定に合わせます"
        }
        "Separate light and dark modes" => "ライトとダークを個別に設定",
        "Choose a theme, colors, and font for each" => {
            "モードごとにテーマ、色、フォントを選択します"
        }
        "Color" => "色",
        "Diff markers" => "差分の表示",
        "Show changes using colors or +/- markers" => "色または +/- 記号で変更箇所を示します",
        "Use pointer cursors" => "ポインターカーソルを使う",
        "Change the cursor to a pointer when hovering over interactive elements" => {
            "操作可能な項目にカーソルを合わせるとポインターに変わります"
        }
        "Visual style" => "表示スタイル",
        "Open browser tab" => "ブラウザータブを開く",
        "Open a new browser tab" => "新しいブラウザータブを開きます",
        "Open web link in default browser" => "ウェブリンクを既定のブラウザーで開く",
        "Hold the assigned keys while clicking a web link to open it in your default system browser" => {
            "指定したキーを押しながらリンクをクリックすると、既定のブラウザーで開きます"
        }
        "Number shortcuts" => "数字のショートカット",
        "Pin" => "ピン留め",
        "Fork" => "分岐",
        "Open in" => "アプリで開く",
        "New side chat" => "新しいサイドチャット",
        "Chat" => "チャット",
        "Quick actions" => "クイック操作",
        "Navigation" => "ナビゲーション",
        "Panels" => "パネル",
        "Project" => "プロジェクト",
        "Configure" => "設定",
        "Start a new chat" => "新しいチャットを開始します",
        "Add a local project to ChatGPT" => "ローカルプロジェクトを追加します",
        "New Temporary Chat" => "新しい一時チャット",
        "Start a chat that won't appear in history" => "履歴に残らないチャットを開始します",
        "Archive chat" => "チャットをアーカイブ",
        "Archive the current chat" => "現在のチャットをアーカイブします",
        "New standalone chat" => "新しい単独チャット",
        "Start a new chat outside of any project" => "プロジェクト外でチャットを開始します",
        "Open side chat" => "サイドチャットを開く",
        "Open the current chat in a side chat" => "現在のチャットを横に並べて開きます",
        "Copy last code block" => "直前のコードブロックをコピー",
        "Copy the last assistant code block in the current chat" => {
            "現在のチャットで最後に出力されたコードブロックをコピーします"
        }
        "Mark as unread" => "未読にする",
        "Mark the current chat as unread" => "現在のチャットを未読にします",
        "Toggle pin" => "ピン留めを切り替え",
        "Pin or unpin the current chat" => "現在のチャットのピン留めを切り替えます",
        "Search by keystrokes" => "キー入力で検索",
        "Recent chats" => "最近のチャット",
        "Loading chats" => "チャットを読み込み中",
        "Open ChatGPT settings" => "アプリの設定を開きます",
        "Open project picker" => "プロジェクト選択を開く",
        "Skip" => "スキップ",
        "Next step" => "次に進む",
        "Confirm" => "確認",
        "Allow for this session" => "このセッション中は許可",
        "Not now" => "後で",
        "Always approve" => "常に承認",
        "Select" => "選択",
        "Recommended" => "推奨",
        "Other" => "その他",
        "Loading shortcuts…" => "ショートカットを読み込み中…",
        "No matching shortcuts" => "該当するショートカットはありません",
        "Shortcut" => "ショートカット",
        "Search with Google" => "Google で検索",
        "Change" => "変更",
        "Close shortcut only" => "終了キーのときのみ",
        "Set your app language and other preferences" => "アプリの言語や動作を設定します",
        "Choose which notifications you get and how you get them" => {
            "通知の種類と受け取り方を設定します"
        }
        "Inspect app diagnostics and troubleshooting tools" => {
            "アプリの診断とトラブルシューティング"
        }
        "Annotating" => "注釈モード",
        "Annotate this page" => "このページに注釈を付ける",
        "Point at items to ask about or change" => "質問または変更したい箇所を選択",
        "Exit annotation mode" => "注釈モードを終了",
        "Discard annotations" => "注釈を破棄",
        "Browser annotations" => "ブラウザーの注釈",
        "Selected element" => "選択した要素",
        "Selected area" => "選択範囲",
        "Selected text" => "選択したテキスト",
        "Add comment" => "コメントを追加",
        "Download history" => "ダウンロード履歴",
        "Search download history" => "ダウンロード履歴を検索",
        "Clear all" => "すべて削除",
        "Show in folder" => "フォルダーで表示",
        "No downloads yet" => "ダウンロード履歴はありません",
        "Files downloaded from the built-in browser will appear here" => "内蔵ブラウザーでダウンロードしたファイルがここに表示されます",
        "No matching downloads" => "該当するダウンロードはありません",
        "Try searching for a different filename or address" => "別のファイル名やアドレスで検索してください",
        "Always include" => "常に添付",
        "Only on drag selection" => "範囲のドラッグ選択時のみ",
        "Download" => "ダウンロード",
        "Browse" => "閲覧",
        "Block" => "ブロック",
        "Annotation screenshots" => "注釈のスクリーンショット",
        "No custom site permissions" => "個別に許可したサイトはありません",
        "Only sites with custom permissions appear here" => "アクセス権を変更したサイトが表示されます",
        "Default for websites without custom permissions" => "サイトごとの設定がない場合に適用します",
        "View and manage files downloaded from the built-in browser" => "内蔵ブラウザーでダウンロードしたファイルを管理します",
        "Site permissions" => "サイトごとの権限",
        "Revoke" => "許可を取り消す",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn localizes_controls_only() {
        assert_eq!(super::translation("New chat"), Some("新しいチャット"));
        assert_eq!(super::translation("remoteControl/enable"), None);
        assert_eq!(super::translation("unknown"), None);
    }
}
