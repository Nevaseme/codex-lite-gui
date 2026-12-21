//! App shell: the window chrome every screen shares (titlebar, navigation rail, sidebar
//! frame, main panel), reproduced from `refs/home/dark@1280x832.spec.json`. All numbers are
//! the spec's CSS px.
//!
//! Tab groups follow the original DOM order, not the paint order: rail, sidebar,
//! titlebar, then main content. `refs/interactions/f1c.json` records both directions.

use gpui::{
    Action, AnyElement, AnyView, App, AppContext as _, Bounds, ClickEvent, Context, Corners,
    CursorStyle, DispatchPhase, Div, ElementId, FontWeight, Hsla, Image, ImageFormat,
    InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Pixels, Point, Render, RenderImage, Rgba, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Svg, Window, actions, canvas, div, img, point,
    prelude::FluentBuilder as _, px, size, svg,
};
use std::cell::RefCell;
use std::sync::{Arc, LazyLock};
use std::time::Instant;
use theme::{ActiveTheme as _, Theme};
use tooltip::{Side, tooltip};

pub mod browser;
pub mod composer;
pub mod confirmation;
pub mod dialog;
pub mod fixture;
pub mod focus;
pub mod icon;
mod image_context;
pub mod ja;
pub mod motion;
pub mod native_text;
pub mod screens;
pub mod settings_kit;
pub mod toast;
pub mod tooltip;
pub mod updater;
pub mod workspace;
pub mod zoom;

/// The account the profile menu shows (`account/read`).
#[derive(Clone, Debug, PartialEq)]
pub enum ProfileAccount {
    /// A ChatGPT sign-in and its email.
    Chatgpt(Option<SharedString>),
    ApiKey,
}

actions!(
    shell,
    [
        /// Show or hide the sidebar panel.
        ToggleSidebar,
        ToggleActivity,
        /// `switchToMode1`, `⌃1`: ChatGPT mode.
        SwitchMode1,
        /// `switchToMode2`, `⌃2`: Work mode (the recorded command table).
        SwitchMode2,
        /// `switchToMode3`, `⌃3`: Codex mode.
        SwitchMode3,
        /// Go to Home with an empty composer.
        NewChat,
        GoBack,
        GoForward,
        OpenSettings,
        LogOut,
        /// Profile menu `Sign in with ChatGPT`: the sign-in screen, cancelable.
        SwitchAccount,
        ShowKeyboardShortcuts,
        OpenMini,
        /// Rail `Space`: the Spaces list (`/space`).
        OpenSpace,
        /// Rail `Scheduled`: the Automations page.
        OpenScheduled,
        OpenPullRequests,
        OpenPlugins,
        OpenSecurity,
        /// Explore ▸ `Security Cloud`: the `codex_security_cloud` app's findings, repositories
        /// and scans.
        OpenSecurityCloud,
        /// Rail `Sites` (`/sites`).
        OpenSites,
        /// Explore ▸ `Maps` (`/maps`).
        OpenMaps,
        /// Explore ▸ `Images` (`/images`).
        OpenImages,
        /// Explore ▸ `GPTs` (`/gpts`).
        OpenGpts,
        /// Sidebar `Your dot` (`/dots/home`).
        OpenDots,
        /// Explore ▸ `Projects` (`/projects`).
        OpenProjects,
        /// Home beacon `Start Voice` and the composer's `Start new voice chat`.
        StartVoiceChat,
        /// Profile menu ▸ Help ▸ `Set up mobile` and `Set up remote`.
        OpenMobileSetup,
        ShowFileMenu,
        ShowEditMenu,
        ShowViewMenu,
        ToggleResources,
        ShowHelpMenu,
        /// The profile avatar opened its menu: reload the account data in [`Profile`].
        RefreshProfile,
        /// `⌥⌘B`: show or hide the Changes side panel.
        ToggleChangesPanel,
        /// The thread summary's `Changes` row and generic Changes navigation.
        OpenChangesPanel,
        /// Thread summary ▸ `Background processes` row: the command's terminal tab.
        OpenBackgroundTerminal,
        /// Thread summary ▸ `Sources`: the Sources side panel tab.
        OpenSourcesPanel,
        /// Thread summary ▸ `Plan`: the latest plan in its editable side panel tab.
        OpenPlanPanel,
        /// Thread summary ▸ `Subagents` row: the `Subagents` side panel tab.
        OpenSubagentsPanel,
        ShowWorkspaceTabView,
        StepWorkspaceLayout,
        /// `⌘K`, `⌘⇧P`, sidebar `Search`: the command menu.
        OpenCommandMenu,
    ]
);

/// Settings ▸ Appearance ▸ Theme: `"system"`, `"light"` or `"dark"`.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = shell, no_json)]
pub struct SetTheme(pub &'static str);

/// A change card opens review with an override for this exact requested path.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = shell, no_json)]
pub struct ViewChanges(pub String);

#[derive(Clone, PartialEq, Action)]
#[action(namespace = shell, no_json)]
pub struct EditSidebar(pub SidebarEdit);

#[derive(Clone, PartialEq, serde::Deserialize, serde::Serialize)]
pub enum SidebarEdit {
    Pin(String, bool),
    Move(String, String),
}

#[derive(Clone, Default, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SidebarLayout {
    pub order: Vec<String>,
    pub pin_overrides: std::collections::HashMap<String, bool>,
}

// Edit menu commands; text inputs handle them.
actions!(
    edit,
    [
        Undo,
        Redo,
        Cut,
        Copy,
        Paste,
        PasteAndMatchStyle,
        DeleteSelection,
        SelectAll,
        StartSpeaking,
        StopSpeaking,
    ]
);

/// `--app-shell-navigation-rail-width`
pub const RAIL_WIDTH: Pixels = px(52.);
/// `--border-width-hairline` of `_MainContentLeftBorder`: transparent since 26.1120, but its
/// width still offsets the main content.
const MAIN_HAIRLINE: Pixels = px(0.5);

/// An authored length `v` in Blink's LayoutUnits (1/64 device px, truncated) at scale `s`.
fn layout_unit(v: Pixels, s: f32) -> Pixels {
    px((f32::from(v) * s * 64.).trunc() / 64. / s)
}

/// `_MainContentSurface`'s box in `root` at `left`, unsnapped: Blink resolves its insets in
/// LayoutUnits. It runs to the window's right and bottom edges.
fn main_box(root: Bounds<Pixels>, left: Pixels, s: f32) -> Bounds<Pixels> {
    Bounds::from_corners(
        root.origin + point(layout_unit(left, s), layout_unit(Theme::TITLEBAR_HEIGHT, s)),
        root.bottom_right(),
    )
}

/// `--button-radius` of the 36 px (`xl`) and 28 px `_Button` sizes.
const RADIUS_BUTTON_XL: Pixels = px(12.5);
const RADIUS_BUTTON_MD: Pixels = px(9.375);
/// Rail buttons are `data-squircle`: 12.5 px `corner-shape: superellipse(1.5)`.
const RADIUS_RAIL: Pixels = px(12.5);
/// `-apple-system`, as the shell sets it.
pub const SANS: &str = ".SystemUIFont";
/// `ui-monospace`, which Chromium on macOS resolves to Menlo.
pub const MONO: &str = "Menlo";

static CODE_FONT: std::sync::RwLock<&'static str> = std::sync::RwLock::new(MONO);

/// The code font of the appearance settings (`fonts.code`); `MONO` until one is set.
pub fn code_font() -> &'static str {
    *CODE_FONT.read().unwrap_or_else(|error| error.into_inner())
}

/// Follows the appearance setting. A changed name is leaked once so callers keep `&'static str`.
pub fn set_code_font(name: &str) {
    if name != code_font() {
        *CODE_FONT.write().unwrap_or_else(|error| error.into_inner()) =
            Box::leak(name.to_owned().into_boxed_str());
    }
}

/// A native destination shown after the rail divider.
pub struct RailDestination {
    pub id: &'static str,
    pub icon: &'static str,
    pub label: &'static str,
    pub mcp_entrypoints: &'static [(&'static str, &'static str)],
    pub pinned_by_default: bool,
    action: fn() -> Box<dyn Action>,
}

pub const RAIL_DESTINATIONS: &[RailDestination] = &[
    RailDestination {
        id: "builtin:pull-requests",
        icon: "rail-code-review",
        label: "Code Review",
        mcp_entrypoints: &[
            ("code-review", "pull_requests.open"),
            ("connector_openai_code_review", "pull_requests.open"),
        ],
        pinned_by_default: true,
        action: || Box::new(OpenPullRequests),
    },
    RailDestination {
        id: "builtin:sites",
        icon: "sites",
        label: "Sites",
        mcp_entrypoints: &[],
        pinned_by_default: true,
        action: || Box::new(OpenSites),
    },
    secondary("builtin:images", "diff-file-image", "Images", || {
        Box::new(OpenImages)
    }),
    secondary("builtin:maps", "project-marker-globe", "Maps", || {
        Box::new(OpenMaps)
    }),
    secondary("builtin:gpts", "signin-chatgpt", "GPTs", || {
        Box::new(OpenGpts)
    }),
    secondary("builtin:projects", "folder", "Projects", || {
        Box::new(OpenProjects)
    }),
    secondary("builtin:security", "security", "Security", || {
        Box::new(OpenSecurity)
    }),
    secondary(
        SECURITY_CLOUD_DESTINATION,
        "security",
        "Security Cloud",
        || Box::new(OpenSecurityCloud),
    ),
];

pub const SECURITY_CLOUD_DESTINATION: &str =
    r#"mcp:["mcp-global","connector_openai_defense_factory","open_defense_factory","global"]"#;

const fn secondary(
    id: &'static str,
    icon: &'static str,
    label: &'static str,
    action: fn() -> Box<dyn Action>,
) -> RailDestination {
    RailDestination {
        id,
        icon,
        label,
        mcp_entrypoints: &[],
        pinned_by_default: false,
        action,
    }
}

impl RailDestination {
    fn suffix(&self) -> &'static str {
        match self.id {
            "builtin:pull-requests" => "rail-code-review",
            SECURITY_CLOUD_DESTINATION => "security-cloud",
            id => id.trim_start_matches("builtin:"),
        }
    }
}

impl SidebarLayout {
    fn pinned(&self, destination: &RailDestination) -> bool {
        self.pin_overrides
            .get(destination.id)
            .copied()
            .unwrap_or(destination.pinned_by_default)
    }

    pub fn edit(&mut self, edit: SidebarEdit) {
        for destination in RAIL_DESTINATIONS {
            if !self.order.iter().any(|id| id == destination.id) {
                self.order.push(destination.id.into());
            }
        }
        match edit {
            SidebarEdit::Pin(id, pin) => {
                if pin {
                    self.order.retain(|existing| existing != &id);
                    self.order.push(id.clone());
                }
                self.pin_overrides.insert(id, pin);
            }
            SidebarEdit::Move(from, to) => {
                let at = |id: &str| self.order.iter().position(|entry| entry == id);
                if let (Some(from), Some(to)) = (at(&from), at(&to)) {
                    if from < to {
                        self.order[from..=to].rotate_left(1);
                    } else {
                        self.order[to..=from].rotate_right(1);
                    }
                }
            }
        }
    }
}

/// A dragged pinned destination, shown under the pointer.
struct RailDrag(&'static RailDestination);

impl Render for RailDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        div()
            .size(px(36.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(RADIUS_RAIL)
            .bg(t.ghost_hover)
            .child(icon::icon(self.0.icon, 20., t.text))
    }
}

/// What the profile menu (`codex.profileDropdown`) shows about the signed-in account; the app
/// loads it on [`RefreshProfile`].
#[derive(Clone, Default)]
pub struct Profile {
    /// `/me`'s name, else the account email.
    pub name: Option<SharedString>,
    /// The plan's short name (`pricingPlanConstants.*.name`); set only for ChatGPT sign-in.
    pub plan: Option<SharedString>,
    /// The primary rate limit's remaining percent (`codex.profileDropdown.usageRemaining`).
    pub usage_left: Option<f64>,
    /// Help ▸ What's new: the changelog feed's newest posts, at most three.
    pub changelog: Vec<ChangelogPost>,
    /// Statsig gate `410065390`: Help ▸ `Set up Chrome extension`.
    pub chrome_extension_setup: bool,
    /// Statsig gate `3959961672`: Help ▸ `Privacy center`.
    pub privacy_center: bool,
}

/// One post of the Codex app changelog feed.
#[derive(Clone)]
pub struct ChangelogPost {
    pub title: SharedString,
    /// `9 Oct`: the post's UTC day and short month.
    pub date: SharedString,
    pub url: SharedString,
}

/// Help ▸ `Full changelog`.
const CHANGELOG_URL: &str = "https://developers.openai.com/codex/changelog";
/// Help ▸ `User guide`.
const USER_GUIDE_URL: &str = "https://learn.chatgpt.com/docs/quickstart";
/// Help ▸ `Privacy center`.
const PRIVACY_CENTER_URL: &str = "https://chatgpt.com/privacy-center";

pub struct Shell {
    pub sidebar_open: bool,
    /// Below the sidebar breakpoint the panel floats over the main surface instead of docking.
    pub overlay: bool,
    /// The toggle's spring: its start and the progress it left from
    /// ([`Shell::sidebar_progress`]). `None` when set without motion.
    sidebar_motion: Option<(Instant, f32)>,
    pub sidebar_width: Pixels,
    sidebar_drag_offset: Option<Pixels>,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    /// Rail item shown as selected (`"home"`, `"scheduled"`, ...); its icon switches to
    /// `<name>-filled`. `None` selects nothing.
    pub selected_rail: Option<&'static str>,
    /// Titlebar `Hide sidebar` button (chat routes; Settings hides it).
    pub chat_chrome: bool,
    /// Titlebar `New tab` button (chat routes; Settings and Automations hide it).
    pub new_tab: bool,
    pub header_actions: Option<AnyView>,
    /// The main surface is a composited layer (thread routes).
    pub main_composited: bool,
    /// With `main_composited`: the main surface's fill is one more composited layer
    /// (Chromium's layer tree of refs/diff), not part of the page's.
    pub main_layer: bool,
    /// The opaque accelerated scroller that can occlude the page frame.
    pub main_opaque_scroll: Option<gpui::ScrollHandle>,
    /// A chat needs attention (unread): the rail's Home item carries the unread dot.
    pub attention: bool,
    /// Unseen, unpinned MCP destinations; `None` while their source is unavailable.
    pub unread_destinations: Option<Arc<[SharedString]>>,
    pub security_available: bool,
    /// The MCP catalog has the `codex_security_cloud` destination: Explore lists `Security Cloud`.
    pub security_cloud_available: bool,
    pub sidebar_layout: Arc<SidebarLayout>,
    pub selected_destination: Option<&'static str>,
    customizing_sidebar: bool,
    pub scheduled_attention: bool,
    /// The profile avatar's menu is open.
    pub profile_menu: bool,
    /// The profile menu's `Help` flyout is open.
    profile_help: bool,
    /// What the profile menu shows about the signed-in account.
    pub profile: Profile,
    /// The signed-in account the profile menu names; `None` when signed out of OpenAI.
    pub account: Option<ProfileAccount>,
    /// Pointer over the avatar: its own click toggles the menu, so a press there must not
    /// also close it as a click outside.
    avatar_hovered: bool,
    /// The Explore `…` menu is open.
    pub explore_menu: bool,
    explore_hovered: bool,
    sidebar: AnyView,
    main: AnyView,
    main_content_inline_inset: Pixels,
    pub bottom: Option<AnyView>,
}

/// The fixture account's avatar, shared by the rail button and the profile menu's header.
const AVATAR_PNG: &[u8] = include_bytes!("../assets/avatar-decoded-64.png");

/// The fixture account's 24 px avatar (`rounded-full object-cover` `<img>`), rasterized the way
/// Chromium draws it in the profile button's layer: the JPEG decoded to scale, drawn bilinear
/// into the snapped box under its anti-aliased circular clip, and composited over `under`.
///
/// `avatar-decoded-64.png` is the neutral placeholder the recorder stores in place of the
/// account avatar (`tools/route1/oracle.json`, sha256 8cbfbffc…db2142), decoded by libjpeg-turbo
/// at scale 2/8, as Blink decodes a JPEG to the smallest supported size at least the drawn size
/// (Pillow: `Image.draft("RGB", (64, 64))`).
// ponytail: one decode size, valid while the avatar is at most 64 device px (scale 2.66);
// add the 3/8 and larger decodes when a larger zoom matters.
fn avatar(under: Hsla) -> AnyElement {
    const PNG: &[u8] = AVATAR_PNG;
    // The compositor tile needs an opaque `under`; over vibrancy the image is drawn directly.
    if !cfg!(target_os = "macos") || under.a < 1. {
        let image = Arc::new(Image::from_bytes(ImageFormat::Png, PNG.to_vec()));
        return img(image).size(px(24.)).rounded_full().into_any_element();
    }
    static DECODED: LazyLock<image::RgbaImage> =
        LazyLock::new(|| image::load_from_memory(PNG).expect("avatar").to_rgba8());
    type Cached = (Bounds<Pixels>, Hsla, Arc<RenderImage>);
    thread_local! {
        static CACHE: RefCell<Option<Cached>> = const { RefCell::new(None) };
    }
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let s = window.scale_factor();
            let dev = |v: Pixels| (f32::from(v) * s).round();
            let (x, y) = (dev(bounds.left()), dev(bounds.top()));
            let (w, h) = (dev(bounds.right()) - x, dev(bounds.bottom()) - y);
            let at = Bounds::new(point(px(x / s), px(y / s)), size(px(w / s), px(h / s)));
            let cached = CACHE.with_borrow(|c| {
                c.as_ref()
                    .filter(|(b, u, _)| *b == at && *u == under)
                    .map(|(_, _, image)| image.clone())
            });
            let Some(image) = cached.or_else(|| {
                // The replaced raster (another box or hover color) leaves the sprite atlas.
                if let Some((_, _, old)) = CACHE.take() {
                    window.drop_image(old).ok();
                }
                let image = Arc::new(shapes::raster_images(
                    &[(&DECODED, at)],
                    at,
                    Corners::all(px(w.min(h) / 2. / s)),
                    shapes::Corner::Round,
                    shapes::ImageComposition::Composited(under),
                    window,
                )?);
                CACHE.set(Some((at, under, image.clone())));
                Some(image)
            }) else {
                return;
            };
            window
                .paint_image(at, at, Corners::default(), image, 0, false)
                .ok();
        },
    )
    .size(px(24.))
    .into_any_element()
}

impl Shell {
    /// `sidebar` fills the sidebar panel, `main` the main panel.
    pub fn new(sidebar: AnyView, main: AnyView) -> Self {
        Self {
            sidebar_open: true,
            overlay: false,
            sidebar_motion: None,
            sidebar_width: Theme::SIDEBAR_WIDTH,
            sidebar_drag_offset: None,
            can_go_back: false,
            can_go_forward: false,
            selected_rail: Some("home"),
            chat_chrome: true,
            new_tab: true,
            header_actions: None,
            main_composited: false,
            main_layer: false,
            main_opaque_scroll: None,
            attention: false,
            unread_destinations: None,
            security_available: false,
            security_cloud_available: false,
            sidebar_layout: Arc::default(),
            selected_destination: None,
            customizing_sidebar: false,
            scheduled_attention: false,
            profile_menu: false,
            profile_help: false,
            profile: Profile::default(),
            account: None,
            avatar_hovered: false,
            explore_menu: false,
            explore_hovered: false,
            sidebar,
            main,
            main_content_inline_inset: px(0.),
            bottom: None,
        }
    }

    pub fn main_content_inline_inset(&self) -> Pixels {
        self.main_content_inline_inset
    }

    pub fn main(&self) -> &AnyView {
        &self.main
    }

    pub fn set_main(&mut self, main: AnyView, cx: &mut Context<Self>) {
        self.main = main;
        cx.notify();
    }

    pub fn set_bottom(&mut self, bottom: Option<AnyView>, cx: &mut Context<Self>) {
        if self.bottom.as_ref().map(|view| view.entity_id())
            != bottom.as_ref().map(|view| view.entity_id())
        {
            self.bottom = bottom;
            cx.notify();
        }
    }

    pub fn main_width(&self, window: &Window, cx: &App) -> Pixels {
        let progress = self.layout_progress(cx.background_executor().now());
        let left = RAIL_WIDTH + (self.sidebar_width - RAIL_WIDTH) * progress;
        let border = if progress > 0.1 {
            MAIN_HAIRLINE
        } else {
            px(0.)
        };
        (window.viewport_size().width - left - border).max(px(0.))
    }

    pub fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_drag_offset = None;
        let now = cx.background_executor().now();
        let from = self.sidebar_progress(now);
        self.sidebar_open = !self.sidebar_open;
        self.sidebar_motion = (!motion::reduced(cx)).then_some((now, from));
        cx.notify();
    }

    /// How far the sidebar pushes the main surface: an overlay pushes nothing.
    fn layout_progress(&self, now: Instant) -> f32 {
        if self.overlay {
            0.
        } else {
            self.sidebar_progress(now)
        }
    }

    /// How far the sidebar is open at `now`, 0 to 1: the toggle's `MO-01` spring
    /// ([`motion::spring_300`]) between the states, else the state itself.
    fn sidebar_progress(&self, now: Instant) -> f32 {
        let target = if self.sidebar_open { 1. } else { 0. };
        match self.sidebar_motion {
            Some((started, from)) => {
                motion::spring_300(from, target, now.saturating_duration_since(started))
            }
            None => target,
        }
    }
}

/// `top` over opaque `bottom` the way Chromium's Skia composites it: the source is
/// premultiplied to 8 bits before blending. The shell paints its translucent CSS layers as
/// these opaque results, which also keeps the page surface's drop shadow hidden under them
/// (CSS never paints a box shadow under its box).
pub fn over(top: Hsla, bottom: Hsla) -> Hsla {
    let (t, b) = (Rgba::from(top), Rgba::from(bottom));
    let a = (t.a * 255.).round() / 255.;
    let blend = |t: f32, b: f32| ((t * a * 255.).round() + b * 255. * (1. - a)).round() / 255.;
    Rgba {
        r: blend(t.r, b.r),
        g: blend(t.g, b.g),
        b: blend(t.b, b.b),
        a: 1.,
    }
    .into()
}

/// `top` over opaque `bottom` through Skia's anti-aliased blitter (`blitAntiH` at full
/// coverage): `C + ((D * (256 - A)) >> 8)` with premultiplied 8-bit `C`. Chromium paints AA
/// borders and hairlines this way; the result can be one level below [`over`].
pub fn blit(top: Hsla, bottom: Hsla) -> Hsla {
    let (t, b) = (Rgba::from(top), Rgba::from(bottom));
    let a = (t.a * 255.).round() as u32;
    let blend = |t: f32, b: f32| {
        let c = (t * a as f32).round() as u32;
        (c + (((b * 255.).round() as u32 * (256 - a)) >> 8)) as f32 / 255.
    };
    Rgba {
        r: blend(t.r, b.r),
        g: blend(t.g, b.g),
        b: blend(t.b, b.b),
        a: 1.,
    }
    .into()
}

/// Window color behind the rail, sidebar and titlebar: `_PageSurfaceLayout`'s color and its
/// `bg-surface/50` gradient over `under`.
fn window_color(t: &Theme, under: Hsla) -> Hsla {
    over(t.surface.opacity(0.5), over(t.page_surface_layout, under))
}

/// [`window_color`] over the opaque body.
pub fn layout_color(t: &Theme) -> Hsla {
    window_color(t, t.background_surface_under)
}

/// The body under the page: none over the window's vibrancy (the original's focused macOS
/// window), else `--app-color-background-surface-under` (`electron-opaque`).
fn body_color(t: &Theme, window: &Window) -> Hsla {
    if window.background_appearance() == gpui::WindowBackgroundAppearance::Blurred {
        gpui::transparent_black()
    } else {
        t.background_surface_under
    }
}

pub fn icon(name: &str, size: f32, color: Hsla) -> Svg {
    svg()
        .path(SharedString::from(format!("icons/{name}.svg")))
        .size(px(size))
        .flex_none()
        .text_color(color)
}

/// One line of UI text. `textsys` lands glyphs on Chromium's baseline (ascent and descent
/// rounded in device px), so no offset is needed here.
pub fn text(
    s: impl Into<SharedString>,
    size: f32,
    line_height: f32,
    weight: f32,
    color: Hsla,
) -> Div {
    div()
        .text_size(px(size))
        .line_height(px(line_height))
        .font_weight(FontWeight(weight))
        .text_color(color)
        .whitespace_nowrap()
        .child(s.into())
}

/// A measured inline-run advance, kept on the LayoutUnit (1/64 device px) grid by rounding:
/// Blink positions inline runs from their advances, so authored-size truncation must not
/// apply to it.
pub(crate) fn run_width(width: Pixels, window: &Window) -> Pixels {
    let unit = window.scale_factor() * 64.;
    px((f32::from(width) * unit).round() / unit)
}

pub fn dispatch<A: Action + Default>(_: &ClickEvent, window: &mut Window, cx: &mut App) {
    window.dispatch_action(Box::new(A::default()), cx);
}

/// [`shapes::decoration`] for a box Chromium paints into the composited layer whose origin
/// (window px) `at` gives at paint.
pub(crate) fn in_layer(
    d: shapes::Decoration,
    at: impl Fn() -> Point<Pixels> + 'static,
) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |b, (), window, cx| shapes::paint(&d, Some(at()), b, window, cx),
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// `child` inside its own `overflow: hidden` rounded clip (`shapes::with_rounded_clip`): Skia
/// draws the shapes and icons in it under that anti-aliased clip, whose padding box is the
/// child's bounds, with `radius` and `corner`.
pub fn rounded_clip(
    radius: Pixels,
    corner: shapes::Corner,
    child: impl IntoElement,
) -> RoundedClip {
    RoundedClip {
        radius,
        corner,
        child: child.into_any_element(),
    }
}

pub struct RoundedClip {
    radius: Pixels,
    corner: shapes::Corner,
    child: AnyElement,
}

impl gpui::Element for RoundedClip {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<gpui::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let child = &mut self.child;
        let radius = Corners::all(self.radius);
        shapes::with_rounded_clip(radius, self.corner, bounds, true, window, |window| {
            child.paint(window, cx)
        });
    }
}

impl IntoElement for RoundedClip {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

/// Tracks decoration bounds for an existing compositor layer without adding a layer.
pub fn recorded_bounds(child: impl IntoElement) -> impl IntoElement {
    RecordedBounds {
        child: child.into_any_element(),
        dense: false,
    }
}

/// Tracks the tight bounds of a compositor layer, including shadow overflow.
pub fn composited_bounds(child: impl IntoElement) -> impl IntoElement {
    RecordedBounds {
        child: child.into_any_element(),
        dense: true,
    }
}

struct RecordedBounds {
    child: AnyElement,
    dense: bool,
}

impl gpui::Element for RecordedBounds {
    type RequestLayoutState = ();
    type PrepaintState = Option<[i32; 4]>;

    fn id(&self) -> Option<gpui::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        shapes::recorded_bounds(|| {
            self.child.prepaint(window, cx);
        })
    }

    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        recorded: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let dense = self.dense;
        let paint = || self.child.paint(window, cx);
        if dense {
            shapes::with_composited_bounds(*recorded, paint);
        } else {
            shapes::with_recorded_bounds(*recorded, paint);
        }
    }
}

impl IntoElement for RecordedBounds {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

/// A 28 px secondary ghost button with a 150 ms hover fill and icon color transition.
/// `glyph` is a [`icon::icon`] (Chromium-exact) or a plain [`icon`] svg.
pub fn icon_button(
    id: &'static str,
    glyph: impl Styled + IntoElement + 'static,
    t: &Theme,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .size(px(28.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(RADIUS_BUTTON_MD)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(motion::ButtonVisual {
            glyph,
            radius: RADIUS_BUTTON_MD,
            hover: t.ghost_hover,
            foreground: t.text.opacity(0.85),
            selected: false,
        })
}

/// A sidebar `group/nav-section`: 14 px medium title (`Projects`, `Recents`) over its list.
pub fn sidebar_section(title: impl Into<SharedString>, body: impl IntoElement, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .px(px(8.))
        .child(
            div()
                .h(px(30.))
                .flex()
                .items_center()
                .pl(px(8.))
                .child(text(title, 14., 21., 500., cx.theme().text_tertiary)),
        )
        .child(div().pt(px(4.)).child(body))
}

/// Empty state line of a sidebar section (`No projects`, `No chats`).
pub fn sidebar_empty(label: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .p(px(8.))
        .opacity(0.5)
        .child(text(label, 14., 21., 430., cx.theme().text_tertiary))
}

/// Home sidebar of the fixture state: header, then empty Projects and Recents.
pub struct EmptySidebar;

impl Render for EmptySidebar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(home_sidebar_header(
                false,
                false,
                true,
                ModeSwitch {
                    current: "Codex",
                    wordmark: ("codex-wordmark", 53.22),
                    on_click: Box::new(|_, _, _| {}),
                    menu: None,
                },
                cx,
            ))
            .child(
                div()
                    .flex_1()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .pt(px(4.))
                    .child(sidebar_section(
                        "Projects",
                        sidebar_empty("No projects", cx),
                        cx,
                    ))
                    .child(sidebar_section(
                        "Recents",
                        sidebar_empty("No chats", cx),
                        cx,
                    )),
            )
    }
}

/// Main panel with nothing in it.
pub struct EmptyMain;

impl Render for EmptyMain {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// Builds one screen in its reference fixture state.
pub type ScreenBuilder = fn(&mut Window, &mut App) -> AnyView;

/// Every screen the parity harness renders: `(refs/<screen> name, builder)`. The harness
/// sets the `Theme` global before calling a builder.
pub static SCREENS: &[(&str, ScreenBuilder)] = &[
    ("home", screens::home::build),
    ("sidebar", screens::sidebar::build),
    ("thread", screens::thread::build),
    ("composer", screens::composer::build),
    ("diff", screens::diff::build),
    ("settings", screens::settings::build),
    ("automations", screens::automations::build),
    ("terminal", screens::terminal::build),
    ("mobile", screens::mobile::build),
];

/// The shell as refs/home shows it: sidebar open, Home selected, empty lists and main panel.
pub fn home_shell(_: &mut Window, cx: &mut App) -> AnyView {
    let sidebar = cx.new(|_| EmptySidebar).into();
    let main = cx.new(|_| EmptyMain).into();
    cx.new(|_| Shell::new(sidebar, main)).into()
}

/// Click handler for the Home mode switch.
pub type ModeSwitchClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
/// Profile-menu row action.
type MenuAction = Box<dyn Fn(&mut Window, &mut App)>;

/// The `Codex ⌄` trigger's current mode, click handler and open menu.
pub struct ModeSwitch {
    pub current: &'static str,
    /// The `h-[1em] w-auto` svg's name and viewBox width (its height is 18).
    pub wordmark: (&'static str, f32),
    pub on_click: ModeSwitchClick,
    pub menu: Option<AnyElement>,
}

/// Top of the Home sidebar: `Codex ⌄` mode switch, activity bell and search, then the
/// `New chat` and `Your dot` rows. With `unread` chats the bell carries the blue dot.
pub fn home_sidebar_header(
    unread: bool,
    activity: bool,
    available: bool,
    mode: ModeSwitch,
    cx: &App,
) -> Div {
    let t = cx.theme();
    // The Oklab round-trip leaves blue above one; retain it for Skia's float layer blend.
    let activity_background = gpui::Rgba {
        r: 0.007_846_47,
        g: 0.521_568_5,
        b: 1.000_000_1,
        a: 0.13,
    }
    .into();
    let activity_label = if activity {
        "Turn off activity view"
    } else if unread {
        "View activity, needs attention"
    } else {
        "View activity"
    };
    let keyboard_ring = |inset| {
        move |style: gpui::StyleRefinement| {
            style.shadow(vec![gpui::BoxShadow {
                color: gpui::rgb(0x3a83f7).into(),
                offset: point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(2.),
                inset,
            }])
        }
    };
    // Chromium squashes the search button's `_ButtonInner` and the rows below into one
    // transparent overlap layer, from the rows' left edge and the button's top; the mode
    // switch's wordmark and chevron go into another, from the wordmark's left edge.
    let overlap = point(RAIL_WIDTH + px(8.), Theme::TITLEBAR_HEIGHT + px(9.));
    let mode_switch = point(RAIL_WIDTH + px(16.), Theme::TITLEBAR_HEIGHT + px(7.));
    let row = |id: &'static str, leading: AnyElement, label: &'static str| {
        let hover_bg = t.list_hover;
        div()
            .id(id)
            .debug_selector(move || id.into())
            .tab_index(0)
            .focus_visible(keyboard_ring(true))
            .h(px(30.))
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            // `py-[5px]`: the 21 px line overflows the content box and centers with negative
            // free space.
            .py(px(5.))
            .rounded(RADIUS_BUTTON_XL)
            .hover(move |s| s.bg(hover_bg))
            .child(leading)
            // `.text-fade-truncate`: a CSS mask layer inside the squashing cc layer Chromium
            // makes for the rows (they overlap the header buttons' layers), composited over
            // the sidebar's layer.
            .child(
                text(ja::tr(label), 14., 21., 430., t.text_default_nav)
                    .flex_1()
                    .top_layer(),
            )
    };
    div()
        .flex_none()
        .flex()
        .flex_col()
        .child(
            div()
                .h(Theme::TITLEBAR_HEIGHT)
                .flex()
                .items_center()
                .pl(px(10.))
                .pr(px(8.))
                .when(std::env::var_os("CODEX_GPUI_ACP").is_some(),|d|{
                    let name=if std::env::var("CODEX_LITE_AGENT").as_deref()==Ok("antigravity"){"Gemini"}else{"ACP"};
                    d.child(text(name,18.,22.,550.,t.text_default_nav))
                })
                .when(std::env::var_os("CODEX_GPUI_ACP").is_none(),|d|d.child(
                    div()
                        .id("mode-switch")
                        .role(gpui::Role::Button)
                        .aria_label(format!("Switch mode, current mode: {}", mode.current))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(mode.on_click)
                        .relative()
                        .tab_index(0)
                        .focus_visible(keyboard_ring(true))
                        .h(px(32.))
                        .px(px(6.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .rounded(RADIUS_BUTTON_XL)
                        // Ghost `[data-state=open]:before`: the hover fill at opacity 0.6.
                        .when(mode.menu.is_some(), |d| {
                            d.child(div().absolute().inset_0().child(shapes::decoration(
                                shapes::Decoration {
                                    radius: Corners::all(RADIUS_BUTTON_XL),
                                    corner: shapes::Corner::Squircle,
                                    fill: Some(Hsla {
                                        a: t.ghost_hover.a * 0.6,
                                        ..t.ghost_hover
                                    }),
                                    ..Default::default()
                                },
                            )))
                        })
                        .child(
                            icon::icon_sized(
                                mode.wordmark.0,
                                mode.wordmark.1,
                                18.,
                                t.text_default_nav,
                            )
                            // `h-[1em] w-auto` on the svg's viewBox (width x 18).
                            .auto_width(mode.wordmark.1 / 18.)
                            .own_layer(Some(mode_switch)),
                        )
                        .child(
                            icon::icon("chevron-down-medium", 14., t.text_tertiary)
                                .own_layer(Some(mode_switch)),
                        )
                        .children(mode.menu),
                ))
                .child(div().flex_1())
                .when(available, |d| {
                    d.child(tooltip(
                        div()
                            .id("activity")
                            .relative()
                            .flex_none()
                            .size(px(28.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(RADIUS_BUTTON_MD)
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .when(activity, |d| {
                                // The original button pseudo-element has will-change: transform.
                                d.child(div().absolute().inset_0().top_layer().child(
                                    shapes::decoration(shapes::Decoration {
                                        radius: Corners::all(RADIUS_BUTTON_MD),
                                        corner: shapes::Corner::Squircle,
                                        fill: Some(activity_background),
                                        ..Default::default()
                                    }),
                                ))
                            })
                            .child(motion::ButtonVisual {
                                glyph: icon::icon(
                                    if unread { "bell-unread" } else { "bell" },
                                    16.,
                                    if activity {
                                        t.info_solid
                                    } else {
                                        t.text_tertiary
                                    },
                                )
                                .own_layer(None),
                                radius: RADIUS_BUTTON_MD,
                                hover: if activity {
                                    activity_background
                                } else {
                                    t.ghost_hover
                                },
                                foreground: if activity {
                                    t.info_solid
                                } else {
                                    t.text.opacity(0.85)
                                },
                                selected: activity,
                            })
                            .tab_index(0)
                            .role(gpui::Role::Button)
                            .aria_label(activity_label)
                            .focus_visible(keyboard_ring(false))
                            .on_click(dispatch::<ToggleActivity>),
                        activity_label,
                        Some(if cfg!(windows) {
                            "Ctrl+Alt+U"
                        } else {
                            "⌥⌘U"
                        }),
                        Side::Bottom,
                    ))
                    .child(div().w(px(8.)))
                })
                .child(tooltip(
                    icon_button(
                        "search",
                        icon::icon("search", 16., t.text_tertiary).own_layer(Some(overlap)),
                        t,
                    )
                    .tab_index(0)
                    .focus_visible(keyboard_ring(false))
                    .on_click(dispatch::<OpenCommandMenu>),
                    "Search",
                    Some(if cfg!(windows) { "Ctrl+K" } else { "⌘K" }),
                    Side::Bottom,
                )),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(1.))
                .px(px(8.))
                .mb(px(8.))
                // The rows are `overflow: hidden`: Skia draws their icons under the row's AA
                // clip, whose run blitter snaps its edge coverage.
                .child(rounded_clip(
                    RADIUS_BUTTON_XL,
                    shapes::Corner::Squircle,
                    row(
                        "new-chat",
                        icon::icon("new-chat", 16., t.text_default_nav)
                            .own_layer(Some(overlap))
                            .into_any_element(),
                        "New chat",
                    )
                    .on_click(dispatch::<NewChat>),
                ))
                // The original lists the row only for an account whose dot is available.
                .when(
                    cx.try_global::<screens::dots::Capable>()
                        .is_none_or(|capable| capable.0),
                    |rows| {
                        rows.child(rounded_clip(
                            RADIUS_BUTTON_XL,
                            shapes::Corner::Squircle,
                            row(
                                "your-dot",
                                // `<img>` of a radio glyph whose svg fill is a fixed `#BAC1D3`.
                                icon::icon("your-dot", 16., gpui::rgb(0xbac1d3).into())
                                    .image()
                                    .own_layer(Some(overlap))
                                    .into_any_element(),
                                "Your dot",
                            )
                            .on_click(dispatch::<OpenDots>),
                        ))
                    },
                ),
        )
}

impl Shell {
    fn rail(&self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let (hover_bg, hover_fg) = (t.ghost_hover, t.text);
        let selected = self.selected_rail;
        let pinned = self.pinned_destinations();
        let selected = self
            .selected_destination
            .map(|id| {
                pinned
                    .iter()
                    .find(|d| d.id == id)
                    .map_or("explore", |d| d.suffix())
            })
            .or(selected);
        let home = self.main.entity_type() == std::any::TypeId::of::<screens::home::HomeMain>();
        // The list (`[6, 50, 40, 732]`) is a composited scroller: its items paint into the
        // layer's transparent tiles, which `vertical-scroll-fade-mask` fades over the top 16 px
        // (the scroll timeline is inactive, so `--top-fade` is 1rem) before the compositor
        // blends the layer onto the page.
        let list = point(px(6.), Theme::TITLEBAR_HEIGHT + px(3.));
        let fill = move |color: Hsla| {
            in_layer(
                shapes::Decoration {
                    radius: Corners::all(RADIUS_RAIL),
                    corner: shapes::Corner::Squircle,
                    fill: Some(color),
                    ..Default::default()
                },
                move || list,
            )
        };
        let profile_focus = focus::handle("rail-profile", 0, window, cx);
        let info_solid = t.info_solid;
        // The avatar composites over the rail, or over the profile button's hover fill.
        // ponytail: the hover fill's end color, not its 150 ms fade; pass the fade's color if
        // the avatar's corners ever show during it.
        let under = window_color(t, body_color(t, window));
        let avatar_under = if self.avatar_hovered {
            over(hover_bg, under)
        } else {
            under
        };
        let scale = window.scale_factor();
        let explore_hover =
            cx.listener(|this, hovered: &bool, _, _| this.explore_hovered = *hovered);
        let explore_click = cx.listener(|this, _: &ClickEvent, _, cx| {
            this.explore_menu ^= true;
            this.customizing_sidebar = false;
            cx.notify();
        });
        let mut item = |name: &'static str, glyph: &'static str| {
            let on = selected == Some(name);
            let fg = if on { t.text } else { t.text_tertiary };
            let id = SharedString::from(format!("rail-{name}"));
            let focus = focus::handle(id.clone(), 0, window, cx);
            let glyph = if on && matches!(name, "home" | "space" | "scheduled" | "plugins") {
                format!("{glyph}-filled")
            } else {
                glyph.to_owned()
            };
            focus::ring(
                div()
                    .id(id)
                    .relative()
                    .flex_none()
                    .size(px(36.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(RADIUS_RAIL)
                    .when(on, |d| d.child(fill(hover_bg)))
                    .child(motion::ButtonVisual {
                        glyph: icon::icon(&glyph, 20., fg).composited(Some(list)),
                        radius: RADIUS_RAIL,
                        hover: hover_bg,
                        foreground: hover_fg,
                        selected: on,
                    }),
                &focus,
                RADIUS_RAIL,
                px(1.),
                cx,
            )
        };
        // An unread dot (`bg-info-solid`, 8 px) `inset` px inside the item's top-right corner.
        let dot = move |inset: f32| {
            div()
                .absolute()
                .top(px(inset))
                .right(px(inset))
                .size(px(8.))
                .child(in_layer(
                    shapes::Decoration {
                        radius: Corners::all(Theme::RADIUS_FULL),
                        fill: Some(t.info_solid),
                        ..Default::default()
                    },
                    move || list,
                ))
        };
        let rail_tip =
            |item: Stateful<Div>, label: &'static str| tooltip(item, label, None, Side::Right);
        div()
            .tab_group()
            .tab_index(0)
            .tab_stop(false)
            .absolute()
            .left_0()
            .top(Theme::TITLEBAR_HEIGHT)
            .bottom_0()
            .w(RAIL_WIDTH)
            // `#app-shell-sidebar` (`[contain:layout_paint]`) starts at the rail's origin.
            .snap_origin()
            .flex()
            .flex_col()
            .items_center()
            .pt(px(5.))
            .pb(px(4.))
            .child(
                // `-m-0.5 p-0.5`: the list keeps 2 px for its items' focus rings. Blink
                // truncates the padding and the margin to LayoutUnits on their own.
                div()
                    .flex_1()
                    .w(px(40.))
                    .m(px(-2.))
                    .p(px(2.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .layer()
                    .child(rail_tip(
                        item("home", "home")
                            .when(self.attention, |d| d.child(dot(6.)))
                            .on_click(move |_, window, cx| {
                                let focus = window.focused(cx).filter(|_| home);
                                window.dispatch_action(Box::new(NewChat), cx);
                                window.defer(cx, move |window, cx| {
                                    if let Some(focus) = focus {
                                        focus.focus(window, cx);
                                    }
                                });
                            }),
                        "Home",
                    ))
                    .child(rail_tip(
                        item("space", "space").on_click(dispatch::<OpenSpace>),
                        "Space",
                    ))
                    .child(rail_tip(
                        item("scheduled", "calendar-check")
                            .when(self.scheduled_attention, |d| d.child(dot(6.)))
                            .on_click(dispatch::<OpenScheduled>),
                        "Scheduled",
                    ))
                    .child(rail_tip(
                        item("plugins", "plugins").on_click(dispatch::<OpenPlugins>),
                        "Plugins",
                    ))
                    // Explore has no tooltip; its marker follows the bound destination state.
                    // `absolute -end-0.5 -top-0.5` around a `size-5` box centering an `icon-xs`
                    // dot at `scale-50`.
                    .child(
                        item("explore", "explore")
                            .on_hover(explore_hover)
                            .on_click(explore_click)
                            .when(
                                self.unread_destinations
                                    .as_ref()
                                    .is_some_and(|ids| !ids.is_empty()),
                                |item| {
                                    item.child(
                                        div()
                                            .absolute()
                                            .top(px(-2.))
                                            .right(px(-2.))
                                            .size(px(20.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(
                                                canvas(
                                                    |_, _, _| {},
                                                    move |bounds, (), window, cx| {
                                                        shapes::paint_scaled(
                                                            &shapes::Decoration {
                                                                radius: Corners::all(
                                                                    Theme::RADIUS_FULL,
                                                                ),
                                                                fill: Some(info_solid),
                                                                ..Default::default()
                                                            },
                                                            Some(list),
                                                            bounds,
                                                            size(px(16.), px(16.)),
                                                            0.5,
                                                            window,
                                                            cx,
                                                        )
                                                    },
                                                )
                                                .size(px(16.)),
                                            ),
                                    )
                                },
                            ),
                    )
                    // A 1 px `border-t` on an empty box: Blink paints it rounded down to whole
                    // device px (at least 1), and the box is that tall.
                    .child(
                        div()
                            .w(px(24.))
                            .h(px(scale.floor().max(1.) / scale))
                            .bg(t.border),
                    )
                    // The pinned destinations reorder by drag (`sidebarElectron.rail.reorder`).
                    .children(pinned.into_iter().map(|destination| {
                        rail_tip(
                            item(destination.suffix(), destination.icon)
                                .on_click(move |_, window, cx| {
                                    window.dispatch_action((destination.action)(), cx);
                                })
                                .on_drag(RailDrag(destination), |drag, _, _, cx| {
                                    cx.new(|_| RailDrag(drag.0))
                                })
                                .on_drop(move |drag: &RailDrag, window, cx| {
                                    if drag.0.id != destination.id {
                                        window.dispatch_action(
                                            Box::new(EditSidebar(SidebarEdit::Move(
                                                drag.0.id.into(),
                                                destination.id.into(),
                                            ))),
                                            cx,
                                        );
                                    }
                                }),
                            destination.label,
                        )
                    }))
                    .child(shapes::top_fade(px(16.))),
            )
            .children(updater::rail(t, window, cx))
            .child(
                focus::ring(
                    div().id("rail-profile").role(gpui::Role::Button).aria_label(ja::tr("Profile")),
                    &profile_focus,
                    RADIUS_RAIL,
                    px(1.),
                    cx,
                )
                .size(px(36.))
                // The original composites the profile button: the avatar rasterizes in its layer.
                .layer()
                .flex()
                .items_center()
                .justify_center()
                .rounded(RADIUS_RAIL)
                .on_hover(cx.listener(|this, hovered: &bool, _, _| this.avatar_hovered = *hovered))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.profile_menu ^= true;
                    this.profile_help = false;
                    if this.profile_menu {
                        window.dispatch_action(Box::new(RefreshProfile), cx);
                    }
                    cx.notify();
                }))
                .child(motion::ButtonVisual {
                    glyph: div().size(px(24.)).child(avatar(avatar_under)),
                    radius: RADIUS_RAIL,
                    hover: hover_bg,
                    foreground: hover_fg,
                    selected: false,
                }),
            )
    }

    fn destination_available(&self, destination: &RailDestination) -> bool {
        match destination.id {
            "builtin:security" => self.security_available,
            SECURITY_CLOUD_DESTINATION => self.security_cloud_available,
            _ => true,
        }
    }

    fn pinned_destinations(&self) -> Vec<&'static RailDestination> {
        let mut pinned: Vec<_> = RAIL_DESTINATIONS
            .iter()
            .filter(|d| self.destination_available(d) && self.sidebar_layout.pinned(d))
            .collect();
        pinned.sort_by_key(|d| {
            self.sidebar_layout
                .order
                .iter()
                .position(|id| id == d.id)
                .unwrap_or(usize::MAX)
        });
        pinned
    }

    fn explore_menu(
        &self,
        t: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let hover = t.menu_item_hover;
        let menu_item = |id: SharedString, label, window: &mut Window, cx: &mut Context<Self>| {
            let focus = focus::handle(id.clone(), 0, window, cx);
            focus::ring(
                div()
                    .id(id)
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(12.))
                    .hover(move |s| s.bg(hover))
                    .child(text(label, 14., 20., 430., t.text)),
                &focus,
                px(12.),
                px(1.),
                cx,
            )
        };
        let editing = self.customizing_sidebar;
        let mode = menu_item(
            "explore-customize".into(),
            if editing { "Done" } else { "Customize" },
            window,
            cx,
        );
        let rows = RAIL_DESTINATIONS
            .iter()
            .filter(|d| {
                self.destination_available(d) && (editing || !self.sidebar_layout.pinned(d))
            })
            .map(|d| {
                let pinned = self.sidebar_layout.pinned(d);
                let row = menu_item(
                    format!("explore-{}", d.suffix()).into(),
                    d.label,
                    window,
                    cx,
                );
                if editing {
                    let toggle = menu_item(
                        format!("pin-{}", d.suffix()).into(),
                        if pinned { "Unpin" } else { "Pin to sidebar" },
                        window,
                        cx,
                    );
                    div()
                        .flex()
                        .justify_between()
                        .child(row)
                        .child(toggle.on_click(move |_, window, cx| {
                            window.dispatch_action(
                                Box::new(EditSidebar(SidebarEdit::Pin(d.id.into(), !pinned))),
                                cx,
                            );
                        }))
                        .into_any_element()
                } else {
                    row.on_click(cx.listener(move |this, _, window, cx| {
                        this.explore_menu = false;
                        window.dispatch_action((d.action)(), cx);
                        cx.notify();
                    }))
                    .into_any_element()
                }
            })
            .collect::<Vec<_>>();
        div()
            .absolute()
            .left(RAIL_WIDTH)
            .top(Theme::TITLEBAR_HEIGHT + px(180.))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                if !this.explore_hovered {
                    this.explore_menu = false;
                    this.customizing_sidebar = false;
                    cx.notify();
                }
            }))
            .child(composer::opaque_popover(
                t,
                if editing { 280. } else { 220. },
                |d| {
                    d.children(rows)
                        .child(mode.on_click(cx.listener(|this, _, _, cx| {
                            if this.customizing_sidebar {
                                this.explore_menu = false;
                            }
                            this.customizing_sidebar ^= true;
                            cx.notify();
                        })))
                },
            ))
    }

    /// Profile avatar menu (`codex.profileDropdown`, 26.1120 `profile-menu`): the account header,
    /// `Usage`, `Show Pet`, `Personalization`, `Settings`, the `Help` flyout (`sidebarHelp.*`)
    /// and `Log out`.
    /// shortcut: `Show Pet` keeps its label while Mini is open, a What's new post opens its
    /// changelog page instead of the in-app post dialog, and rows take no arrow keys; add them
    /// with a Mini visibility flag, a post dialog and menu focus handling.
    fn profile_menu(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        fn send(action: impl Action + Clone) -> MenuAction {
            Box::new(move |window, cx| window.dispatch_action(action.boxed_clone(), cx))
        }
        fn open(url: impl Into<SharedString>) -> MenuAction {
            let url = url.into();
            Box::new(move |_, cx| cx.open_url(&url))
        }
        let section = |label: &str| {
            send(screens::settings::subtrees::OpenSection {
                label: label.into(),
            })
        };
        let shortcut = |id| screens::settings::keyboard_shortcuts::shortcut_label(id, cx);
        let pet_shortcut = shortcut("openAvatarOverlay");
        let settings_shortcut = shortcut("settings");
        // `CODEX_MOBILE_SETUP_COMPLETED` picks `Set up mobile` or `Set up remote`; both need
        // ChatGPT sign-in and remote control.
        let mobile = cx
            .try_global::<screens::connections::ConnectionsState>()
            .filter(|s| self.profile.plan.is_some() && s.gates.remote_control())
            .filter(|s| s.connections.is_some())
            .map(|s| s.setup_complete);
        let p = &self.profile;
        let hover = t.menu_item_hover;
        let dim = t.text_tertiary;
        let help_open = self.profile_help;
        const MAIN_ROWS: [&str; 10] = [
            "profile-memory",
            "profile-account",
            "profile-usage",
            "profile-mini",
            "profile-personalization",
            "profile-settings",
            "profile-help",
            "profile-log-out",
            "profile-switch-account",
            "profile-upgrade",
        ];
        let row = |id: SharedString,
                   leading: Option<AnyElement>,
                   label: SharedString,
                   trailing: Option<AnyElement>,
                   action: Option<MenuAction>| {
            let is_help = id == "profile-help";
            // Hovering another main-menu row closes the flyout; its own rows keep it open.
            let in_main = MAIN_ROWS.contains(&id.as_ref());
            div()
                .id(ElementId::Name(id.clone()))
                .role(gpui::Role::MenuItem)
                .aria_label(label.clone())
                .debug_selector(move || id.to_string())
                .h(px(28.5625))
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(12.))
                .when(is_help && help_open, |d| d.bg(hover))
                .hover(move |s| s.bg(hover))
                .children(leading)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .child(text(label, 13., 18.5714, 430., t.text)),
                )
                .children(trailing)
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    if *hovered && in_main && this.profile_help != is_help {
                        this.profile_help = is_help;
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if is_help {
                        this.profile_help = true;
                    } else if let Some(action) = &action {
                        this.profile_menu = false;
                        this.profile_help = false;
                        action(window, cx);
                    }
                    cx.notify();
                }))
        };
        let lead = |name: &str| {
            Some(
                icon::icon(name, 16., t.text)
                    .opacity(0.75)
                    .into_any_element(),
            )
        };
        let trail = |s: String| Some(text(s, 12., 16., 430., dim).into_any_element());
        let external = || {
            Some(
                icon::icon("profile-external", 16., t.text_secondary)
                    .opacity(0.5)
                    .into_any_element(),
            )
        };
        // `ItemIcon` `size-[7px]` dots on the What's new timeline.
        let dot = || {
            Some(
                div()
                    .size(px(16.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .size(px(7.))
                            .rounded_full()
                            .border(px(1.33))
                            .border_color(dim),
                    )
                    .into_any_element(),
            )
        };
        let separator = || {
            div()
                .py(px(4.))
                .px(px(8.))
                .child(div().h(px(1.)).bg(t.border))
        };
        let name = p
            .name
            .clone()
            .or_else(|| match &self.account {
                Some(ProfileAccount::Chatgpt(email)) => email.clone(),
                Some(ProfileAccount::ApiKey) => Some("Logged in with API key".into()),
                None => None,
            })
            .unwrap_or_default();
        // No profile picture: the `bg-avatar-red` initial, 18 px around the 16 px icon box.
        let initial: String = name.chars().take(1).flat_map(char::to_uppercase).collect();
        let avatar = div()
            .size(px(16.))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .flex_none()
                    .size(px(18.))
                    .rounded_full()
                    .opacity(0.75)
                    .bg(gpui::hsla(23.7 / 360., 1., 0.549, 1.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(text(initial, 10., 10., 400., gpui::white())),
            )
            .into_any_element();
        let header = row("profile-account".into(), Some(avatar), name, None, None);
        let usage = row(
            "profile-usage".into(),
            lead("profile-usage"),
            ja::tr("Usage").into(),
            p.usage_left.map(|left| {
                text(format!("{left:.0}% left"), 13., 18.5714, 430., dim).into_any_element()
            }),
            Some(section("Usage & billing")),
        );
        let pet = row(
            "profile-mini".into(),
            lead("settings-mini-pets"),
            "Show Pet".into(),
            pet_shortcut.and_then(trail),
            Some(send(OpenMini)),
        );
        let settings = row(
            "profile-settings".into(),
            lead("settings-general"),
            ja::tr("Settings").into(),
            settings_shortcut.and_then(trail),
            Some(send(OpenSettings)),
        );
        let switch = (!matches!(self.account, Some(ProfileAccount::Chatgpt(_)))).then(|| {
            row(
                "profile-switch-account".into(),
                None,
                "Sign in with ChatGPT".into(),
                None,
                Some(send(SwitchAccount)),
            )
        });
        let personalization = row(
            "profile-personalization".into(),
            lead("settings-personalization"),
            "Personalization".into(),
            None,
            Some(section("Personalization")),
        );
        let upgrade = cx
            .try_global::<screens::settings::usage::State>()
            .filter(|state| matches!(state.plan.as_str(), "free" | "go"))
            .map(|state| {
                let url = if state.access.logged_in_pricing {
                    "https://chatgpt.com/#pricing"
                } else {
                    "https://chatgpt.com/pricing/"
                };
                row(
                    "profile-upgrade".into(),
                    None,
                    "Upgrade for higher limits".into(),
                    None,
                    Some(open(url)),
                )
            });
        let help = row(
            "profile-help".into(),
            lead("profile-help"),
            "Help".into(),
            Some(icon::icon("chevron-right", 16., dim).into_any_element()),
            None,
        );
        let log_out = row(
            "profile-log-out".into(),
            lead("sidebar-cmd-log-out"),
            "Log out".into(),
            None,
            Some(send(LogOut)),
        );
        let posts: Vec<_> = p
            .changelog
            .iter()
            .enumerate()
            .map(|(i, post)| {
                row(
                    format!("profile-changelog-{i}").into(),
                    dot(),
                    post.title.clone(),
                    Some(
                        text(post.date.clone(), 12., 16., 430., t.text_description)
                            .into_any_element(),
                    ),
                    Some(open(post.url.clone())),
                )
            })
            .collect();
        // Each post's `border-s` at `start-4 -translate-x-1/2` (its dot's center) runs from
        // 8 px below that dot (`top-1/2 my-2`) to 8 px above the next row's (`-bottom-1/2`).
        // Positioned, it paints above every row's hover fill, so it follows the rows here.
        let rails = (0..posts.len()).map(|i| {
            div()
                .absolute()
                .left(px(4. + 15.5))
                .top(px(4. + 26.5625 + 28.5625 * (i as f32 + 0.5) + 8.))
                .h(px(28.5625 - 16.))
                .w(px(1.))
                .bg(t.border)
        });
        let full_changelog = row(
            "profile-full-changelog".into(),
            dot(),
            "Full changelog".into(),
            external(),
            Some(open(CHANGELOG_URL)),
        );
        let mobile = mobile.map(|done| {
            row(
                "profile-set-up-mobile".into(),
                lead("settings-connections"),
                if done {
                    "Set up remote"
                } else {
                    "Set up mobile"
                }
                .into(),
                None,
                Some(send(OpenMobileSetup)),
            )
        });
        let chrome = p.chrome_extension_setup.then(|| {
            row(
                "profile-chrome-extension".into(),
                lead("profile-chrome"),
                "Set up Chrome extension".into(),
                None,
                Some(section("Computer use")),
            )
        });
        let shortcuts = row(
            "profile-keyboard-shortcuts".into(),
            lead("profile-keyboard-shortcuts"),
            "Keyboard shortcuts".into(),
            None,
            Some(send(ShowKeyboardShortcuts)),
        );
        let guide = row(
            "profile-user-guide".into(),
            lead("profile-user-guide"),
            "User guide".into(),
            None,
            Some(open(USER_GUIDE_URL)),
        );
        let privacy = p.privacy_center.then(|| {
            row(
                "profile-privacy-center".into(),
                lead("profile-privacy-center"),
                "Privacy center".into(),
                external(),
                Some(open(PRIVACY_CENTER_URL)),
            )
        });
        let flyout = help_open.then(|| {
            composer::popover(t, 277.265_63, |d| {
                d.relative()
                    .child(
                        div()
                            .h(px(26.5625))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .child(text("What's new", 12., 16., 430., dim)),
                    )
                    .children(posts)
                    .child(full_changelog)
                    .children(rails)
                    .child(separator())
                    .children(mobile)
                    .children(chrome)
                    .child(shortcuts)
                    .child(guide)
                    .children(privacy)
            })
            // `alignToParentBottom`: its last row lines up with `Help`.
            .mb(px(28.8125))
        });
        div()
            .absolute()
            .left(px(48.))
            .bottom(px(5.625))
            .flex()
            .items_end()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                if !this.avatar_hovered {
                    this.profile_menu = false;
                    this.profile_help = false;
                    cx.notify();
                }
            }))
            // The original's 1 px border sits inside its 230 px box: rows start 5 px in.
            .child(composer::popover(t, 230., |d| {
                d.p(px(5.))
                    .child(header)
                    .children(switch)
                    .child(separator())
                    .child(usage)
                    .when(cfg!(windows), |menu| menu.child(row(
                        "profile-memory".into(),
                        lead("profile-usage"),
                        if ja::enabled() { "メモリ使用量" } else { "Memory usage" }.into(),
                        None,
                        Some(send(ToggleResources)),
                    )))
                    .child(pet)
                    .child(personalization)
                    .child(settings)
                    .children(upgrade)
                    .child(separator())
                    .child(help)
                    .child(log_out)
            }))
            .children(flyout)
    }

    /// `.sidebar-navigation`, transparent over the window color since 26.1120. It is a
    /// composited cc layer (`.layer()`).
    /// While the toggle springs, the content fades with `progress` and slides from -16 px.
    fn sidebar_panel(&self, progress: f32) -> Div {
        div()
            .tab_group()
            .tab_index(1)
            .tab_stop(false)
            .absolute()
            .left(RAIL_WIDTH)
            .top_0()
            .bottom_0()
            .w(self.sidebar_width - RAIL_WIDTH)
            .flex()
            .flex_col()
            .overflow_hidden()
            .layer()
            .child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .relative()
                    .left(px(-16.) * (1. - progress))
                    .opacity(progress)
                    .child(self.sidebar.clone()),
            )
    }

    /// `_MainContentSurface`'s content box, square since 26.1120: its fill paints with the page
    /// in `render`. `left` is its edge; open, the content starts past the hairline.
    fn main_panel(
        &self,
        left: Pixels,
        open: bool,
        focus: &gpui::FocusHandle,
        theme: &Theme,
        hairline_width: Pixels,
        cx: &Context<Self>,
    ) -> Div {
        let shell = cx.entity().downgrade();
        let measured = canvas(
            move |bounds, window, cx| {
                let outer_width = window.viewport_size().width - left;
                shell
                    .update(cx, |shell, _| {
                        shell.main_content_inline_inset =
                            (outer_width - bounds.size.width).max(px(0.));
                    })
                    .ok();
            },
            |_, (), _, _| {},
        )
        .absolute()
        .size_full();
        // Customize's sidebar lists every installed plugin; uncached, each hover or scroll
        // there re-rendered the whole Plugins or Skills page.
        let main = if self.main.entity_type() == std::any::TypeId::of::<screens::plugins::Page>() {
            let style = gpui::StyleRefinement::default().size_full();
            self.main.clone().cached(style).into_any_element()
        } else {
            self.main.clone().into_any_element()
        };
        let panel = div()
            .tab_group()
            .tab_index(3)
            .tab_stop(false)
            .track_focus(focus)
            .absolute()
            .top(Theme::TITLEBAR_HEIGHT)
            .right_0()
            .bottom_0()
            .overflow_hidden()
            .child(if let Some(bottom) = &self.bottom {
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(div().flex_1().min_h_0().child(main))
                    .child(
                        div()
                            .h(px(280.))
                            .min_h(px(160.))
                            .max_h(gpui::relative(0.5))
                            .flex_none()
                            .border_t_1()
                            .border_color(theme.border)
                            .child(bottom.clone()),
                    )
                    .into_any_element()
            } else {
                main
            })
            .child(measured);
        panel.left(if open { left + hairline_width } else { left })
    }

    fn titlebar(&self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let native_inset = if cfg!(windows) || window.is_fullscreen() {
            px(2.)
        } else {
            px(82.)
        };
        // The native traffic-light inset does not scale with the UI.
        let nav_left = native_inset / window.ui_scale() + px(6.);
        // The header is the window drag region (`-webkit-app-region: drag`, macOS hiddenInset);
        // its buttons are `no-drag`: each stops the press before the move handler below.
        // Disabled history controls do not participate in keyboard navigation.
        let mut nav = |id: &'static str, glyph: icon::Icon, enabled: bool| {
            if enabled {
                let focus = focus::handle(id, 0, window, cx);
                focus::ring(
                    icon_button(id, glyph, t),
                    &focus,
                    RADIUS_BUTTON_MD,
                    px(2.),
                    cx,
                )
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    focus.read(cx).handle.clone().focus(window, cx);
                    cx.stop_propagation();
                })
            } else {
                div()
                    .id(id)
                    .size(px(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(glyph.opacity(0.4))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            }
            .debug_selector(move || id.into())
            .absolute()
            .top(px(9.))
        };
        // Open, Back and Forward end the sidebar's top row; closed, they follow its toggle.
        let history_left = if self.sidebar_open && !cfg!(windows) {
            self.sidebar_width - px(72.)
        } else {
            nav_left + px(36.)
        };
        // 26.1120's chevrons; Back's path is not chevron-right's mirror.
        let back = icon::icon("chevron-left-back", 16., t.text_tertiary);
        let forward = icon::icon("chevron-right", 16., t.text_tertiary);
        let back = nav("back", back, self.can_go_back);
        let forward = nav("forward", forward, self.can_go_forward);
        let sidebar_focus = focus::handle("toggle-sidebar", 0, window, cx);
        let new_tab_focus = focus::handle("new-tab", 0, window, cx);
        div()
            .tab_group()
            .tab_index(2)
            .tab_stop(false)
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(Theme::TITLEBAR_HEIGHT)
            .on_mouse_down(MouseButton::Left, |e, window, _| {
                if e.click_count == 2 {
                    window.titlebar_double_click();
                } else {
                    window.start_window_move();
                }
            })
            .when(
                cfg!(windows)
                    && self.chat_chrome
                    && self.sidebar_open
                    && self.sidebar_width >= px(290.),
                |bar| {
                    let menu = |id: &'static str, label: &'static str| {
                        div()
                            .id(id)
                            .h(px(28.))
                            .px(px(6.))
                            .rounded(px(6.))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .hover({
                                let fill = t.list_hover;
                                move |s| s.bg(fill)
                            })
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(text(ja::tr(label), 12., 18., 450., t.text_secondary))
                    };
                    bar.child(
                        div()
                            .absolute()
                            .top(px(9.))
                            .left(px(111.))
                            .flex()
                            .items_center()
                            .child(menu("menu-file", "File").on_click(dispatch::<ShowFileMenu>))
                            .child(menu("menu-edit", "Edit").on_click(dispatch::<ShowEditMenu>))
                            .child(menu("menu-view", "View").on_click(dispatch::<ShowViewMenu>))
                            .child(menu("menu-help", "Help").on_click(dispatch::<ShowHelpMenu>)),
                    )
                },
            )
            .child(tooltip(
                back.left(history_left).on_click(dispatch::<GoBack>),
                "Back",
                Some(if cfg!(windows) { "Ctrl+[" } else { "⌘[" }),
                Side::Bottom,
            ))
            .child(tooltip(
                forward
                    .left(history_left + px(36.))
                    .on_click(dispatch::<GoForward>),
                "Forward",
                Some(if cfg!(windows) { "Ctrl+]" } else { "⌘]" }),
                Side::Bottom,
            ))
            .when(self.chat_chrome, |d| {
                d.child(tooltip(
                    focus::ring(
                        icon_button(
                            "toggle-sidebar",
                            if self.sidebar_open {
                                icon::icon("sidebar", 16., t.text_tertiary)
                            } else {
                                // Closed, Chromium composites the titlebar's Show sidebar and
                                // New chat icons: they blit into a layer of their own.
                                icon::icon("sidebar-hidden", 16., t.text_tertiary).own_layer(None)
                            },
                            t,
                        ),
                        &sidebar_focus,
                        RADIUS_BUTTON_MD,
                        px(2.),
                        cx,
                    )
                    .role(gpui::Role::Button)
                    .aria_label(if self.sidebar_open {
                        "Hide sidebar"
                    } else {
                        "Show sidebar"
                    })
                    .size(px(32.))
                    .absolute()
                    .left(nav_left)
                    .top(px(7.))
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        sidebar_focus.read(cx).handle.clone().focus(window, cx);
                        cx.stop_propagation();
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx))),
                    "Toggle sidebar",
                    Some(if cfg!(windows) {
                        "Ctrl+Shift+S"
                    } else {
                        "⇧⌘S"
                    }),
                    Side::Bottom,
                ))
            })
            // Closed, the titlebar also carries New chat after Show sidebar, except on Home,
            // which already is a new chat.
            .when(
                self.chat_chrome
                    && !self.sidebar_open
                    && self.main.entity_type() != std::any::TypeId::of::<screens::home::HomeMain>(),
                |d| {
                    d.child(tooltip(
                        icon_button(
                            "titlebar-new-chat",
                            icon::icon("sidebar-cmd-new-chat", 16., t.text_tertiary)
                                .own_layer(None),
                            t,
                        )
                        .role(gpui::Role::Button)
                        .aria_label(crate::ja::tr("New chat"))
                        .absolute()
                        .left(nav_left + px(108.))
                        .top(px(9.))
                        .on_click(dispatch::<NewChat>),
                        "New chat",
                        Some(if cfg!(windows) { "Ctrl+N" } else { "⌘N" }),
                        Side::Bottom,
                    ))
                },
            )
            .when(self.new_tab, |d| {
                d.child(
                    focus::ring(div().id("new-tab"), &new_tab_focus, px(8.), px(2.), cx)
                        .absolute()
                        .top(px(7.))
                        .right(px(8.))
                        .size(px(32.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            new_tab_focus.read(cx).handle.clone().focus(window, cx);
                            cx.stop_propagation();
                        })
                        .on_click(|_, window, cx| {
                            window.dispatch_action(
                                Box::new(crate::screens::diff::panel::OpenNewSideTab),
                                cx,
                            )
                        })
                        // Chromium squashes it into the titlebar's overlap layer, at whole
                        // device px (layer 44 at (380, 0) at 2x, layer 97 at (0, 0) at 110%).
                        // The side-panel toggle is the sidebar glyph `rotate-180`; the glyph is
                        // symmetric about its horizontal axis, so a mirror draws the same.
                        .child(
                            icon::icon("sidebar", 16., t.text_tertiary)
                                .flip_x()
                                .own_layer(Some(Point::default())),
                        ),
                )
            })
            .when_some(self.header_actions.clone(), |bar, actions| {
                bar.child(
                    div()
                        .absolute()
                        .top(px(9.))
                        .right(px(52.))
                        .h(px(28.))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(actions),
                )
            })
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let main_focus = focus::handle("main-content", -1, window, cx);
        let main_focus = main_focus.read(cx).handle.clone().tab_stop(false);
        let skip_focus = focus::handle("skip-to-content", -1, window, cx);
        let skip_link = focus::ring(
            div()
                .id("skip-to-content")
                .role(gpui::Role::Link)
                .aria_label("Skip to content")
                .absolute()
                .left(px(88.))
                .top(px(8.))
                .size(px(1.))
                .overflow_hidden()
                .opacity(0.)
                .focus(|mut s| {
                    s.overflow.x = Some(gpui::Overflow::Visible);
                    s.overflow.y = Some(gpui::Overflow::Visible);
                    // Include the original 1 px border in the padding; the decoration paints it.
                    s.w_auto().h_auto().px(px(17.)).py(px(7.)).opacity(1.)
                })
                .child(shapes::decoration(shapes::Decoration {
                    radius: Corners::all(RADIUS_BUTTON_XL),
                    corner: shapes::Corner::Squircle,
                    fill: Some(t.button_primary_solid),
                    border: Some((px(1.), t.border)),
                    ..Default::default()
                }))
                .child(text(
                    "Skip to content",
                    14.,
                    18.,
                    430.,
                    t.surface_elevated_secondary,
                )),
            &skip_focus,
            RADIUS_BUTTON_XL,
            px(2.),
            cx,
        )
        .on_click({
            let main_focus = main_focus.clone();
            move |_, window, cx| main_focus.focus(window, cx)
        })
        .on_key_down({
            let main_focus = main_focus.clone();
            move |event, window, cx| {
                if event.keystroke.key == "enter" {
                    main_focus.focus(window, cx);
                    cx.stop_propagation();
                }
            }
        });
        // Chromium paints the page (everything over the body background) into one composited
        // layer: its tile holds `_PageSurfaceLayout`'s translucent color and `bg-surface/50`
        // gradient, the surface behind the main panel (`rounded-s-xl-base bg-surface`, full
        // height from the sidebar's edge) and the main panel's square fill; the compositor
        // blends the tile onto the body.
        let layout =
            [t.page_surface_layout, t.surface.opacity(0.5)].map(|fill| shapes::Decoration {
                fill: Some(fill),
                ..Default::default()
            });
        let r = Theme::RADIUS_XL_BASE;
        let left_corners = Corners {
            top_left: r,
            bottom_left: r,
            ..Default::default()
        };
        let surface = shapes::Decoration {
            radius: left_corners,
            fill: Some(t.surface),
            ..Default::default()
        };
        // The surface's 0.5 px ring (`--color-border`) shows over the main panel's fill.
        let ring = shapes::Decoration {
            radius: left_corners,
            border: Some((MAIN_HAIRLINE, t.border)),
            ..Default::default()
        };
        let main_fill = shapes::Decoration {
            fill: Some(t.surface),
            ..Default::default()
        };
        let now = cx.background_executor().now();
        if let Some((started, _)) = self.sidebar_motion
            && now.saturating_duration_since(started) < motion::RELAXED
        {
            window.request_animation_frame();
        }
        let progress = self.sidebar_progress(now);
        // The original keeps the page-sidebar shape (`data-app-shell-page-sidebar`) above 0.1
        // of progress.
        let docked = self.layout_progress(now);
        let open = docked > 0.1;
        let main_left = RAIL_WIDTH + (self.sidebar_width - RAIL_WIDTH) * docked;
        let scale = window.scale_factor();
        let hairline_width = px((f32::from(MAIN_HAIRLINE) * scale).floor().max(1.) / scale);
        let main_layer = self.main_composited && self.main_layer;
        let under = body_color(&t, window);
        #[cfg(target_os = "macos")]
        let opaque_scroll = self.main_opaque_scroll.clone();
        let page = canvas(
            |_, _, _| {},
            move |bounds, (), window, cx| {
                let mut main = main_box(bounds, main_left, window.scale_factor());
                let surface_box =
                    Bounds::from_corners(point(main.left(), bounds.top()), bounds.bottom_right());
                if open {
                    main.origin.x += hairline_width;
                    main.size.width -= hairline_width;
                }
                window.with_skia_layer(255, |window| {
                    for layer in &layout {
                        shapes::paint(layer, None, bounds, window, cx);
                    }
                    shapes::paint(&surface, None, surface_box, window, cx);
                    #[cfg(target_os = "macos")]
                    if main_layer
                        && let Some(scroll) = &opaque_scroll
                        && scroll.max_offset().y > px(0.)
                    {
                        shapes::paint_page_occlusion(bounds, scroll.bounds(), under, window, cx);
                    }
                    if !main_layer {
                        shapes::paint(&main_fill, None, main, window, cx);
                    }
                });
                if main_layer {
                    window.with_skia_layer(255, |window| {
                        shapes::paint(&main_fill, None, main, window, cx)
                    });
                }
                shapes::paint(&ring, None, surface_box, window, cx);
            },
        )
        .absolute()
        .size_full();
        let sidebar = (progress > 0.).then(|| {
            let panel = div()
                .absolute()
                .left_0()
                .top(Theme::TITLEBAR_HEIGHT)
                .bottom_0()
                // Docked, the main surface covers the panel past its left edge while it moves.
                .w(if self.overlay {
                    self.sidebar_width
                } else {
                    main_left
                })
                .overflow_hidden()
                .snap_origin()
                .child(self.sidebar_panel(progress));
            // An overlay floats over the main surface, so it casts a shadow.
            if self.overlay {
                panel.shadow_lg()
            } else {
                panel
            }
        });
        let (sidebar_below, sidebar_above) = if self.overlay {
            (None, sidebar)
        } else {
            (sidebar, None)
        };
        // The rail and titlebar do not overlap the panels, so they paint after the frame.
        div()
            .size_full()
            .relative()
            .overflow_hidden()
            .on_key_down(focus::tab)
            .font_family(SANS)
            .bg(under)
            .child(page)
            // `#app-shell-sidebar`, around the rail too, is `[contain:layout_paint]`: its
            // content drops a fractional (zoomed) top.
            .children(sidebar_below)
            .child(self.main_panel(main_left, open, &main_focus, &t, hairline_width, cx))
            .children(sidebar_above)
            .when(self.sidebar_open, |d| {
                d.child(
                    div()
                        .id("sidebar-resize")
                        .role(gpui::Role::Splitter)
                        .absolute()
                        .left(self.sidebar_width - px(8.))
                        .top_0()
                        .bottom_0()
                        .w(px(16.))
                        .cursor(CursorStyle::ResizeLeftRight)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, e: &MouseDownEvent, _, cx| {
                                this.sidebar_drag_offset = Some(e.position.x - this.sidebar_width);
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        ),
                )
            })
            .when_some(self.sidebar_drag_offset, |d, offset| {
                let moved = cx.entity().downgrade();
                let released = moved.clone();
                d.child(drag_layer(
                    move |x, _, cx| {
                        moved
                            .update(cx, |this, _| {
                                let width = x - offset;
                                this.sidebar_open = width >= px(145.);
                                if this.sidebar_open {
                                    this.sidebar_width = width.clamp(px(290.), px(520.));
                                }
                            })
                            .ok();
                    },
                    move |cx| {
                        released
                            .update(cx, |this, cx| {
                                this.sidebar_drag_offset = None;
                                cx.notify();
                            })
                            .ok();
                    },
                ))
            })
            .child(self.rail(&t, window, cx))
            .child(self.titlebar(&t, window, cx))
            .child(skip_link)
            .when(self.profile_menu, |d| d.child(self.profile_menu(&t, cx)))
            .when(self.explore_menu, |d| {
                d.child(self.explore_menu(&t, window, cx))
            })
    }
}

/// The window-wide capture layer of a live drag: `on_move` with every pointer x (then a
/// refresh) until the left button's release, then `on_release`.
pub(crate) fn drag_layer(
    on_move: impl Fn(Pixels, &mut Window, &mut App) + 'static,
    on_release: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |_, (), window, _| {
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture {
                    on_move(e.position.x, window, cx);
                    window.refresh();
                }
            });
            window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture && e.button == MouseButton::Left {
                    on_release(cx);
                }
            });
        },
    )
    .absolute()
    .size_full()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn over_matches_chromium() {
        let red = |c: Hsla| (Rgba::from(c).r * 255.).round() as u8;
        // refs/home/dark@1280x832.png, from the original's dark tokens: titlebar and rail 36,
        // sidebar 29.
        let layout = over(gpui::rgba(0x282828cc).into(), gpui::rgba(0x141414ff).into());
        assert_eq!(red(layout), 36);
        assert_eq!(red(over(gpui::rgba(0x181818a6).into(), layout)), 29);
    }

    #[test]
    fn sidebar_moves_pins_without_losing_unlisted_destinations() {
        let mut layout = SidebarLayout {
            order: vec!["builtin:future".into()],
            ..SidebarLayout::default()
        };
        layout.edit(SidebarEdit::Move(
            "builtin:sites".into(),
            "builtin:pull-requests".into(),
        ));
        assert_eq!(
            &layout.order[..3],
            ["builtin:future", "builtin:sites", "builtin:pull-requests"]
        );
        layout.edit(SidebarEdit::Pin("builtin:sites".into(), false));
        assert!(!layout.pinned(&RAIL_DESTINATIONS[1]));
        layout.edit(SidebarEdit::Pin("builtin:sites".into(), true));
        assert!(layout.pinned(&RAIL_DESTINATIONS[1]));
        assert_eq!(layout.order.last().unwrap(), "builtin:sites");
    }
}
