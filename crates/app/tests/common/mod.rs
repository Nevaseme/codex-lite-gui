//! Shared harness of the headless app tests: the real [`app::Root`] on a replayed
//! app-server, driven by mouse and key events. Host history starts from the recorded oracle.

#![allow(dead_code)]

use anyhow::{Context as _, Result, anyhow, ensure};
use app::{Root, Route, SidePanel, State, ThemeSetting};
use bridge::{Bridge, Event, RpcError};
use gpui::{
    Action, AnyWindowHandle, App, AppContext as _, Entity, EntityInputHandler as _, Focusable as _,
    HeadlessAppContext, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PlatformInput, Point, ScrollDelta, ScrollWheelEvent, TouchPhase, point, px, size,
};
use image::RgbaImage;
use serde_json::{Value, json};
use std::io::{BufRead as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Poll, Wake, Waker};
use std::time::{Duration, Instant};
use std::{env, fs, io, pin::pin, thread};
use ui::Shell;
use ui::composer::Composer;
use ui::screens::settings::AppServer;

pub const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
fn target_tmpdir() -> PathBuf {
    option_env!("CARGO_TARGET_TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir)
}
/// The fixtures' project (`thread/start` cwd).
pub const CWD: &str = "/tmp/cgx-mac/proj";
/// Recents order of readback.jsonl's `thread/list`.
pub const GREETING: &str = "01a13de9-c48a-7b20-8382-db900881cb99";
pub const SUBTRACT: &str = "01a13de9-6fff-78e1-84fc-ebb3a2dc873f";
pub const EXPLAIN: &str = "01a13de9-35ed-7c72-a36a-68eeb2f4e1ee";
pub const GREETING_PROMPT: &str = "Change the greeting in hello.py to \"Hello, Codex\".";
/// Ends a `Result<()>` test early on a host without the macOS Metal replay, and says so.
#[allow(unused_macros)] // each test target includes this module; only some use the macro
macro_rules! skip_unless_macos {
    ($test:expr) => {
        if !cfg!(target_os = "macos") {
            eprintln!("skipped {}: the Metal replay requires macOS", $test);
            return Ok(());
        }
    };
}
#[allow(unused_imports)]
pub(crate) use skip_unless_macos;

/// Hang guard for [`Fx::wait`], not a speed bound: the replay child and the test share the CPU
/// with the whole nextest run, and CI hosts at load 200+ stalled startup and thread opens past
/// the old 30 s (#1635, #1646). A real hang still fails here, long before the job limit.
pub const TIMEOUT: Duration = Duration::from_secs(600);
/// The original capture clock's base, not its unrecorded historical screenshot instant.
pub const CAPTURE_CLOCK: ui::screens::thread::view::Clock = ui::screens::thread::view::Clock {
    utc_offset: -7 * 3600,
    pinned_now: Some(1_792_083_600),
    elapsed_since: None,
};

pub fn replay_adapter(recording: &Path) -> Result<Vec<Value>> {
    let stem = recording
        .file_stem()
        .and_then(|s| s.to_str())
        .context("recording name")?;
    let target = match stem {
        "ms4" => "stream_fade",
        "logout" => "account_logout",
        "mobile-mfa" => "host",
        name => name,
    };
    ensure!(
        target != "replay"
            && Path::new(ROOT)
                .join("crates/app/tests")
                .join(format!("{target}.rs"))
                .is_file(),
        "unsupported recording contract {stem:?}: no dedicated adapter"
    );
    let log = (stem == "s017")
        .then(|| target_tmpdir().join(format!("replay-{stem}-{}.log", std::process::id())));
    let mut command = Command::new(env!("CARGO"));
    command.current_dir(ROOT).args([
        "test",
        "-p",
        "app",
        "--test",
        target,
        "--",
        "--test-threads=1",
        "--nocapture",
    ]);
    if let Some(log) = &log {
        command.env("CGX_REPLAY_REQUEST_LOG", log);
    }
    let status = command
        .status()
        .with_context(|| format!("run {target} adapter for {stem}"))?;
    ensure!(status.success(), "{target} adapter failed: {status}");
    let Some(log) = log else {
        return Ok(Vec::new());
    };
    let requests = fs::read_to_string(&log)?
        .lines()
        .map(serde_json::from_str)
        .collect::<serde_json::Result<Vec<Value>>>()?;
    fs::remove_file(log)?;
    Ok(requests)
}

/// Titlebar and rail buttons (inventory §2.2, §3): the 32 px sidebar toggle at x 88 y 7, 36 px
/// rail buttons at x 8. Back and Forward move with the sidebar: click them with
/// [`Fx::click_id`].
pub const TOGGLE_SIDEBAR: (f32, f32) = (104., 23.);
pub const RAIL_HOME: (f32, f32) = (26., 70.);
pub const RAIL_SPACE: (f32, f32) = (26., 114.);
pub const RAIL_SCHEDULED: (f32, f32) = (26., 158.);
/// Sidebar `Search`.
pub const SEARCH: (f32, f32) = (314., 70.);
/// The main panel at 1280x832 with the sidebar open.
pub const MAIN_PANEL: [f32; 4] = [340., 44., 936., 784.];
/// The sidebar panel.
pub const SIDEBAR_PANEL: [f32; 4] = [52., 44., 288., 784.];

// --- Harness ---

/// Returns in-memory host settings with the original baseline's recorded announcement history.
/// Fails if the oracle has no history array. Fresh recordings must supply their own initial history.
pub fn recorded_host_settings() -> Result<app::host_settings::Settings> {
    let mut original: Value =
        serde_json::from_slice(&fs::read(format!("{ROOT}/tools/route1/oracle.json"))?)?;
    let history = original["persisted-atoms"]["state"]["seen-model-upgrade-list"].take();
    ensure!(history.is_array(), "original host history is missing");
    let mut settings = app::host_settings::Settings::default();
    settings.write("seen-model-upgrade-list", history)?;
    settings.write("primary-number-shortcut-target", json!("sidebar"))?;
    Ok(settings)
}

#[cfg(target_os = "macos")]
pub fn install_panic_hook() {
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    INSTALLED.call_once(|| {
        std::panic::set_hook(Box::new(|info| {
            use std::io::Write as _;
            let _ = writeln!(std::io::stderr(), "{info}");
            std::process::exit(101);
        }));
    });
}

/// The app on a replayed app-server in a headless window.
pub struct Fx {
    pub cx: HeadlessAppContext,
    pub root: Entity<Root>,
    pub window: AnyWindowHandle,
    pub theme: &'static str,
    /// Window size in CSS px.
    pub size: (f32, f32),
    /// Client-message log of the proxy app-server ([`Fx::captured`]).
    log: Option<PathBuf>,
    /// The per-run desktop host storage, removed with the run.
    _host_home: tempfile::TempDir,
}

/// gpui keeps the app's tasks, and with them the app-server connection, past the context's
/// drop: close it, or each replay keeps two pipes open and a long target runs out of file
/// descriptors (macOS allows 256).
impl Drop for Fx {
    fn drop(&mut self) {
        let server = self.cx.update(|cx| {
            cx.try_global::<ui::screens::settings::AppServer>()
                .map(|s| s.0.clone())
        });
        if let Some(server) = server {
            server.close();
        }
    }
}

/// Keystroke for the default `switchToMode<n>` shortcut on this platform.
pub fn mode_key(n: u8) -> &'static str {
    match (cfg!(target_os = "macos"), n) {
        (true, 1) => "ctrl-1",
        (true, 2) => "ctrl-2",
        (true, _) => "ctrl-3",
        (false, 1) => "alt-1",
        (false, 2) => "alt-2",
        (false, _) => "alt-3",
    }
}

impl Fx {
    /// Dark, 1280x832, readback only.
    pub fn new() -> Result<Self> {
        Self::with("dark", (1280., 832.), None, |_| {})
    }

    /// The app on an app-server that exits at once: the crash page (SH-145).
    pub fn crashed() -> Result<Self> {
        Self::crashed_on(Bridge::spawn(Command::new("false"))?)
    }

    /// The app on an app-server that could not start: the crash page as well.
    pub fn unstarted() -> Result<Self> {
        Self::crashed_on(Bridge::failed())
    }

    fn crashed_on((bridge, events): (Bridge, async_channel::Receiver<Event>)) -> Result<Self> {
        Self::boot(
            "dark",
            (1280., 832.),
            bridge,
            events,
            recorded_host_settings()?,
            Route::Home,
            false,
        )
    }

    /// The app before `initialize` answers: the startup loader (SH-147) is showing.
    pub fn loading() -> Result<Self> {
        let lines = script(None, |_| {})?;
        let (bridge, events) = Bridge::replay(&write_script(&lines)?)?;
        Self::boot(
            "dark",
            (1280., 832.),
            bridge,
            events,
            recorded_host_settings()?,
            Route::Home,
            false,
        )
    }

    /// `session` (under fixtures/) is appended to readback.jsonl; `edit` rewrites each
    /// recorded line first.
    pub fn with(
        theme: &'static str,
        size: (f32, f32),
        session: Option<&str>,
        edit: fn(&mut Value),
    ) -> Result<Self> {
        Self::open(theme, size, script(session, edit)?)
    }

    /// Dark, 1280x832, on the replay script `lines` ([`script`] plus crafted lines).
    pub fn scripted(lines: Vec<Value>) -> Result<Self> {
        Self::open("dark", (1280., 832.), lines)
    }

    pub fn open(theme: &'static str, size: (f32, f32), lines: Vec<Value>) -> Result<Self> {
        let (bridge, events) = Bridge::replay(&write_script(&lines)?)?;
        Self::boot(
            theme,
            size,
            bridge,
            events,
            recorded_host_settings()?,
            Route::Home,
            true,
        )
    }

    /// Like [`Fx::open`], but the app-server is this test binary again as a proxy
    /// ([`proxy_child`]) that logs every client message: read them with [`Fx::sent`]. The
    /// binary must have a `#[test] fn proxy() { proxy_child() }`. Uses the recorded host history.
    pub fn captured(theme: &'static str, size: (f32, f32), lines: Vec<Value>) -> Result<Self> {
        Self::captured_with_host_settings(theme, size, lines, recorded_host_settings()?)
    }

    /// Like [`Fx::captured`], but installs `settings` before [`Root`] starts.
    /// Use the genuine recording's initial host settings for fresh-state or reload checks.
    pub fn captured_with_host_settings(
        theme: &'static str,
        size: (f32, f32),
        lines: Vec<Value>,
        settings: app::host_settings::Settings,
    ) -> Result<Self> {
        Self::captured_at(theme, size, lines, settings, Route::Home)
    }

    pub fn captured_at(
        theme: &'static str,
        size: (f32, f32),
        lines: Vec<Value>,
        settings: app::host_settings::Settings,
        route: Route,
    ) -> Result<Self> {
        let script = write_script(&lines)?;
        let log = env::var_os("CGX_REPLAY_REQUEST_LOG")
            .map(PathBuf::from)
            .unwrap_or_else(|| script.with_extension("log"));
        fs::write(&log, "")?;
        let (bridge, events) = Bridge::spawn(proxy_command(&script, &log)?)?;
        let mut fx = Self::boot(theme, size, bridge, events, settings, route, true)?;
        fx.log = Some(log);
        Ok(fx)
    }

    pub fn on_route(route: Route) -> Result<Self> {
        let lines = script(None, |_| {})?;
        let (bridge, events) = Bridge::replay(&write_script(&lines)?)?;
        Self::boot(
            "dark",
            (1280., 832.),
            bridge,
            events,
            recorded_host_settings()?,
            route,
            true,
        )
    }

    pub(super) fn boot(
        theme: &'static str,
        (w, h): (f32, f32),
        bridge: Bridge,
        events: async_channel::Receiver<Event>,
        settings: app::host_settings::Settings,
        route: Route,
        wait_ready: bool,
    ) -> Result<Self> {
        #[cfg(target_os = "macos")]
        install_panic_hook();
        let clock = ui::screens::thread::view::Clock {
            elapsed_since: Some(Instant::now()),
            ..CAPTURE_CLOCK
        };
        // Linux checks need layout and input; macOS captures need the native renderer.
        #[cfg(not(target_os = "linux"))]
        let renderer = gpui_platform::current_headless_renderer;
        #[cfg(target_os = "linux")]
        let renderer = || Ok(None);
        let mut cx = HeadlessAppContext::with_platform(
            textsys::text_system(),
            Arc::new(theme::Assets),
            renderer,
        );
        cx.update(|cx| {
            theme::load_fonts(cx);
            cx.set_global(match theme {
                "light" => theme::Theme::light(),
                _ => theme::Theme::dark(),
            });
            cx.set_global(settings);
            app::init(cx);
        });
        // The replay answers on its own threads: let the scheduler wait for real I/O.
        cx.allow_parking();
        let window = cx.open_window(size(px(w), px(h)), |window, cx| {
            let theme = match theme {
                "light" => ThemeSetting::Light,
                _ => ThemeSetting::Dark,
            };
            let state = State {
                route,
                theme,
                ..State::default()
            };
            cx.new(|cx| Root::new(state, bridge, events, CWD.into(), window, cx).with_clock(clock))
        })?;
        let root = cx.read_window(&window, |root, _| root)?;
        // Never the user's `CODEX_HOME`: its project rows move the recorded sidebar layout.
        // No project state yet; a scenario that expects rows installs its own host.
        let host_home = tempfile::tempdir()?;
        let settings = cx.update(|cx| cx.try_global::<app::host_settings::Settings>().cloned());
        let host = Arc::new(ActivityFixtureHost(
            app::host::LocalHost::new(host_home.path()).with_settings(settings),
        ));
        cx.update(|cx| root.update(cx, |root, cx| root.set_host(host, cx)));
        let mut fx = Self {
            cx,
            root,
            window: window.into(),
            theme,
            size: (w, h),
            log: None,
            _host_home: host_home,
        };
        if wait_ready {
            fx.wait("startup", |fx| fx.read(|r, _| r.ready()))?;
        }
        Ok(fx)
    }

    /// Every message the app sent to the app-server, oldest first, as `{method, params?}`
    /// (`id` stripped) or, for an answer to a server request, `{reply: id, result}`. Needs
    /// [`Fx::captured`].
    pub fn sent(&mut self) -> Result<Vec<Value>> {
        let log = self.log.clone().context("not a captured Fx")?;
        let bridge = self.cx.update(|cx| cx.global::<AppServer>().0.clone());
        proxy_sent(&bridge, &log)
    }

    pub fn read<R>(&self, f: impl FnOnce(&Root, &App) -> R) -> R {
        self.root.read_with(&self.cx, f)
    }

    pub fn route(&self) -> Route {
        self.read(|r, _| r.route().clone())
    }

    pub fn shell<R>(&self, f: impl FnOnce(&Shell) -> R) -> R {
        self.read(|r, cx| f(r.shell().read(cx)))
    }

    pub fn sidebar_open(&self) -> bool {
        self.shell(|s| s.sidebar_open)
    }

    pub fn composer(&self) -> Entity<Composer> {
        self.read(|r, cx| r.composer(cx))
    }

    pub fn focus_composer(&mut self) -> Result<()> {
        let composer = self.composer();
        self.cx.update_window(self.window, |_, window, cx| {
            composer.focus_handle(cx).focus(window, cx)
        })
    }

    pub fn composer_text(&mut self) -> Result<String> {
        let composer = self.composer();
        self.cx
            .update_window(self.window, |_, window, cx| {
                composer.update(cx, |c, cx| {
                    c.text_for_range(0..usize::MAX, &mut None, window, cx)
                })
            })?
            .ok_or_else(|| anyhow!("the composer returned no text"))
    }

    pub fn composer_focused(&mut self) -> Result<bool> {
        let composer = self.composer();
        self.cx.update_window(self.window, |_, window, cx| {
            composer.focus_handle(cx).is_focused(window)
        })
    }

    pub fn thread_id(&self) -> Option<String> {
        self.read(|r, cx| Some(r.thread()?.read(cx).id().to_owned()))
    }

    /// Runs the app until `done`, polling the replay's I/O, for at most [`TIMEOUT`].
    pub fn wait(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) -> Result<()> {
        let started = Instant::now();
        loop {
            self.cx.run_until_parked();
            if done(self) {
                return Ok(());
            }
            ensure!(started.elapsed() < TIMEOUT, "timed out waiting for {what}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// The route shows thread `id`, read with `thread/read`.
    pub fn wait_thread(&mut self, id: &str) -> Result<()> {
        self.wait(&format!("thread {id}"), |fx| {
            fx.route() == Route::Thread(id.into()) && fx.thread_id().as_deref() == Some(id)
        })
    }

    pub fn input(&mut self, event: PlatformInput) -> Result<()> {
        self.cx.update_window(self.window, |_, window, cx| {
            window.dispatch_event(event, cx);
        })?;
        self.cx.run_until_parked();
        Ok(())
    }

    /// Advances the test clock and renders the next animation frame.
    pub fn advance(&mut self, duration: Duration) -> Result<()> {
        self.cx.advance_clock(duration);
        // Present virtual-time captures without the inactive window's wall-clock throttle.
        self.cx
            .test_window(self.window)
            .simulate_frame_request(gpui::RequestFrameOptions {
                require_presentation: true,
                ..Default::default()
            });
        self.cx.run_until_parked();
        Ok(())
    }

    pub fn hover(&mut self, (x, y): (f32, f32)) -> Result<()> {
        self.input(PlatformInput::MouseMove(MouseMoveEvent {
            position: point(px(x), px(y)),
            pressed_button: None,
            modifiers: Modifiers::default(),
        }))
    }

    /// Scrolls the wheel at `at` by `dy` CSS px (negative: down the page).
    pub fn scroll(&mut self, at: (f32, f32), dy: f32) -> Result<()> {
        self.hover(at)?;
        self.wheel(
            at,
            ScrollDelta::Pixels(point(px(0.), px(dy))),
            TouchPhase::Moved,
        )
    }

    /// One wheel event at `at`, the pointer already there. macOS sends a trackpad flick's
    /// momentum events after the `Ended` phase; gpui_macos reports them as `Moved` pixels.
    pub fn wheel(
        &mut self,
        at: (f32, f32),
        delta: ScrollDelta,
        touch_phase: TouchPhase,
    ) -> Result<()> {
        self.input(PlatformInput::ScrollWheel(ScrollWheelEvent {
            position: point(px(at.0), px(at.1)),
            delta,
            modifiers: Modifiers::default(),
            touch_phase,
        }))
    }

    pub fn click(&mut self, at: (f32, f32)) -> Result<()> {
        self.press(at, MouseButton::Left)
    }

    /// Clicks the center of the element whose debug selector is `id`.
    pub fn click_id(&mut self, id: &str) -> Result<()> {
        let center = self
            .cx
            .debug_bounds(self.window, id)?
            .with_context(|| format!("no {id} element"))?
            .center();
        self.click((center.x.into(), center.y.into()))
    }

    pub fn right_click(&mut self, at: (f32, f32)) -> Result<()> {
        self.press(at, MouseButton::Right)
    }

    /// Moves to `at`, then presses and releases `button`.
    pub fn press(&mut self, at: (f32, f32), button: MouseButton) -> Result<()> {
        self.hover(at)?;
        let position: Point<_> = point(px(at.0), px(at.1));
        self.input(PlatformInput::MouseDown(MouseDownEvent {
            button,
            position,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        }))?;
        self.input(PlatformInput::MouseUp(MouseUpEvent {
            button,
            position,
            modifiers: Modifiers::default(),
            click_count: 1,
        }))
    }

    /// Presses the left button at `from`, moves to `to` in `moves` equal steps, releases.
    pub fn drag(&mut self, from: (f32, f32), to: (f32, f32), moves: u32) -> Result<()> {
        self.hover(from)?;
        self.input(PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: point(px(from.0), px(from.1)),
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        }))?;
        let moves = moves.max(1);
        for i in 1..=moves {
            let t = i as f32 / moves as f32;
            self.input(PlatformInput::MouseMove(MouseMoveEvent {
                position: point(
                    px(from.0 + (to.0 - from.0) * t),
                    px(from.1 + (to.1 - from.1) * t),
                ),
                pressed_button: Some(MouseButton::Left),
                modifiers: Modifiers::default(),
            }))?;
        }
        self.input(PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position: point(px(to.0), px(to.1)),
            modifiers: Modifiers::default(),
            click_count: 1,
        }))
    }

    /// Resizes the window to `w` x `h` CSS px.
    pub fn resize(&mut self, w: f32, h: f32) -> Result<()> {
        self.cx
            .simulate_window_resize(self.window, size(px(w), px(h)));
        self.cx.run_until_parked();
        self.size = (w, h);
        Ok(())
    }

    /// Space-separated keystrokes, e.g. `"cmd-shift-["`.
    pub fn keys(&mut self, keys: &str) -> Result<()> {
        for key in keys.split(' ') {
            let stroke = Keystroke::parse(key)?;
            self.cx.update_window(self.window, |_, window, cx| {
                window.dispatch_keystroke(stroke, cx);
            })?;
            self.cx.run_until_parked();
        }
        Ok(())
    }

    pub fn type_text(&mut self, s: &str) -> Result<()> {
        self.cx.update_window(self.window, |_, window, cx| {
            for c in s.chars() {
                let key = c.to_string();
                window.dispatch_keystroke(
                    Keystroke {
                        key,
                        ..Default::default()
                    },
                    cx,
                );
            }
        })?;
        self.cx.run_until_parked();
        Ok(())
    }

    /// Clicks `menu` ▸ `item` of [`app::menus`]: dispatches its action like the menu bar.
    pub fn menu(&mut self, menu: &str, item: &str) -> Result<()> {
        let action = app::menus()
            .into_iter()
            .filter(|m| m.name == menu)
            .flat_map(|m| m.items)
            .find_map(|i| match i {
                gpui::MenuItem::Action { name, action, .. } if name == item => Some(action),
                _ => None,
            })
            .with_context(|| format!("no menu item {menu} ▸ {item}"))?;
        self.action(action)
    }

    pub fn action(&mut self, action: Box<dyn Action>) -> Result<()> {
        self.cx.update_window(self.window, |_, window, cx| {
            window.dispatch_action(action, cx);
        })?;
        self.cx.run_until_parked();
        Ok(())
    }

    pub fn shot(&mut self) -> Result<RgbaImage> {
        self.advance(Duration::ZERO)?;
        self.cx.capture_screenshot(self.window)
    }

    /// Matches the reference pointer and caret preparation without changing keyboard focus.
    pub fn reference_shot(&mut self) -> Result<RgbaImage> {
        self.hover(((self.size.0 * 0.6).round(), 6.))?;
        self.cx.update_window(self.window, |_, window, cx| {
            Composer::set_caret_transparent(cx, true);
            window.refresh();
        })?;
        let image = self
            .advance(Duration::ZERO)
            .and_then(|()| parity::capture_frozen(&mut self.cx, self.window));
        self.cx.update_window(self.window, |_, window, cx| {
            Composer::set_caret_transparent(cx, false);
            window.refresh();
        })?;
        image
    }

    pub fn capture_evidence(&mut self, variable: &str, name: &str) -> Result<()> {
        if let Some(dir) = env::var_os(variable) {
            fs::create_dir_all(&dir)?;
            self.reference_shot()?
                .save(Path::new(&dir).join(name).with_extension("png"))?;
        }
        Ok(())
    }

    /// Center of a Settings nav row in 26.1120's capture (`refs/settings` is still 26.1029).
    pub fn settings_nav(&self, label: &str) -> Result<(f32, f32)> {
        let top = match label {
            "Appearance" => 374.,
            "Notifications" => 405.,
            "Configuration" => 467.,
            "Keyboard shortcuts" => 560.,
            "Import" => 640.,
            "Device storage" => 702.,
            _ => anyhow::bail!("no 26.1120 settings nav row {label:?}"),
        };
        Ok((196., top + 15.))
    }

    /// Center of the original's element: a node with this `aria-label`, else the first text
    /// starting with `key`, in refs-26.1029/<screen>/dark@1280x832.spec.json.
    pub fn at(&self, screen: &str, key: &str) -> Result<(f32, f32)> {
        let path = format!("{ROOT}/refs-26.1029/{screen}/dark@1280x832.spec.json");
        let spec: Value = serde_json::from_slice(&fs::read(&path).context(path.clone())?)?;
        let rect = spec["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|n| n["label"] == key)
            .or_else(|| {
                spec["texts"].as_array().into_iter().flatten().find(|t| {
                    t["text"]
                        .as_str()
                        .is_some_and(|s| s.trim().starts_with(key))
                })
            })
            .map(|n| &n["rect"])
            .with_context(|| format!("{path}: no element {key:?}"))?;
        let r: [f32; 4] = serde_json::from_value(rect.clone())?;
        Ok((r[0] + r[2] / 2., r[1] + r[3] / 2.))
    }

    /// Diffs the window against `refs-26.1029/<screen>/<theme>@<W>x<H>.png`. Dark compares in
    /// the original's neutrals ([`parity::reference_dark`]), then restores the shipped theme.
    pub fn parity(&mut self, screen: &str) -> Result<String> {
        // The Explore dot follows the original's seen-destination state, which no recording
        // holds: draw it when the reference has the dot (`absolute -end-0.5 -top-0.5`).
        let path = format!(
            "{ROOT}/refs-26.1029/{screen}/{}@{}x{}.spec.json",
            self.theme, self.size.0, self.size.1
        );
        let spec: Value = serde_json::from_slice(&fs::read(&path).context(path.clone())?)?;
        let dot = spec["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|n| n["cls"] == "absolute -end-0.5 -top-0.5");
        // Set it on Root after the recorded catalog's load: the load and a page route's render
        // otherwise put the app's own state back over a value set on the shell.
        self.wait("navigation destinations", |fx| {
            !fx.read(|root, _| root.destinations_loading())
        })?;
        self.root.update(&mut self.cx, |root, cx| {
            root.set_unread_destinations(dot.then(|| ["unseen".into()].into()), cx)
        });
        let dark = self.theme != "light";
        if dark {
            self.cx.update(|cx| cx.set_global(parity::reference_dark()));
        }
        let port = self.reference_shot();
        if dark {
            self.cx.update(|cx| cx.set_global(theme::Theme::dark()));
        }
        parity_image(screen, self.theme, &port?)
    }
}

/// Loads the baseline, optional scenario, and projected session settings; `edit` rewrites each line.
pub fn script(session: Option<&str>, edit: fn(&mut Value)) -> Result<Vec<Value>> {
    let mut lines = Vec::new();
    for file in std::iter::once("readback.jsonl")
        .chain(session)
        .chain(std::iter::once("sessions/thread-settings.jsonl"))
    {
        let path = format!("{ROOT}/fixtures/{file}");
        let text = fs::read_to_string(&path).with_context(|| path.clone())?;
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let mut v: Value = serde_json::from_str(line)?;
            edit(&mut v);
            lines.push(v);
        }
    }
    // The app opens a chat with a header read and a newest-first turns page; the recording
    // holds the original's single full read. Exact params: the replay otherwise answers in
    // recording order per method.
    let threads: Vec<Value> = lines
        .iter()
        .filter_map(|l| l.pointer("/msg/result/thread"))
        .filter(|t| t["turns"].is_array())
        .cloned()
        .collect();
    for mut thread in threads {
        let id = thread["id"].clone();
        let mut turns = thread["turns"].take();
        thread["turns"] = json!([]);
        let mut read = exchange("thread/read", json!({ "thread": thread }));
        read[0]["msg"]["params"] = json!({"threadId": id, "includeTurns": false});
        turns.as_array_mut().expect("turns").reverse();
        let mut page = exchange(
            "thread/turns/list",
            json!({"data": turns, "nextCursor": null}),
        );
        page[0]["msg"]["params"] = json!({
            "threadId": id, "cursor": null, "limit": 10,
            "itemsView": "full", "sortDirection": "desc",
        });
        lines.extend(read);
        lines.extend(page);
    }
    Ok(lines)
}

/// A crafted `method` request that the replay answers with `result`. The fixtures hold no
/// recording of it; the replay matches it by method (the app's params are not compared).
pub fn exchange(method: &str, result: Value) -> [Value; 2] {
    static IDS: AtomicUsize = AtomicUsize::new(90_000);
    let id = IDS.fetch_add(1, Ordering::Relaxed);
    [
        json!({ "dir": "send", "msg": { "id": id, "method": method, "params": {} } }),
        json!({ "dir": "recv", "msg": { "id": id, "result": result } }),
    ]
}

pub fn refusal(method: &str, message: &str) -> [Value; 2] {
    let [request, _] = exchange(method, Value::Null);
    let response = json!({
        "dir": "recv", "msg": {
            "id": request["msg"]["id"],
            "error": { "code": -32000, "message": message },
        },
    });
    [request, response]
}

/// readback.jsonl's `thread/read` thread `id`, with its turns.
pub fn recorded_thread(id: &str) -> Result<Value> {
    script(None, |_| {})?
        .into_iter()
        .find_map(|mut v| {
            let thread = v.pointer_mut("/msg/result/thread")?.take();
            (thread["id"] == id && thread["turns"].is_array()).then_some(thread)
        })
        .with_context(|| format!("no thread/read of {id}"))
}

pub fn recorded_resume(id: &str) -> Result<Value> {
    script(None, |_| {})?
        .into_iter()
        .find_map(|mut line| {
            let result = line.pointer_mut("/msg/result")?.take();
            (result["thread"]["id"] == id && result["collaborationMode"].is_object())
                .then_some(result)
        })
        .with_context(|| format!("no thread/resume of {id}"))
}

/// The center of profile menu row `id` (`profile-settings`, `profile-help`, ...).
pub fn profile_row(fx: &mut Fx, id: &str) -> Result<(f32, f32)> {
    let rect = fx
        .cx
        .debug_bounds(fx.window, id)?
        .with_context(|| format!("no {id} row"))?;
    let center = rect.center();
    Ok((f32::from(center.x), f32::from(center.y)))
}

/// Device pixels that differ inside the CSS-px `rect` (the window is 2x).
pub fn changed(a: &RgbaImage, b: &RgbaImage, [x, y, w, h]: [f32; 4]) -> usize {
    let (x0, y0) = ((x * 2.) as u32, (y * 2.) as u32);
    let (x1, y1) = (
        (((x + w) * 2.) as u32).min(a.width()),
        (((y + h) * 2.) as u32).min(a.height()),
    );
    (y0..y1)
        .flat_map(|py| (x0..x1).map(move |px| (px, py)))
        .filter(|&(px, py)| a.get_pixel(px, py) != b.get_pixel(px, py))
        .count()
}

/// Checks the settled hover fill. `ms1.rs` checks the intermediate motion frames.
pub fn assert_hover(fx: &mut Fx, at: (f32, f32), rect: [f32; 4], min: usize) -> Result<usize> {
    // Rest the pointer on the titlebar's empty middle first.
    fx.hover((640., 22.))?;
    fx.advance(ui::motion::BASIC)?;
    let before = fx.shot()?;
    fx.hover(at)?;
    fx.advance(ui::motion::BASIC)?;
    let after = fx.shot()?;
    let n = changed(&before, &after, rect);
    ensure!(n >= min, "hover at {at:?} repainted {n} px of {rect:?}");
    Ok(n)
}

/// Compares a captured image with the original reference and fails on a strict pixel mismatch.
pub fn parity_image(screen: &str, theme: &str, port: &RgbaImage) -> Result<String> {
    let out = target_tmpdir().join("flows-parity");
    let refs = PathBuf::from(format!("{ROOT}/refs-26.1029"));
    let m = parity::diff_ref(&refs, &out, screen, theme, port)?;
    let note = format!(
        "[{screen} {} {}x{}: outside={} text={:.3}% {}]",
        m.theme,
        m.width,
        m.height,
        m.counts.diff_px_outside_text,
        m.counts.text_diff_ratio * 100.,
        if m.pass { "PASS" } else { "FAIL" }
    );
    ensure!(m.pass, "{note}");
    Ok(note)
}

/// Runs `reach` in each theme at each ref size of `screen`, then the parity diff.
pub fn parity_flow(screen: &str, reach: fn(&mut Fx) -> Result<()>) -> Result<String> {
    let route = match screen {
        "home" | "composer" | "sidebar" | "screenshot" => Route::Home,
        "thread" | "diff" | "terminal" => Route::Thread(SUBTRACT.into()),
        "settings" => Route::Settings,
        "automations" => Route::Scheduled,
        "mobile" => Route::Mobile,
        _ => anyhow::bail!("no Root parity route for {screen}"),
    };
    let panel = match screen {
        "diff" => Some(SidePanel::Changes),
        "terminal" => Some(SidePanel::Terminal),
        _ => None,
    };
    let mut notes = Vec::new();
    let mut failed = false;
    for theme in ["dark", "light"] {
        for size in [(1280., 832.), (1440., 900.)] {
            let result = (|| {
                let session = (screen == "sidebar").then_some("sessions/sidebar-math-search.jsonl");
                let mut lines = script(session, |_| {})?;
                if screen == "screenshot" {
                    lines.extend(exchange("fs/createDirectory", json!({})));
                    lines.extend(exchange("fs/writeFile", json!({})));
                }
                if screen == "settings" {
                    // The reference's mock app-server sets the scrubbed projectless chat folder,
                    // as Settings shows it (with `Reset`); readback's `config/read` has none.
                    for line in &mut lines {
                        if let Some(desktop) = line.pointer_mut("/msg/result/config/desktop") {
                            desktop["projectlessWorkspaceRoot"] =
                                json!("/Users/user/Documents/Codex");
                        }
                    }
                }
                // refs/automations draws Back disabled: the original opened Scheduled first.
                let start = if screen == "automations" {
                    route.clone()
                } else {
                    Route::Home
                };
                let (bridge, events) = Bridge::replay(&write_script(&lines)?)?;
                let settings = recorded_host_settings()?;
                let mut fx = Fx::boot(theme, size, bridge, events, settings, start, true)?;
                reach(&mut fx)?;
                fx.cx.run_until_parked();
                ensure!(
                    fx.route() == route,
                    "route {:?}, expected {route:?}",
                    fx.route()
                );
                ensure!(
                    fx.read(|r, _| r.side_panel()) == panel,
                    "side panel {:?}, expected {panel:?}",
                    fx.read(|r, _| r.side_panel())
                );
                ensure!(
                    fx.read(|r, _| r.command_menu().is_some()) == (screen == "sidebar"),
                    "unexpected command menu state"
                );
                println!(
                    "{screen} {theme} {}x{} route={route:?} panel={panel:?}",
                    size.0, size.1
                );
                fx.parity(screen)
            })();
            match result {
                Ok(note) => notes.push(note),
                Err(err) => {
                    failed = true;
                    notes.push(format!("[{screen} {theme} {}x{}: {err:#}]", size.0, size.1));
                }
            }
        }
    }
    let note = notes.join(" ");
    ensure!(!failed, "{note}");
    Ok(note)
}

// --- Request capture ---

const PROXY_SCRIPT: &str = "CGX_PROXY_SCRIPT";
const PROXY_LOG: &str = "CGX_PROXY_LOG";
const PROXY_BARRIER: &str = "proxy/barrier";

/// This test binary as a replay proxy app-server on `script` that logs to `log`. The binary
/// must have a `#[test] fn proxy() { proxy_child() }`.
fn proxy_command(script: &Path, log: &Path) -> Result<Command> {
    let mut cmd = Command::new(env::current_exe()?);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    // Quiet and uncaptured: libtest then prints only a "running 1 test" line to stdout,
    // which the bridge skips as unparsable, before the proxy's JSON lines.
    cmd.args(["--exact", "proxy", "--nocapture", "--quiet"])
        .env(PROXY_SCRIPT, script)
        .env(PROXY_LOG, log);
    Ok(cmd)
}

/// A second proxy app-server on `lines`, such as a remote host's: its bridge and its request
/// log, read with [`proxy_sent`].
pub fn proxy_bridge(lines: &[Value]) -> Result<(Arc<Bridge>, PathBuf)> {
    let script = write_script(lines)?;
    let log = script.with_extension("log");
    fs::write(&log, "")?;
    let (bridge, _) = Bridge::spawn(proxy_command(&script, &log)?)?;
    Ok((Arc::new(bridge), log))
}

/// Every message [`proxy_bridge`]'s app-server got, as [`Fx::sent`] reports them.
pub fn proxy_sent(bridge: &Bridge, log: &Path) -> Result<Vec<Value>> {
    // The proxy handles its stdin in order, so its answer to the barrier means that every
    // earlier message is in the log.
    block_on(bridge.request::<_, Value>(PROXY_BARRIER, json!({})))?;
    fs::read_to_string(log)?
        .lines()
        .map(|l| Ok(serde_json::from_str(l)?))
        .collect()
}

/// Writes the replay script under the process's temporary directory.
fn write_script(lines: &[Value]) -> Result<PathBuf> {
    static SCRIPTS: AtomicUsize = AtomicUsize::new(0);
    let script: String = lines.iter().map(|v| format!("{v}\n")).collect();
    let dir = env::temp_dir().join("cgx-flows");
    fs::create_dir_all(&dir)?;
    let path = dir.join(format!(
        "script-{}-{}.jsonl",
        std::process::id(),
        SCRIPTS.fetch_add(1, Ordering::Relaxed)
    ));
    fs::write(&path, script)?;
    Ok(path)
}

/// Drives `f` to completion on the calling thread.
fn block_on<T>(f: impl Future<Output = T>) -> T {
    struct Unpark(thread::Thread);
    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut cx = std::task::Context::from_waker(&waker);
    let mut f = pin!(f);
    loop {
        if let Poll::Ready(value) = f.as_mut().poll(&mut cx) {
            return value;
        }
        thread::park();
    }
}

/// Body of the `proxy` test of a binary that uses [`Fx::captured`]. When the binary was
/// started as the app-server of one, serves it and exits; otherwise returns at once.
///
/// The proxy forwards every client line to [`Bridge::replay`], so the answers are those of
/// [`Fx::open`], and appends each client message (but for the barrier) to the log file.
// ponytail: stands in for a request log in `Bridge` itself (another crate); replace with
// `Bridge::sent()` when one exists and delete this proxy.
pub fn proxy_child() {
    #[cfg(target_os = "macos")]
    install_panic_hook();
    let (Some(script), Some(log)) = (env::var_os(PROXY_SCRIPT), env::var_os(PROXY_LOG)) else {
        return;
    };
    serve_proxy(script.as_ref(), log.as_ref()).expect("replay proxy");
    std::process::exit(0);
}

fn serve_proxy(script: &Path, log: &Path) -> Result<()> {
    let (bridge, events) = Bridge::replay(script)?;
    let bridge = Arc::new(bridge);
    let out = Arc::new(Mutex::new(io::stdout()));
    let send = |out: &Mutex<io::Stdout>, msg: Value| {
        let mut out = out.lock().unwrap();
        writeln!(out, "{msg}").and_then(|_| out.flush()).ok();
    };
    let server_out = out.clone();
    thread::spawn(move || {
        while let Ok(event) = events.recv_blocking() {
            let msg = match event {
                Event::Notification { method, params } => {
                    json!({ "method": method, "params": params })
                }
                Event::Request { id, method, params } => {
                    json!({ "id": id, "method": method, "params": params })
                }
                // The proxy app-server exits with the test; nothing to forward.
                Event::Closed => continue,
            };
            send(&server_out, msg);
        }
    });
    let mut log = fs::OpenOptions::new().append(true).open(log)?;
    for line in io::stdin().lock().lines() {
        let msg: Value = serde_json::from_str(&line?)?;
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        match (msg["method"].as_str(), msg.get("id")) {
            (Some(PROXY_BARRIER), Some(id)) => send(&out, json!({ "id": id, "result": {} })),
            (Some(method), id) => {
                let mut logged = json!({ "method": method });
                if !params.is_null() {
                    logged["params"] = params.clone();
                }
                writeln!(log, "{logged}")?;
                let method = method.to_owned();
                match id {
                    Some(id) => {
                        let (bridge, out, id) = (bridge.clone(), out.clone(), id.clone());
                        thread::spawn(move || {
                            let reply = match block_on(bridge.request::<_, Value>(&method, params))
                            {
                                Ok(result) => json!({ "id": id, "result": result }),
                                Err(err) => {
                                    let (code, message) = match err.downcast_ref::<RpcError>() {
                                        Some(rpc) => (rpc.code, rpc.message.clone()),
                                        None => (-32000, err.to_string()),
                                    };
                                    json!({ "id": id, "error": { "code": code, "message": message } })
                                }
                            };
                            send(&out, reply);
                        });
                    }
                    None => bridge.notify(&method, params)?,
                }
            }
            (None, Some(id)) => {
                writeln!(log, "{}", json!({ "reply": id, "result": msg["result"] }))?;
                bridge.respond(id.clone(), msg["result"].clone())?;
            }
            (None, None) => {}
        }
    }
    Ok(())
}

pub struct SidebarSearchHost {
    pub response: Mutex<Value>,
    pub requests: Mutex<Vec<app::host::Request>>,
    device_id: String,
}

impl SidebarSearchHost {
    pub fn recorded() -> Result<Self> {
        let recording: Value = serde_json::from_str(include_str!(
            "../../../../fixtures/sidebar-cloud-search.json"
        ))?;
        Ok(Self {
            device_id: recording["request"]["headers"]["oai-did"]
                .as_str()
                .context("recorded search device")?
                .to_owned(),
            response: Mutex::new(recording["response"].clone()),
            requests: Mutex::new(Vec::new()),
        })
    }
}

impl app::host::Host for SidebarSearchHost {
    fn fetch(&self, request: &app::host::Request) -> Result<Value> {
        ensure!(
            matches!(request, app::host::Request::Http(http) if http["url"] == "/global/search"),
            "unrecorded sidebar host request: {request:?}"
        );
        self.requests.lock().unwrap().push(request.clone());
        Ok(self.response.lock().unwrap().clone())
    }

    fn supports_cloud_search(&self) -> bool {
        true
    }

    fn identity(&self) -> Option<app::host::Identity> {
        Some(app::host::Identity {
            account_id: "00000000-0000-4000-8000-000000000000".into(),
            user_id: "user-000000000000000000000000".into(),
            device_id: self.device_id.clone(),
        })
    }

    fn projects(&self) -> Result<Vec<ui::screens::sidebar::Project>> {
        Ok(Vec::new())
    }
}

pub fn open_recorded_sidebar_search(fx: &mut Fx) -> Result<Arc<SidebarSearchHost>> {
    let host = Arc::new(SidebarSearchHost::recorded()?);
    fx.root
        .update(&mut fx.cx, |root, cx| root.set_host(host.clone(), cx));
    fx.click(SEARCH)?;
    fx.keys("m a t h")?;
    fx.advance(ui::screens::sidebar::SEARCH_DEBOUNCE)?;
    fx.wait(
        "local content with the independent cloud search pending",
        |fx| {
            fx.read(|root, cx| {
                root.command_menu().is_some_and(|menu| {
                    let menu = menu.read(cx);
                    menu.search_pending() == (false, true)
                        && menu
                            .describe()
                            .iter()
                            .flat_map(|(_, rows)| rows)
                            .any(|(text, _)| text.contains(" || "))
                })
            })
        },
    )?;
    Ok(host)
}

pub struct ActivityFixtureHost(pub app::host::LocalHost);

impl app::host::Host for ActivityFixtureHost {
    fn fetch(&self, request: &app::host::Request) -> Result<Value> {
        // Mobile setup's MFA reads, from the recording the original fixture server also serves.
        static MFA: std::sync::LazyLock<app::host::ReplayHost> = std::sync::LazyLock::new(|| {
            app::host::ReplayHost::from_recording(include_str!(
                "../../../../refs/interactions/mobile-mfa.json"
            ))
            .expect("MFA recording")
        });
        if matches!(request, app::host::Request::Http(http)
            if http["url"] == "/wham/remote/control/mfa_requirement" || http["url"] == "/accounts/mfa_info")
        {
            return app::host::Host::fetch(&*MFA, request);
        }
        // The Help flyout's What's new feed, as the original fetched it.
        static CHANGELOG: std::sync::LazyLock<app::host::ReplayHost> =
            std::sync::LazyLock::new(|| {
                app::host::ReplayHost::from_recording(include_str!(
                    "../../../../fixtures/codex-app-changelog.json"
                ))
                .expect("changelog recording")
            });
        if matches!(request, app::host::Request::Fetch { url, .. } if url == app::host::CHANGELOG_FEED)
        {
            return app::host::Host::fetch(&*CHANGELOG, request);
        }
        if matches!(request, app::host::Request::Http(http) if http["url"] == "/wham/statsig/bootstrap")
        {
            static POLICY: std::sync::LazyLock<Value> = std::sync::LazyLock::new(|| {
                let recording: Value =
                    serde_json::from_str(include_str!("../../../../refs/interactions/host.json"))
                        .expect("host recording");
                let response = recording["exchanges"]
                    .as_array()
                    .expect("host exchanges")
                    .iter()
                    .find(|entry| entry["request"]["request"]["url"] == "/wham/statsig/bootstrap")
                    .expect("recorded feature gates");
                let body =
                    app::host::json_body(&response["response"]).expect("recorded bootstrap body");
                let payload: Value = serde_json::from_str(
                    body["statsigPayload"]
                        .as_str()
                        .expect("recorded Statsig payload"),
                )
                .expect("Statsig JSON");
                // Activity and the Import settings entry; every recorded settings capture shows Import.
                let gates: serde_json::Map<_, _> = ["4039078146", "3278809559", "2373428540"]
                    .into_iter()
                    .filter_map(|id| {
                        Some((id.to_owned(), payload["feature_gates"].get(id)?.clone()))
                    })
                    .collect();
                let body = json!({"statsigPayload": json!({"feature_gates": gates}).to_string()});
                json!({"status": 200, "body": body.to_string()})
            });
            return Ok(POLICY.clone());
        }
        self.0.fetch(request)
    }

    fn identity(&self) -> Option<app::host::Identity> {
        Some(app::host::Identity {
            account_id: "00000000-0000-4000-8000-000000000000".into(),
            user_id: "user-000000000000000000000000".into(),
            device_id: "activity-fixture".into(),
        })
    }

    fn take_app_tool_events(&self) -> Option<app::host::AppToolEvents> {
        self.0.take_app_tool_events()
    }

    fn app_tool_thread_config(&self, thread: &str, source: Option<&str>) -> Result<Option<Value>> {
        self.0.app_tool_thread_config(thread, source)
    }

    fn clear_inbox_unreads(&self) -> Result<()> {
        self.0.clear_inbox_unreads()
    }

    fn bind_context_files(&self) -> Option<async_channel::Receiver<PathBuf>> {
        self.0.bind_context_files()
    }

    fn prepare_projectless(&self, prompt: &str) -> Result<app::host::Workspace> {
        self.0.prepare_projectless(prompt)
    }

    fn record_projectless(&self, thread: &str, workspace: &app::host::Workspace) -> Result<()> {
        self.0.record_projectless(thread, workspace)
    }

    fn voice_settings(&self) -> Result<app::host::voice::Settings> {
        self.0.voice_settings()
    }

    fn computer_use_settings(&self) -> Result<&app::host::computer_use::ComputerUseSettings> {
        self.0.computer_use_settings()
    }

    fn computer_use_native(
        &self,
    ) -> Option<Arc<app::host::computer_use_native::NativeComputerUse>> {
        self.0.computer_use_native()
    }

    fn projects(&self) -> Result<Vec<ui::screens::sidebar::Project>> {
        self.0.projects()
    }

    fn terminal_workspaces(&self, thread: &str, cwd: &str) -> Result<Vec<String>> {
        self.0.terminal_workspaces(thread, cwd)
    }

    fn review_repositories(
        &self,
        thread: &str,
        cwd: &str,
    ) -> Result<Vec<ui::screens::diff::panel::ReviewRepository>> {
        self.0.review_repositories(thread, cwd)
    }

    fn finish_automation_run(&self, thread: &str, turn: &Value) -> Result<Option<bool>> {
        self.0.finish_automation_run(thread, turn)
    }

    fn mark_automation_run_read(&self, thread: &str) -> Result<bool> {
        self.0.mark_automation_run_read(thread)
    }

    fn archive_automation_run(&self, thread: &str) -> Result<bool> {
        self.0.archive_automation_run(thread)
    }

    fn add_project(&self, root: &Path) -> Result<String> {
        self.0.add_project(root)
    }
}
