//! Settings ▸ Appshots (`appshots-settings-*.js`): the double-modifier hotkey, where an
//! appshot goes, Mini preference and sound. The app registers the hotkey from the
//! stored host settings.

use super::{SettingsPane, settings_row};
use gpui::{Context, Div, Window};
use theme::Theme;

#[cfg(not(windows))]
const HOTKEYS: &[(&str, &str)] = &[
    ("DoubleCommand", "⌘ + ⌘"),
    ("DoubleOption", "⌥ + ⌥"),
    ("DoubleShift", "⇧ + ⇧"),
    ("none", "None"),
];
#[cfg(not(windows))]
const HOTKEY_DETAILS: &[(&str, &str)] = &[
    ("DoubleCommand", "Press both ⌘ keys simultaneously"),
    ("DoubleOption", "Press both ⌥ keys simultaneously"),
    ("DoubleShift", "Press both ⇧ keys simultaneously"),
];
#[cfg(not(windows))]
const DESTINATIONS: &[(&str, &str)] = &[
    ("automatic", "Automatic"),
    ("last-chat", "Current chat"),
    ("new-chat", "New chat"),
];
#[cfg(not(windows))]
const DESTINATION_DETAILS: &[(&str, &str)] = &[
    (
        "automatic",
        "Uses the current chat if used recently, otherwise starts a new chat. In Mini, always starts a new chat",
    ),
    ("last-chat", "Always use the current chat"),
    ("new-chat", "Always start a new chat"),
];

impl SettingsPane {
    pub(super) fn appshots_page(
        &mut self,
        t: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<(&'static str, Vec<Div>)> {
        #[cfg(windows)]
        return vec![(
            "ウィンドウの添付",
            vec![
                settings_row(
                    "添付先",
                    Some("自動では、直近60秒以内に使ったチャットを優先します。"),
                    self.segmented(
                        "host.appshotDestination",
                        "last-chat",
                        &[
                            ("automatic", "自動"),
                            ("last-chat", "現在のチャット"),
                            ("new-chat", "新規"),
                        ],
                        t,
                        window,
                        cx,
                    ),
                    t,
                ),
                settings_row(
                    "取得できた文字も添付",
                    Some(
                        "選択したウィンドウの画面外の文字も含む場合があります。送信前に添付を確認できます。",
                    ),
                    self.toggle("host.lite-appshot-text", false, t, window, cx),
                    t,
                ),
            ],
        )];
        #[cfg(not(windows))]
        {
            let hotkey = self.select_menu(
                "host.appshotHotkey",
                HOTKEYS,
                None,
                |s| s.with_details(HOTKEY_DETAILS),
                cx,
            );
            let destination = self.select_menu(
                "host.appshotDestination",
                DESTINATIONS,
                None,
                |s| s.with_details(DESTINATION_DETAILS),
                cx,
            );
            let rows = vec![
                settings_row(
                    "Hotkey",
                    Some("Take an appshot to show ChatGPT your frontmost window"),
                    hotkey,
                    t,
                ),
                settings_row(
                    "Appshot destination",
                    Some("Choose where appshots go when you use the hotkey"),
                    destination,
                    t,
                ),
                settings_row(
                    "Use Mini when visible",
                    Some("When Mini isn't visible, Appshots use your chosen destination"),
                    self.toggle("host.appshotAlwaysSendToMini", false, t, window, cx),
                    t,
                ),
                settings_row(
                    "Play sound effect",
                    None,
                    self.toggle("host.appshotSoundEnabled", true, t, window, cx),
                    t,
                ),
            ];
            vec![("", rows)]
        }
    }
}
