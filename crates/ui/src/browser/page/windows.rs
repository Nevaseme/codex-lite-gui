//! Windows tabs own child HWNDs. No WebView2 process or profile is needed for chat.
#[path = "windows_controls.rs"]
mod controls;
use super::{Bounds, LoadError, PageChange, PageState, Pixels, Url, Window};
use async_channel::Sender;
use controls::Controls;
use raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, WindowHandle};
use std::{
    cell::{Cell, OnceCell, RefCell},
    rc::Rc,
};
use wry::{MemoryUsageLevel, PageLoadEvent, WebView, WebViewBuilder, WebViewExtWindows};

pub(in crate::browser) struct WebPage {
    app: gpui::AsyncApp,
    owner: gpui::AnyWindowHandle,
    view: Rc<OnceCell<Option<WebView>>>,
    pending: Rc<RefCell<Option<Url>>>,
    state: Rc<RefCell<PageState>>,
    changed: Sender<PageChange>,
    hidden: Cell<bool>,
    controls: Rc<Controls>,
    bounds: Cell<Option<Bounds<Pixels>>>,
}

// wry needs only the HWND while it creates the child. The GPUI handle is
// resolved immediately before creation, on its owning UI thread.
struct Parent(RawWindowHandle);
impl HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: Parent is private, constructed only for the live GPUI window
        // below, and never retained across an await or moved off this thread.
        Ok(unsafe { WindowHandle::borrow_raw(self.0) })
    }
}

fn web_url(s: &str) -> Option<Url> {
    Url::parse(s).ok().filter(|url| {
        matches!(url.scheme(), "http" | "https")
            && url.has_host()
            && url.username().is_empty()
            && url.password().is_none()
    })
}

impl WebPage {
    pub(super) fn new(
        window: &Window,
        changed: Sender<PageChange>,
        cx: &gpui::App,
    ) -> Option<Self> {
        HasWindowHandle::window_handle(window).ok()?;
        Some(Self {
            app: cx.to_async(),
            owner: window.window_handle(),
            view: Rc::new(OnceCell::new()),
            pending: Rc::new(RefCell::new(None)),
            state: Rc::new(RefCell::new(PageState::default())),
            changed,
            hidden: Cell::new(false),
            controls: Rc::default(),
            bounds: Cell::new(None),
        })
    }

    fn webview(&self) -> Option<&WebView> {
        self.view.get().and_then(Option::as_ref)
    }

    fn create(
        window: &Parent,
        state: &Rc<RefCell<PageState>>,
        changed: &Sender<PageChange>,
        controls: &Rc<Controls>,
    ) -> Option<WebView> {
        let dir = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join("CodexLite")
            .join("WebView2");
        std::fs::create_dir_all(&dir).ok()?;
        let mut profile = wry::WebContext::new(Some(dir));
        let (titles, loads, tabs) = (changed.clone(), changed.clone(), changed.clone());
        let (title_state, load_state) = (state.clone(), state.clone());
        let downloads = changed.clone();
        let nav = controls.clone();
        let view = WebViewBuilder::new_with_web_context(&mut profile)
            .with_visible(false)
            .with_focused(false)
            .with_devtools(false)
            .with_autoplay(false)
            .with_clipboard(false)
            .with_navigation_handler(|url| url == "about:blank" || web_url(&url).is_some())
            .with_new_window_req_handler(move |target, _| {
                if let Some(url) = web_url(&target) {
                    let _ = tabs.try_send(PageChange::NewWindow(url));
                }
                wry::NewWindowResponse::Deny
            })
            .with_download_completed_handler(move |address, path, ok| {
                if ok
                    && let Some(path) = path
                    && let Some(url) = web_url(&address)
                {
                    let item = crate::screens::settings::browser_settings::Download {
                        path,
                        source: url.origin().ascii_serialization(),
                        time: chrono::Utc::now().timestamp_millis(),
                    };
                    let _ = downloads.try_send(PageChange::Downloaded(item));
                }
            })
            .with_document_title_changed_handler(move |title| {
                title_state.borrow_mut().title = title;
                let _ = titles.try_send(PageChange::Changed);
            })
            .with_on_page_load_handler(move |event, address| {
                let Some(url) = web_url(&address) else { return };
                let loading = matches!(event, PageLoadEvent::Started);
                {
                    let mut page = load_state.borrow_mut();
                    page.url = Some(url);
                    page.loading = loading;
                }
                let _ = loads.try_send(if loading {
                    nav.reset();
                    PageChange::DocumentStarted
                } else {
                    PageChange::Finished
                });
            })
            .build_as_child(window)
            .ok()?;
        controls.install(&view.webview(), changed).ok()?;
        Some(view)
    }

    pub(super) fn load(&mut self, url: &Url) {
        if web_url(url.as_str()).is_none() {
            let _ = self.changed.try_send(PageChange::Failed(LoadError {
                url: url.clone(),
                code: "ERR_DISALLOWED_URL_SCHEME",
            }));
            return;
        }
        if self.view.get().is_some() {
            Self::navigate(self.webview(), url.clone(), &self.changed);
            return;
        }
        // WebView2 creation pumps Win32 messages. Holding App or Window here
        // re-enters a GPUI update (RefCell already borrowed). Start outside the
        // update and coalesce edits to the address while the engine initializes.
        if self.pending.replace(Some(url.clone())).is_some() {
            return;
        }
        let controls = self.controls.clone();
        let slot = Rc::downgrade(&self.view);
        let (state, changed, pending, owner) = (
            self.state.clone(),
            self.changed.clone(),
            self.pending.clone(),
            self.owner,
        );
        self.app
            .spawn(async move |cx| {
                if slot.strong_count() == 0 {
                    return;
                }
                let handle = owner
                    .update(cx, |_, win, _| {
                        HasWindowHandle::window_handle(win).ok().map(|h| h.as_raw())
                    })
                    .ok()
                    .flatten();
                let view =
                    handle.and_then(|h| Self::create(&Parent(h), &state, &changed, &controls));
                let Some(slot) = slot.upgrade() else { return };
                let _ = slot.set(view);
                let target = pending.take();
                if let Some(url) = target {
                    Self::navigate(slot.get().and_then(Option::as_ref), url, &changed);
                }
            })
            .detach();
    }

    fn navigate(view: Option<&WebView>, url: Url, changed: &Sender<PageChange>) {
        if view.is_none_or(|view| view.load_url(url.as_str()).is_err()) {
            let _ = changed.try_send(PageChange::Failed(LoadError {
                url,
                code: "ERR_WEBVIEW2_UNAVAILABLE",
            }));
        }
    }

    pub(super) fn back(&mut self) {
        if let Some(v) = self.webview() {
            let _ = v.go_back();
        }
    }

    pub(super) fn forward(&mut self) {
        if let Some(v) = self.webview() {
            let _ = v.go_forward();
        }
    }

    pub(super) fn reload(&mut self, _hard: bool) {
        if let Some(v) = self.webview() {
            let _ = v.reload();
        }
    }

    pub(super) fn state(&self) -> PageState {
        let mut state = self.state.borrow().clone();
        if let Some(view) = self.webview() {
            state.can_go_back = view.can_go_back().unwrap_or(false);
            state.can_go_forward = view.can_go_forward().unwrap_or(false);
            if !state.loading
                && let Ok(url) = view.url()
                && let Some(url) = web_url(&url)
            {
                state.url = Some(url);
            }
        }
        state
    }

    pub(super) fn place(&self, bounds: Bounds<Pixels>) {
        let Some(view) = self.webview() else { return };
        let n = |pixels: Pixels| f64::from(f32::from(pixels));
        if self.bounds.get() != Some(bounds) {
            let rect = wry::Rect {
                position: wry::dpi::LogicalPosition::new(n(bounds.origin.x), n(bounds.origin.y))
                    .into(),
                size: wry::dpi::LogicalSize::new(n(bounds.size.width), n(bounds.size.height))
                    .into(),
            };
            if view.set_bounds(rect).is_err() {
                return;
            }
            self.bounds.set(Some(bounds));
        }
        self.sync_visibility();
    }

    pub(super) fn set_hidden(&self, hidden: bool) {
        self.hidden.set(hidden);
        self.sync_visibility();
    }

    fn sync_visibility(&self) {
        let Some(view) = self.webview() else { return };
        let show =
            !self.hidden.get() && self.bounds.get().is_some() && self.state.borrow().url.is_some();
        if show == self.controls.visible.get() {
            return;
        }
        if view.set_visible(show).is_ok() {
            self.controls.visible.set(show);
            if !show {
                self.controls.pending_download_cancel();
            }
            let _ = view.set_memory_usage_level(if show {
                MemoryUsageLevel::Normal
            } else {
                MemoryUsageLevel::Low
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::web_url;

    #[test]
    fn accepts_web_pages_only() {
        assert!(web_url("http://127.0.0.1:5173/").is_some());
        assert!(web_url("https://example.org/").is_some());
        for blocked in [
            "javascript:alert(1)",
            "file:///C:/",
            "data:text/html,x",
            "codex://settings",
            "https://user:pw@example.org",
        ] {
            assert!(web_url(blocked).is_none());
        }
    }
}
