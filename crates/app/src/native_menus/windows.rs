//! The four title-bar menus use the existing GPUI actions, preserving editor focus.
use super::*;
use gpui::{Action, Window};

type Entry = (&'static str, &'static str, Box<dyn Action>);

fn show(window: &mut Window, cx: &mut App, mut entries: Vec<Entry>) {
    // TrackPopupMenu runs a nested message loop. Do not hold a GPUI update
    // across that loop, and re-check the owner before dispatching the action.
    let owner = window.window_handle();
    cx.spawn(async move |cx| {
        let Ok(Some(h)) = owner.update(cx, |_, window, _| crate::windows_lite::hwnd(window)) else {
            return;
        };
        let names: Vec<_> = entries
            .iter()
            .map(|e| if ui::ja::enabled() { e.0 } else { e.1 })
            .collect();
        if let Some(index) = crate::windows_lite::choose_menu(h, &names)
            && index < entries.len()
        {
            let action = entries.swap_remove(index).2;
            let _ = owner.update(cx, |_, window, cx| window.dispatch_action(action, cx));
        }
    })
    .detach();
}

pub(super) fn attach(root: Div, thread: bool) -> Div {
    root.on_action(|_: &ui::ShowFileMenu, window, cx| {
        show(
            window,
            cx,
            vec![
                ("新しいチャット", "New chat", Box::new(NewChat)),
                (
                    "新しいウィンドウ",
                    "New window",
                    Box::new(crate::windows::NewWindow),
                ),
                (
                    "新しいプロジェクト…",
                    "New project…",
                    Box::new(ui::screens::new_project::NewProject),
                ),
                ("フォルダーを開く…", "Open folder…", Box::new(OpenFolder)),
                ("設定…", "Settings…", Box::new(OpenSettings)),
                ("ウィンドウを閉じる", "Close window", Box::new(CloseWindow)),
            ],
        );
    })
    .on_action(|_: &ui::ShowEditMenu, window, cx| {
        show(
            window,
            cx,
            vec![
                ("元に戻す", "Undo", Box::new(Undo)),
                ("やり直す", "Redo", Box::new(Redo)),
                ("切り取り", "Cut", Box::new(Cut)),
                ("コピー", "Copy", Box::new(Copy)),
                ("貼り付け", "Paste", Box::new(Paste)),
                (
                    "ウィンドウを添付…（Appshot）\tCtrl+Alt+Shift+D",
                    "Attach window (Appshot)…\tCtrl+Alt+Shift+D",
                    Box::new(crate::screenshot::windows_background::AttachAppshot),
                ),
                ("すべて選択", "Select all", Box::new(SelectAll)),
            ],
        );
    })
    .on_action(move |_: &ui::ShowViewMenu, window, cx| {
        let mut entries: Vec<Entry> = vec![
            (
                "サイドバーの表示切り替え",
                "Toggle sidebar",
                Box::new(ToggleSidebar),
            ),
            (
                "スマートフォンを接続…",
                "Connect your phone…",
                Box::new(ui::OpenMobileSetup),
            ),
            (
                "キーボードショートカット",
                "Keyboard shortcuts",
                Box::new(ShowKeyboardShortcuts),
            ),
            (
                "全画面表示の切り替え",
                "Toggle full screen",
                Box::new(ToggleFullScreen),
            ),
        ];
        if thread {
            entries.insert(
                0,
                (
                    "ブラウザーの表示切り替え",
                    "Toggle browser panel",
                    Box::new(ToggleBrowserPanel),
                ),
            );
            entries.insert(
                1,
                (
                    "新しいブラウザータブ\tCtrl+T",
                    "New browser tab\tCtrl+T",
                    Box::new(ui::browser::OpenBrowserTab::default()),
                ),
            );
            entries.push((
                "変更内容を表示",
                "Toggle changes",
                Box::new(ToggleChangesPanel),
            ));
            entries.push(("チャット内を検索", "Find in chat", Box::new(FindInThread)));
        }
        show(window, cx, entries);
    })
    .on_action(|_: &ui::ShowHelpMenu, window, cx| {
        show(
            window,
            cx,
            vec![
                (
                    "Codex の使い方",
                    "Documentation",
                    Box::new(OpenDocumentation),
                ),
                (
                    "トラブルシューティング",
                    "Troubleshooting",
                    Box::new(OpenTroubleshooting),
                ),
                (
                    "サービスの稼働状況",
                    "System status",
                    Box::new(OpenSystemStatus),
                ),
                ("このアプリについて", "About", Box::new(ShowAbout)),
            ],
        );
    })
}
