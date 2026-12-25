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
                (
                    "Antigravity でフォルダーを開く…",
                    "Open folder in Antigravity…",
                    Box::new(crate::windows::OpenAntigravity),
                ),
                (
                    "Gemini の履歴を読み込む…",
                    "Import Gemini history…",
                    Box::new(crate::windows::ImportGemini),
                ),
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
                "メモリ使用量",
                "Memory usage",
                Box::new(ui::ToggleResources),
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
            entries.push((
                "履歴を再読み込み",
                "Reload saved conversation",
                Box::new(RefreshSavedChat),
            ));
            entries.push((
                "実行環境を解放して引き継ぐ",
                "Release idle session for handoff",
                Box::new(ReleaseIdleChat),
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
                ("更新と復元…", "Updates and recovery…", Box::new(ManageLite)),
                (concat!("Codex Lite について  v", env!("CARGO_PKG_VERSION")), "About", Box::new(ShowAbout)),
            ],
        );
    })
}

use ui::toast::Toast;

fn idle_view(root: &crate::Root, cx: &App) -> Option<(String, gpui::Entity<crate::ThreadView>)> {
    let crate::Route::Thread(id) = &root.state.route else {
        return None;
    };
    let view = root.thread.as_ref()?;
    if root.host_id != "local"
        || root.page.is_some()
        || root.bridge.is_acp()
        || root.automation_threads.contains(id)
        || view.read(cx).id() != id
        || view
            .read(cx)
            .turns()
            .iter()
            .any(|t| t.status == bridge::types::TurnStatus::InProgress)
        || root.approvals.iter().any(|a| a.thread() == id)
    {
        return None;
    }
    Some((id.clone(), view.clone()))
}

pub(super) fn refresh_chat(
    root: &mut crate::Root,
    _: &RefreshSavedChat,
    _: &mut Window,
    cx: &mut Context<crate::Root>,
) {
    let Some((id, view)) = idle_view(root, cx) else {
        root.toast(Toast::info("停止中のローカル会話で使用できます。"), cx);
        return;
    };
    if root.loaded.contains(&id) {
        root.toast(
            Toast::info("引き継ぐには、先に実行環境を解放してください。"),
            cx,
        );
        return;
    }
    let bridge = root.bridge.clone();
    cx.spawn(async move |this, cx| {
        let page = crate::routes::turns_page(&bridge, &id, None).await;
        let _ = this.update(cx, |r, cx| {
            if r.loaded.contains(&id) || idle_view(r, cx).as_ref().map(|s| &s.1) != Some(&view) {
                return;
            }
            let message = match page {
                Ok((turns, cursor)) if !turns.is_empty() => {
                    if view.update(cx, |v, cx| v.refresh_saved_page(turns, cursor, cx)) {
                        "最新の保存済み履歴を読み込みました。"
                    } else {
                        "処理が終わってから再度お試しください。"
                    }
                }
                _ => "履歴を取得できませんでした。現在の表示を維持します。",
            };
            r.toast(Toast::info(message), cx);
        });
    })
    .detach();
}

pub(super) fn release_chat(
    root: &mut crate::Root,
    _: &ReleaseIdleChat,
    _: &mut Window,
    cx: &mut Context<crate::Root>,
) {
    let Some((id, _)) = idle_view(root, cx) else {
        root.toast(Toast::info("作業や承認が終わってから解放できます。"), cx);
        return;
    };
    if !root.loaded.contains(&id) {
        root.toast(Toast::info("現在は履歴のみ表示しています。"), cx);
        return;
    }
    let bridge = root.bridge.clone();
    cx.spawn(async move |this, cx| {
        let verdict = bridge
            .request::<_, Value>("lite/release", serde_json::json!({"threadId":id}))
            .await;
        let _ = this.update(cx, |r, cx| {
            let message = if verdict.is_ok_and(|v| v["released"] == true) {
                "実行環境を解放しました。別のアプリで開けるまで約1分かかる場合があります。"
            } else {
                "実行環境を維持しました。実行中の処理、接続、キューを確認してください。"
            };
            r.toast(Toast::info(message), cx);
        });
    })
    .detach();
}
