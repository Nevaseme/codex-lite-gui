//! The page context menu (`browserSidebar.contextMenu.*`): a native menu at a right-click
//! in the page, as the original's Electron `Menu.popup`. Editable text and selections keep
//! WebKit's own menu.

use gpui::{ClipboardItem, Context, Point, Window, px};
use theme::{ActiveTheme as _, Appearance};
use url::Url;

use super::{BrowserTab, OpenBrowserTab, OpenBrowserWindow};
use crate::screens::sidebar::menu::{Item, native};

const fn item(id: &'static str, label: &'static str) -> Item {
    Item {
        id,
        label,
        accelerator: None,
        icon: None,
        submenu: &[],
    }
}

const INSPECT: Item = item("inspect", "Inspect");

/// The original's `Lke` template: a link gets the link items, then `Inspect`.
static LINK_ITEMS: [Item; 7] = [
    item("open-link-in-new-tab", "Open in new tab"),
    item("open-link-in-new-window", "Open in new window"),
    item("open-link-in-external-browser", "Open in external browser"),
    item("link-separator", ""),
    item("copy-link", "Copy link address"),
    item("copy-separator", ""),
    INSPECT,
];

/// Off a link the original shows the history items, then `Inspect`.
static PAGE_ITEMS: [Item; 5] = [
    item("back", "Back"),
    item("forward", "Forward"),
    item("reload", "Reload"),
    item("history-separator", ""),
    INSPECT,
];

impl BrowserTab {
    /// Shows the menu for a right-click at `(x, y)` in the page, over `link` when set.
    pub(super) fn context_menu(
        &mut self,
        x: f32,
        y: f32,
        link: Option<Url>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let items = if link.is_some() {
            &LINK_ITEMS[..]
        } else {
            &PAGE_ITEMS[..]
        };
        let enabled: Vec<bool> = items
            .iter()
            .map(|item| match item.id {
                "back" => self.can_go_back(),
                "forward" => self.can_go_forward(),
                "reload" => self.url().is_some(),
                _ => true,
            })
            .collect();
        let origin = self.page_bounds.origin;
        let at = Point::new(origin.x + px(x), origin.y + px(y));
        let dark = cx.theme().appearance == Appearance::Dark;
        let tab = cx.weak_entity();
        // AppKit tracks the menu in a nested event loop; release the tab borrow first.
        window.defer(cx, move |window, cx| {
            let selected = match native::popup(items, &enabled, at, dark, window) {
                Ok(outcome) => outcome.selected,
                Err(error) => {
                    eprintln!("codex-gpui: browser context menu: {error:#}");
                    None
                }
            };
            let Some(id) = selected.map(|index| items[index].id) else {
                return;
            };
            let link = link.map(String::from);
            if let Some(action) = link.as_deref().and_then(|link| link_action(id, link)) {
                return window.dispatch_action(action, cx);
            }
            match (id, link) {
                ("open-link-in-external-browser", Some(link)) => cx.open_url(&link),
                ("copy-link", Some(link)) => cx.write_to_clipboard(ClipboardItem::new_string(link)),
                (id, _) => {
                    let _ = tab.update(cx, |tab, cx| match id {
                        "back" => tab.go_back(cx),
                        "forward" => tab.go_forward(cx),
                        "reload" => tab.reload(false, cx),
                        "inspect" => tab.page.inspect(),
                        _ => {}
                    });
                }
            }
        });
    }
}

/// The in-app action for a link item; `Open in external browser` has none, it goes to the system.
fn link_action(id: &str, link: &str) -> Option<Box<dyn gpui::Action>> {
    match id {
        "open-link-in-new-tab" => Some(Box::new(OpenBrowserTab(Some(link.into())))),
        "open-link-in-new-window" => Some(Box::new(OpenBrowserWindow(link.into()))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_window_and_external_browser_take_different_paths() {
        let window = link_action("open-link-in-new-window", "https://a.test/").unwrap();
        assert!(window.as_any().is::<OpenBrowserWindow>());
        let tab = link_action("open-link-in-new-tab", "https://a.test/").unwrap();
        assert!(tab.as_any().is::<OpenBrowserTab>());
        assert!(link_action("open-link-in-external-browser", "https://a.test/").is_none());
    }
}
