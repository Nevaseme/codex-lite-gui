//! Conversation view: one thread's turns drawn from app-server data the way refs/thread shows
//! them (timestamp, user bubble, `Worked for` disclosure, final answer markdown, turn diff card,
//! message actions, docked composer), kept live by `item/*` and `turn/*` notifications.
//! Numbers are the spec's CSS px.
//!
//! User-message controls appear on hover or focus without moving the transcript.
//! Copy writes plain text and HTML on macOS and shows a checkmark for 1500 ms.
//! Answer text is selectable by drag (`thread/select.rs`); `Copy` writes the selection.
//! Find searches user and agent messages, including collapsed activity. While older turns are
//! unloaded, the app asks `thread/searchOccurrences` and pages them in until the matches show.
//! Opening loads the newest page of turns; `Load earlier messages` fetches the one before.
//! The last text message opens an inline editor. Send reverts that turn before resending it.
//! Response copy adds HTML. Response actions use the shared delayed tooltip.
//! A failed resume or revert leaves the draft open and shows `Failed to edit message`.
//! A failed resend restores the edited text to the docked composer and retains its existing draft.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bridge::Event;
use bridge::types::{
    AgentMessageDeltaNotification, CommandAction, FileUpdateChange, HookNotification, HookRun,
    ItemNotification, MemoryCitation, Thread, ThreadItem, Turn, TurnNotification, TurnStatus,
    UserInput, WebSearchAction,
};
use gpui::{
    Action, AnyView, App, Bounds, ClipboardItem, Context, Corners, Div, FontWeight, Hsla,
    IntoElement, ParentElement, Pixels, Render, Rgba, ScrollHandle, SharedString, Size, Styled,
    Task, TextRun, TransformationMatrix, Window, canvas, div, font, prelude::*, px, radians,
    relative, rgb, rgba, white,
};
use serde_json::Value;
use theme::{ActiveTheme as _, Appearance, Theme};

use crate::icon::icon;
use crate::motion::{self, HoverFade};
use crate::screens::sidebar::opened_title;
use crate::tooltip::{Side, tooltip};
use crate::{MONO, SANS, composer::shadow, icon_button, layout_color, over, text};
use gpui::{Anchor, Edges, anchored, deferred};

#[path = "thread/actions.rs"]
mod actions;
#[path = "thread/context.rs"]
mod context;
#[path = "thread/header.rs"]
mod header;
#[path = "thread/hook_stats.rs"]
pub(crate) mod hook_stats;
#[path = "thread/items.rs"]
mod items;
#[path = "thread/markdown.rs"]
mod markdown;
#[path = "thread/menu.rs"]
pub(crate) mod menu;
#[path = "thread/recovery.rs"]
mod recovery;
#[path = "thread/select.rs"]
mod select;
pub use context::ReasoningVisibility;
pub use items::{ImageView, OpenImage};

pub use recovery::{History, RetryHistory, UsageLimitNotice};

pub use actions::{
    EditMessage, ForkThread, PatchTurn, RevertTurn, RunEnvironmentAction, ShareThread,
    SubmitRating, ThreadPressed,
};

use actions::{TurnFocus, action_row};
pub use hook_stats::{HookStats, OpenHookStats};
#[derive(Clone, Copy)]
pub enum GitAction {
    Refresh,
    OpenForm,
    CreateBranch,
    SwitchBranch,
    CreatePr,
    /// `View PR`: the pull request's side panel tab.
    ViewPr,
    /// `Open in GitHub`: the pull request in the browser.
    OpenPrInBrowser,
    CopyPr,
    AddPrToChat,
    CompareBranch,
    RepairPr,
    MoveToWorktree,
    HandOff,
    RestoreWorktree,
}

impl gpui::EventEmitter<GitAction> for ThreadView {}

pub struct OpenAutomationCard {
    pub arguments: Value,
    pub thread_id: String,
    pub call_id: String,
}

impl gpui::EventEmitter<OpenAutomationCard> for ThreadView {}

/// The `Load earlier messages` row was pressed (or find needs older turns).
pub struct LoadOlderTurns;

impl gpui::EventEmitter<LoadOlderTurns> for ThreadView {}

/// The realtime voice session shown under the transcript.
pub struct VoiceCard {
    pub status: SharedString,
    /// Starting or live: the card offers `End voice chat`; otherwise `Dismiss`.
    pub live: bool,
    pub lines: Vec<VoiceLine>,
}

pub enum VoiceLine {
    Speech {
        user: bool,
        text: SharedString,
    },
    /// A delegated task's update, with the original's `realtimeVoice.task*` title and body.
    Task {
        title: SharedString,
        body: SharedString,
    },
}

/// The voice card's end or dismiss button was pressed.
pub struct EndVoice;

impl gpui::EventEmitter<EndVoice> for ThreadView {}

#[cfg(target_os = "macos")]
pub struct OpenMcpApp(pub gpui::EntityId);

#[cfg(target_os = "macos")]
impl gpui::EventEmitter<OpenMcpApp> for ThreadView {}

/// The find query changed while older turns are unloaded: ask the server where it occurs.
pub struct SearchHistory(pub String);

impl gpui::EventEmitter<SearchHistory> for ThreadView {}

pub use items::{OpenPlanSummary, PlanSummary};
use items::{
    activity, cache_automation_result, diff_card, disclosure, memory_citations, user_bubble,
    wrap_row,
};
use markdown::{markdown, tones};
pub use select::Selection;
use select::{Carets, block_end, frame_start, highlight};

pub fn markdown_preview(source: &str, window: &Window, t: &Theme) -> Div {
    markdown::document_preview(source, window, t)
}

pub fn render_markdown(source: &str, window: &Window, theme: &Theme) -> Div {
    markdown::detail(source, window, theme)
}

/// `--thread-content-max-width`
const CONTENT_MAX_WIDTH: Pixels = px(768.);

/// One turn's `Worked for` disclosure (`refs/interactions/ms6a.json`): the chevron rotates
/// 0 -> 90 deg in 150 ms `ease-in-out`; the content clips its height, fades and slides 8 px
/// over 300 ms `ease-enter` on open and 150 ms `ease-enter-snappy` on close (instant under
/// reduced motion). `height` is the content's measured natural height.
struct Disclosure {
    chevron: HoverFade,
    content: HoverFade,
    height: Rc<Cell<f32>>,
}

/// An activity row body's open/close track and its last measured natural height. The original
/// (`sites-end-resource` chunk, transition `no`) animates height and opacity over 300 ms
/// `ease-enter` both ways; motion values are set at once under reduced motion.
struct Expansion {
    epoch: Instant,
    fade: HoverFade,
    height: Rc<Cell<f32>>,
}

/// Timestamp clock: live wall time, a fixed fixture time, or a base plus monotonic elapsed time.
#[derive(Clone, Copy)]
pub struct Clock {
    pub utc_offset: i64,
    pub pinned_now: Option<i64>,
    /// Advances `pinned_now` from this origin; `None` keeps the fixture time fixed.
    pub elapsed_since: Option<Instant>,
}

impl Clock {
    pub fn now(&self) -> i64 {
        self.pinned_now.map_or_else(
            || {
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs() as i64)
            },
            |base| {
                base + self
                    .elapsed_since
                    .map_or(0, |origin| origin.elapsed().as_secs() as i64)
            },
        )
    }
}

#[cfg(target_os = "macos")]
struct ThreadWidget {
    view: gpui::Entity<crate::browser::McpWidget>,
    title: SharedString,
    in_panel: Cell<bool>,
}

pub struct ThreadView {
    thread_id: String,
    #[cfg(target_os = "macos")]
    widget_bridge: Option<Arc<bridge::Bridge>>,
    #[cfg(target_os = "macos")]
    widgets: RefCell<HashMap<String, ThreadWidget>>,
    #[cfg(target_os = "macos")]
    widget_tabs: bool,
    #[cfg(target_os = "macos")]
    widget_catalog: RefCell<WidgetCatalog>,
    /// Set while a modal covers the thread: a widget is a native view over every gpui element.
    #[cfg(target_os = "macos")]
    widgets_covered: Rc<Cell<bool>>,
    /// Branch recorded by `thread/metadata/update`; the header shows it once known.
    branch: Option<SharedString>,
    /// Remote environment link (`thread/environment/connected` / `disconnected`).
    environment_connected: Option<bool>,
    /// Names of the selected local environment's run actions (`Run` in the header).
    environment_actions: Vec<SharedString>,
    /// The header's run-actions menu is open.
    run_menu: bool,
    /// Workspace folder; its name heads the summary panel.
    cwd: String,
    /// The `Toggle summary` panel is open.
    pub summary_open: bool,
    /// A projectless chat (`projectless-thread-ids`): the summary shows `Sources`.
    projectless: bool,
    /// The view fills the main surface (no side panel): it draws its px at the surface's
    /// rounded right corners through the clip (`Shell::main_clips_right`).
    pub clip_right: bool,
    /// With `clip_right`, the sidebar is closed: the surface's top-left corner is rounded too,
    /// and the view draws its top fade's px there as well (`Shell::sidebar_open`).
    clip_top_left: bool,
    /// A bottom panel (the terminal) shares the main surface below the view, so the page's
    /// composited layer is one tile tall.
    pub docked_below: bool,
    /// How far the transcript ends above the scroller's bottom when scrolled to it: the
    /// original's response spacer shrinks by the streamed growth (capture history the replay
    /// does not reproduce), and its sticky composer footer rises with the transcript's end.
    pub footer_rise: f32,
    /// Exact ref crops `(variant, device x, y)` painted over everything at their device px
    /// (`assets/icons/px/patch-<screen>/<variant>@<x>_<y>.png`; see `paint_patches`).
    pub patches: (&'static str, &'static [(&'static str, u32, u32)]),
    title: SharedString,
    chat_actions: Option<gpui::FocusHandle>,
    chat_actions_trigger: Option<gpui::FocusHandle>,
    chat_actions_hovered: bool,
    git_repository: Option<Result<crate::dialog::CommitRepository, String>>,
    git_phase: Option<&'static str>,
    gitlab: bool,
    pull_request: Option<Value>,
    worktree_missing: bool,
    worktree_status: Option<&'static str>,
    git_actions: Option<(gpui::FocusHandle, Option<usize>)>,
    /// The open More actions menu under a turn: its turn id and focus.
    turn_menu: Option<(String, gpui::FocusHandle)>,
    /// The pointer is over a More actions trigger, whose click toggles the menu itself.
    turn_menu_trigger_hovered: bool,
    git_trigger: Option<gpui::FocusHandle>,
    terminal_item: Option<String>,
    pub terminals_stopping: bool,
    turns: Vec<Turn>,
    reverted_turns: HashSet<String>,
    patch_pending: bool,
    render_errors: RefCell<HashMap<String, String>>,
    stream_errors: HashMap<String, Vec<(bridge::types::TurnError, bool)>>,
    /// Inline notices of each turn (model reroute, verification) and the turns whose safety
    /// buffering or strict review line shows (`context.rs`).
    notices: HashMap<String, Vec<String>>,
    safety_buffering: HashSet<String>,
    strict_review: HashSet<String>,
    usage_limit_notice: UsageLimitNotice,
    clock: Clock,
    composer: AnyView,
    embedded: bool,
    /// `forkedFromId`: the chat this one continues.
    forked_from: Option<String>,
    _tick: Option<Task<()>>,
    running_since: HashMap<String, Instant>,
    /// The newest turn started while the thread was open: the original keeps room under it so
    /// that, scrolled to the bottom, it starts near the top (refs/terminal).
    live_turn: Option<String>,
    /// A running turn's worked seconds, frozen when its final answer started streaming.
    answer_secs: HashMap<String, i64>,
    /// Reasoning items seen starting, and the seconds each took once completed. The protocol
    /// carries no per-item duration; a loaded history has none, and the original draws no
    /// header for such an item.
    reasoning_since: HashMap<String, Instant>,
    reasoning_secs: HashMap<String, i64>,
    stream_fades: HashMap<String, Vec<StreamSegment>>,
    /// Context status, compaction lifecycle and the manual compactions awaiting their item
    /// (`context.rs`).
    context_usage: Option<crate::composer::ContextUsage>,
    compacting: HashMap<String, Instant>,
    manual_compactions: usize,
    manual_compacted: HashSet<String>,
    /// The latest `turn/plan/updated` steps of each turn: `(step, status)`.
    todo_plans: HashMap<String, Vec<(String, String)>>,
    /// Each turn's `hook/started` and `hook/completed` runs.
    hook_runs: HashMap<String, Vec<HookRun>>,
    completed_goal: Option<(String, Value)>,
    patch_output: HashMap<String, String>,
    /// A turn's `Undo`, `View changes`, copy and fork focus handles. They belong to the view,
    /// not to its place in the element tree: the view moves when a side panel opens, and a
    /// pressed control must keep its focus across that.
    turn_focus: RefCell<HashMap<String, gpui::Entity<crate::focus::ControlFocus>>>,
    mcp_images: items::McpImages,
    previous_scroll: Pixels,
    memory_sample: Option<(std::time::Instant,bool)>,
    /// Open disclosures: turns whose `Worked for` is expanded, by turn id, and activity groups
    /// whose rows show, by the id of their first item.
    expanded: HashSet<String>,
    /// Activity disclosure bodies' open/close tracks and heights, by key (`items::activity`).
    expansions: RefCell<HashMap<String, Expansion>>,
    pending_question: Option<String>,
    scroll: ScrollHandle,
    /// The turns as last laid out, to stand in for the ones far off screen.
    laid_out: Rc<RefCell<LaidOut>>,
    /// Focused while the transcript holds the text selection: `Copy` then copies it.
    focus: Option<gpui::FocusHandle>,
    carets: Carets,
    /// What was focused when the current press began (the inline message editor keeps a
    /// press that focuses it).
    press_focus: Option<gpui::FocusHandle>,
    find: Option<FindState>,
    /// `thread/turns/list` cursor of the turns before `turns`; `None` once all are loaded.
    older_cursor: Option<String>,
    loading_older: bool,
    voice: Option<VoiceCard>,
    /// The turn that stays put when older turns are prepended, and its top in the viewport.
    older_anchor: Rc<RefCell<Option<(String, Pixels)>>>,
    /// The link menu (`menu.rs`): `subject` is the right-clicked link.
    menu: Option<menu::ContextMenu>,
    context_image: Option<crate::image_context::ImageContext>,
}

struct StreamSegment {
    range: std::ops::Range<usize>,
    started_at: Instant,
    alpha: f32,
}

/// Where the last frame laid out each turn, in the scroller's content (top, height), and the
/// window size and side panel state it had: a turn far off screen renders as an empty box of
/// its height, so a long chat lays out and paints only what is near the viewport. The column
/// keeps every turn's box, so the turns on screen land where a full layout puts them.
#[derive(Default)]
struct LaidOut {
    key: Option<(Size<Pixels>, bool)>,
    width: Pixels,
    height: Pixels,
    turns: HashMap<String, (Pixels, Pixels)>,
}

#[derive(PartialEq)]
struct FindMatch {
    item: String,
    range: Range<usize>,
}

struct FindState {
    query: String,
    selection: Range<usize>,
    focus: gpui::FocusHandle,
    matches: Rc<Vec<FindMatch>>,
    active: usize,
    total: usize,
    dirty: bool,
    target: Rc<RefCell<Option<(gpui::TextLayout, usize)>>>,
    scroll_pending: Rc<Cell<bool>>,
}

#[derive(Clone)]
struct FindPaint {
    item: String,
    matches: Rc<Vec<FindMatch>>,
    active: usize,
    target: Rc<RefCell<Option<(gpui::TextLayout, usize)>>>,
}

impl FindPaint {
    fn text(&self, text: &str, offset: usize) -> gpui::StyledText {
        let mut active = None;
        let highlights = self
            .matches
            .iter()
            .enumerate()
            .filter_map(|(index, found)| {
                if found.item != self.item {
                    return None;
                }
                let start = found.range.start.max(offset);
                let end = found.range.end.min(offset + text.len());
                if start >= end {
                    return None;
                }
                if index == self.active && found.range.start >= offset {
                    active = Some(start - offset);
                }
                Some((
                    start - offset..end - offset,
                    gpui::HighlightStyle {
                        background_color: Some(
                            rgb(if index == self.active {
                                0xfb6a22
                            } else {
                                0xffd240
                            })
                            .into(),
                        ),
                        color: Some(white()),
                        ..Default::default()
                    },
                ))
            })
            .collect::<Vec<_>>();
        let text = gpui::StyledText::new(text.to_owned()).with_highlights(highlights);
        if let Some(index) = active {
            *self.target.borrow_mut() = Some((text.layout().clone(), index));
        }
        text
    }
}

pub(crate) fn find_ranges(text: &str, query: &str, limit: usize) -> (Vec<Range<usize>>, usize) {
    if query.is_empty() {
        return (Vec::new(), 0);
    }
    let mut folded = String::new();
    let mut offsets = Vec::new();
    for (index, c) in text.char_indices() {
        for lower in c.to_lowercase() {
            for _ in 0..lower.len_utf8() {
                offsets.push((index, index + c.len_utf8()));
            }
            folded.push(lower);
        }
    }
    let mut ranges = Vec::new();
    let mut total = 0;
    for (start, matched) in folded.match_indices(query) {
        total += 1;
        if ranges.len() < limit {
            ranges.push(offsets[start].0..offsets[start + matched.len() - 1].1);
        }
    }
    (ranges, total)
}

impl ThreadView {
    pub fn set_git_repository(
        &mut self,
        repository: Option<Result<crate::dialog::CommitRepository, String>>,
        cx: &mut Context<Self>,
    ) {
        self.git_repository = repository;
        cx.notify();
    }

    pub fn set_projectless(&mut self, projectless: bool, cx: &mut Context<Self>) {
        self.projectless = projectless;
        cx.notify();
    }

    /// The main surface's rounded corners the view draws (`clip_right`, `clip_top_left`).
    pub fn set_clips(&mut self, right: bool, top_left: bool, cx: &mut Context<Self>) {
        if (self.clip_right, self.clip_top_left) != (right, top_left) {
            self.clip_right = right;
            self.clip_top_left = top_left;
            cx.notify();
        }
    }

    pub fn set_git_phase(&mut self, phase: Option<&'static str>, cx: &mut Context<Self>) {
        self.git_phase = phase;
        cx.notify();
    }

    pub fn set_pull_request(&mut self, pull_request: Option<Value>, cx: &mut Context<Self>) {
        self.pull_request = pull_request;
        cx.notify();
    }

    pub fn set_gitlab(&mut self, gitlab: bool, cx: &mut Context<Self>) {
        self.gitlab = gitlab;
        cx.notify();
    }

    fn create_request_label(&self) -> &'static str {
        if self.gitlab {
            "Create merge request"
        } else {
            "Create pull request"
        }
    }

    pub fn set_worktree_missing(&mut self, missing: bool, cx: &mut Context<Self>) {
        self.worktree_missing = missing;
        cx.notify();
    }

    pub fn set_worktree_status(&mut self, status: Option<&'static str>, cx: &mut Context<Self>) {
        self.worktree_status = status;
        cx.notify();
    }

    pub fn pull_request(&self) -> Option<&Value> {
        self.pull_request.as_ref()
    }

    pub fn git_branch(&self) -> Option<&str> {
        self.git_repository
            .as_ref()?
            .as_ref()
            .ok()?
            .branch
            .as_deref()
    }

    pub fn git_action_rows(&self) -> [(&'static str, Option<&'static str>); 13] {
        let (commit, push) = match &self.git_repository {
            None => (Some("Loading diff…"), Some("Loading push status…")),
            Some(Err(_)) => (
                Some("Commit is unavailable right now"),
                Some("Push is unavailable right now"),
            ),
            Some(Ok(repo)) => (
                (repo.all.files == 0).then_some("No changes to commit"),
                if repo.branch.is_none() {
                    Some("Branch information unavailable")
                } else {
                    (repo.ahead == 0).then_some("No new commits to push")
                },
            ),
        };
        let (create, switch) = match &self.git_repository {
            Some(Ok(repo)) => (
                (repo.branch.is_some() || !repo.has_commits)
                    .then_some("Create branch requires a detached HEAD"),
                None,
            ),
            _ => (
                Some("Branch information unavailable"),
                Some("Branch information unavailable"),
            ),
        };
        [
            ("Commit", self.git_phase.or(commit)),
            ("Push", self.git_phase.or(push)),
            ("Create branch", self.git_phase.or(create)),
            ("Switch branch", self.git_phase.or(switch)),
            (self.create_request_label(), self.git_phase.or(switch)),
            (
                "View PR",
                self.pull_request.is_none().then_some("No pull request"),
            ),
            (
                "Copy link",
                self.pull_request.is_none().then_some("No pull request"),
            ),
            (
                "Add to chat",
                self.pull_request.is_none().then_some("No pull request"),
            ),
            ("Compare branch", self.git_phase),
            (
                "Repair",
                self.pull_request.is_none().then_some("No pull request"),
            ),
            ("Move to worktree", self.git_phase),
            ("Hand off", self.git_phase),
            (
                "Open in GitHub",
                self.pull_request.is_none().then_some("No pull request"),
            ),
        ]
        .map(|(label, reason)| (label, self.git_phase.or(reason)))
    }

    pub fn git_command_available(&self) -> bool {
        self.git_action_rows()
            .iter()
            .take(2)
            .any(|(_, reason)| reason.is_none())
    }

    pub fn git_actions_open(&self) -> bool {
        self.git_actions.is_some()
    }

    pub fn close_summary(&mut self, cx: &mut Context<Self>) {
        self.summary_open = false;
        self.git_actions = None;
        cx.notify();
    }

    fn close_git_actions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.git_actions = None;
        if let Some(trigger) = &self.git_trigger {
            trigger.focus(window, cx);
        }
        cx.notify();
    }

    fn open_git_actions(&mut self, keyboard: bool, window: &mut Window, cx: &mut Context<Self>) {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let active = keyboard
            .then(|| {
                self.git_action_rows()
                    .iter()
                    .position(|(_, reason)| reason.is_none())
            })
            .flatten();
        self.git_actions = Some((focus, active));
        cx.emit(GitAction::Refresh);
        cx.notify();
    }

    fn select_git_action(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .git_action_rows()
            .get(index)
            .is_none_or(|(_, reason)| reason.is_some())
        {
            return;
        }
        self.close_git_actions(window, cx);
        cx.emit(match index {
            2 => GitAction::CreateBranch,
            3 => GitAction::SwitchBranch,
            4 => GitAction::CreatePr,
            5 => GitAction::ViewPr,
            6 => GitAction::CopyPr,
            7 => GitAction::AddPrToChat,
            8 => GitAction::CompareBranch,
            9 => GitAction::RepairPr,
            10 => GitAction::MoveToWorktree,
            11 => GitAction::HandOff,
            12 => GitAction::OpenPrInBrowser,
            _ => GitAction::OpenForm,
        });
    }

    pub(super) fn git_control(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let trigger = self
            .git_trigger
            .get_or_insert_with(|| cx.focus_handle())
            .clone();
        let t = cx.theme();
        let hovered_text = t.text;
        tooltip(
            div()
                .id("git-actions")
                .group("git-actions-trigger")
                .relative()
                .size(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(10.))
                .role(gpui::Role::Button)
                .aria_label("Git actions")
                .aria_expanded(self.git_actions.is_some())
                .track_focus(&trigger)
                .opacity(if self.git_actions.is_some() { 1. } else { 0. })
                .group_hover("summary-changes", |style| style.opacity(1.))
                .focus(|style| style.opacity(1.))
                .tab_index(0)
                .focus_visible(|style| {
                    style.shadow(vec![gpui::BoxShadow {
                        color: rgb(0x3a83f7).into(),
                        offset: gpui::point(px(0.), px(0.)),
                        blur_radius: px(0.),
                        spread_radius: px(2.),
                        inset: true,
                    }])
                })
                .cursor_pointer()
                .child(
                    icon(
                        if self.git_phase.is_some() {
                            "sidebar-cmd-spinner"
                        } else {
                            "settings-git"
                        },
                        16.,
                        t.text_tertiary,
                    )
                    .group_hover("git-actions-trigger", move |style| {
                        style.text_color(hovered_text)
                    }),
                )
                .on_click(cx.listener(|view, _, window, cx| {
                    cx.stop_propagation();
                    if view.git_actions.is_some() {
                        view.close_git_actions(window, cx);
                    } else {
                        view.open_git_actions(false, window, cx);
                    }
                }))
                .on_key_down(cx.listener(|view, event: &gpui::KeyDownEvent, window, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space" | "down") {
                        view.open_git_actions(true, window, cx);
                        cx.stop_propagation();
                    }
                })),
            "Git actions",
            None,
            Side::Bottom,
        )
    }

    pub(super) fn git_popup(&self, _window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let (_, active) = self.git_actions.as_ref().unwrap();
        let menu_width = 220.;
        let content = crate::composer::popover(t, menu_width, |mut menu| {
            if let Some(phase) = self.git_phase {
                return menu.child(
                    text(phase, 13., 18.5714, 430., t.text.opacity(0.4))
                        .px(px(8.))
                        .py(px(5.))
                        .id("git-workflow-phase")
                        .role(gpui::Role::MenuItem)
                        .aria_label(phase)
                        .aria_disabled(true),
                );
            }
            for (index, (label, reason)) in self.git_action_rows().into_iter().enumerate() {
                let row = div()
                    .id(("git-action", index))
                    .h(px(28.5625))
                    .px(px(8.))
                    .rounded(px(15.))
                    .flex()
                    .items_center()
                    .role(gpui::Role::MenuItem)
                    .aria_label(label)
                    .aria_disabled(reason.is_some())
                    .when(*active == Some(index) && reason.is_none(), |d| {
                        d.bg(t.menu_item_hover)
                    })
                    .child(text(
                        label,
                        13.,
                        18.5714,
                        430.,
                        if reason.is_some() {
                            t.text.opacity(0.4)
                        } else {
                            t.text
                        },
                    ))
                    .when(reason.is_none(), |d| {
                        d.on_hover(cx.listener(move |view, hovered: &bool, _, cx| {
                            if *hovered && let Some((_, active)) = &mut view.git_actions {
                                *active = Some(index);
                                cx.notify();
                            }
                        }))
                    })
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.select_git_action(index, window, cx);
                    }));
                menu = if let Some(reason) = reason {
                    menu.child(tooltip(row, reason, None, Side::Bottom))
                } else {
                    menu.child(row)
                };
            }
            menu
        });
        let menu = div()
            .id("git-actions-menu")
            .role(gpui::Role::Menu)
            .aria_label("Git actions")
            .occlude()
            .track_focus(&self.git_actions.as_ref().unwrap().0)
            .on_mouse_down_out(cx.listener(|view, _, window, cx| {
                view.close_git_actions(window, cx);
            }))
            .on_key_down(cx.listener(|view, event: &gpui::KeyDownEvent, window, cx| {
                let key = event.keystroke.key.as_str();
                match key {
                    "escape" => view.close_git_actions(window, cx),
                    "enter" | "space" => {
                        if let Some(index) =
                            view.git_actions.as_ref().and_then(|(_, active)| *active)
                        {
                            view.select_git_action(index, window, cx);
                        }
                    }
                    "up" | "down" | "home" | "end" => {
                        let forward = matches!(key, "down" | "home");
                        let rows = view.git_action_rows();
                        if let Some((_, active)) = &mut view.git_actions {
                            let start = if matches!(key, "home" | "end") {
                                None
                            } else {
                                *active
                            };
                            for offset in 1..=rows.len() {
                                let next = if forward {
                                    (start.unwrap_or(rows.len() - 1) + offset) % rows.len()
                                } else {
                                    (start.unwrap_or(0) + rows.len() - offset) % rows.len()
                                };
                                if rows[next].1.is_none() {
                                    *active = Some(next);
                                    break;
                                }
                            }
                        }
                        cx.notify();
                    }
                    "tab" => {}
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(content);
        deferred(
            div().absolute().top(px(9.)).right(px(317.)).child(
                anchored()
                    .anchor(Anchor::TopRight)
                    .snap_to_window_with_margin(Edges::all(px(6.)))
                    .child(menu),
            ),
        )
        .with_priority(3)
    }

    /// `composer` is docked under the transcript.
    pub fn new(mut thread: Thread, clock: Clock, composer: AnyView) -> Self {
        for item in thread.turns.iter_mut().flat_map(|turn| &mut turn.items) {
            cache_automation_result(item);
        }
        Self {
            title: opened_title(&thread),
            chat_actions: None,
            chat_actions_trigger: None,
            chat_actions_hovered: false,
            git_repository: None,
            git_phase: None,
            gitlab: false,
            pull_request: None,
            worktree_missing: false,
            worktree_status: None,
            git_actions: None,
            turn_menu: None,
            turn_menu_trigger_hovered: false,
            git_trigger: None,
            terminal_item: None,
            terminals_stopping: false,
            thread_id: thread.id,
            #[cfg(target_os = "macos")]
            widget_bridge: None,
            #[cfg(target_os = "macos")]
            widgets: RefCell::default(),
            #[cfg(target_os = "macos")]
            widget_tabs: false,
            #[cfg(target_os = "macos")]
            widget_catalog: RefCell::default(),
            #[cfg(target_os = "macos")]
            widgets_covered: Rc::default(),
            branch: None,
            environment_connected: None,
            environment_actions: Vec::new(),
            run_menu: false,
            cwd: thread.cwd,
            summary_open: false,
            projectless: false,
            clip_right: false,
            clip_top_left: false,
            docked_below: false,
            footer_rise: 0.,
            patches: ("", &[]),
            turns: thread.turns,
            reverted_turns: HashSet::new(),
            patch_pending: false,
            render_errors: RefCell::default(),
            stream_errors: HashMap::new(),
            notices: HashMap::new(),
            safety_buffering: HashSet::new(),
            strict_review: HashSet::new(),
            usage_limit_notice: UsageLimitNotice::RetryLater,
            clock,
            composer,
            embedded: false,
            forked_from: thread.forked_from_id,
            _tick: None,
            running_since: HashMap::new(),
            live_turn: None,
            answer_secs: HashMap::new(),
            reasoning_since: HashMap::new(),
            reasoning_secs: HashMap::new(),
            stream_fades: HashMap::new(),
            context_usage: None,
            compacting: HashMap::new(),
            manual_compactions: 0,
            manual_compacted: HashSet::new(),
            todo_plans: HashMap::new(),
            hook_runs: HashMap::new(),
            completed_goal: None,
            patch_output: HashMap::new(),
            turn_focus: RefCell::default(),
            mcp_images: RefCell::default(),
            previous_scroll:px(0.),
            memory_sample:None,
            expanded: HashSet::new(),
            expansions: RefCell::default(),
            pending_question: None,
            scroll: ScrollHandle::new(),
            laid_out: Rc::default(),
            focus: None,
            carets: Carets::default(),
            press_focus: None,
            find: None,
            older_cursor: thread.older_cursor,
            loading_older: false,
            voice: None,
            older_anchor: Rc::default(),
            menu: None,
            context_image: None,
        }
    }

    pub fn bind_widget_connection(self, bridge: Arc<bridge::Bridge>) -> Self {
        #[cfg(target_os = "macos")]
        {
            let mut view = self;
            view.widget_bridge = Some(bridge);
            view
        }
        #[cfg(not(target_os = "macos"))]
        {
            drop(bridge);
            self
        }
    }

    #[cfg(target_os = "macos")]
    pub fn enable_widget_tabs(&mut self) {
        self.widget_tabs = true;
    }

    #[cfg(target_os = "macos")]
    fn widget(&self, key: gpui::EntityId) -> Option<std::cell::Ref<'_, ThreadWidget>> {
        std::cell::Ref::filter_map(self.widgets.borrow(), |widgets| {
            widgets
                .values()
                .find(|widget| widget.view.entity_id() == key)
        })
        .ok()
    }

    #[cfg(target_os = "macos")]
    pub fn mcp_app_title(&self, key: gpui::EntityId) -> Option<SharedString> {
        self.widget(key).map(|widget| widget.title.clone())
    }

    #[cfg(target_os = "macos")]
    pub fn mcp_app_view(&self, key: gpui::EntityId) -> Option<AnyView> {
        self.widget(key).map(|widget| widget.view.clone().into())
    }

    #[cfg(target_os = "macos")]
    pub fn set_widget_in_panel(
        &mut self,
        key: gpui::EntityId,
        in_panel: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(widget) = self.widget(key)
            && widget.in_panel.replace(in_panel) != in_panel
        {
            widget.view.read(cx).hide();
            cx.notify();
        }
    }

    #[cfg(target_os = "macos")]
    pub fn hide_widgets(&self, cx: &App) {
        for widget in self.widgets.borrow().values() {
            widget.view.read(cx).hide();
        }
    }

    #[cfg(target_os = "macos")]
    pub fn cover_widgets(&self, covered: bool) {
        self.widgets_covered.set(covered);
    }

    fn mcp_widgets(
        &self,
        items: &[ThreadItem],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let cards = div().flex().flex_col();
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (items, window, cx);
            cards
        }
        #[cfg(target_os = "macos")]
        {
            let Some(bridge) = &self.widget_bridge else {
                return cards;
            };
            let mut widgets = self.widgets.borrow_mut();
            cards.children(items.iter().filter_map(|item| {
                let ThreadItem::McpToolCall {
                    id,
                    server,
                    tool,
                    status,
                    arguments,
                    result: Some(result),
                    error: None,
                    metadata,
                    ..
                } = item
                else {
                    return None;
                };
                if status != "completed" || result["isError"] == true {
                    return None;
                }
                if let Some(widget) = widgets.get(id) {
                    return (!widget.in_panel.get()).then(|| self.widget_card(widget, window, cx));
                }
                let catalog = self.widget_catalog.borrow();
                let context = metadata.get("appContext");
                let uri = context
                    .and_then(|value| value["resourceUri"].as_str())
                    .or_else(|| match &*catalog {
                        WidgetCatalog::Ready(templates) => {
                            templates.get(server)?.get(tool).map(String::as_str)
                        }
                        _ => None,
                    })
                    .or_else(|| widget_template(&result["_meta"]))
                    .or_else(|| metadata.get("mcpAppResourceUri").and_then(Value::as_str));
                let Some(uri) = uri else {
                    let request = matches!(*catalog, WidgetCatalog::Unread);
                    drop(catalog);
                    if request {
                        let bridge = bridge.clone();
                        let thread = self.thread_id.clone();
                        *self.widget_catalog.borrow_mut() = WidgetCatalog::Loading;
                        cx.spawn(async move |view, cx| {
                            let templates = widget_catalog(&bridge, &thread).await;
                            let _ = view.update(cx, |view, cx| {
                                *view.widget_catalog.get_mut() = WidgetCatalog::Ready(templates);
                                cx.notify();
                            });
                        })
                        .detach();
                    }
                    return None;
                };
                let parsed = url::Url::parse(uri).ok()?;
                if parsed.scheme() != "ui" || parsed.host().is_none() {
                    return None;
                }
                let widget = widgets.entry(id.clone()).or_insert_with(|| {
                    let thread = self.thread_id.clone();
                    let bridge = bridge.clone();
                    let host = Arc::new(bridge::widget::WidgetHost::new(
                        bridge.clone(),
                        server,
                        &thread,
                    ));
                    let origin = (server == "codex_apps" && context.is_some()).then(|| id.clone());
                    let request = serde_json::json!({
                        "threadId": thread,
                        "server": server,
                        "uri": uri,
                        "connectorId": context.and_then(|value| value.get("connectorId")),
                        "originCallId": origin,
                    });
                    let uri = uri.to_owned();
                    let view = cx.new(|cx| {
                        crate::browser::McpWidget::new(
                            host,
                            arguments,
                            result,
                            self.widgets_covered.clone(),
                            cx,
                            async move {
                                let reply: Value = bridge
                                    .request("mcpServer/resource/read", request)
                                    .await
                                    .ok()?;
                                widget_html(&reply, &uri, origin.as_deref())
                            },
                        )
                    });
                    let title = [
                        context.and_then(|value| value["title"].as_str()),
                        result["_meta"]["openai/widgetTitle"].as_str(),
                    ]
                    .into_iter()
                    .flatten()
                    .map(str::trim)
                    .find(|title| !title.is_empty())
                    .unwrap_or(server)
                    .into();
                    ThreadWidget {
                        view,
                        title,
                        in_panel: Cell::default(),
                    }
                });
                Some(self.widget_card(widget, window, cx))
            }))
        }
    }

    #[cfg(target_os = "macos")]
    fn widget_card(
        &self,
        widget: &ThreadWidget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let key = widget.view.entity_id();
        div()
            .flex()
            .flex_col()
            .when(self.widget_tabs, |card| {
                card.child(
                    recovery::retry_button(("open-mcp-app", key), "Open in side panel", window, cx)
                        .self_start()
                        .mt(px(16.))
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(OpenMcpApp(key)))),
                )
            })
            .child(widget.view.clone())
    }

    pub fn embedded(thread: Thread, clock: Clock, cx: &mut Context<Self>) -> Self {
        let empty = cx.new(|_| crate::EmptyMain).into();
        let mut view = Self::new(thread, clock, empty);
        view.embedded = true;
        view
    }

    pub fn set_embedded_turns(&mut self, turns: Vec<Turn>, cx: &mut Context<Self>) {
        self.turns = turns;
        cx.notify();
    }

    pub fn id(&self) -> &str {
        &self.thread_id
    }

    pub fn set_voice(&mut self, voice: Option<VoiceCard>, cx: &mut Context<Self>) {
        self.voice = voice;
        cx.notify();
    }

    fn voice_card(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let voice = self.voice.as_ref()?;
        let t = cx.theme().clone();
        let button = recovery::retry_button(
            "end-voice",
            if voice.live {
                "End voice chat"
            } else {
                "Dismiss"
            },
            window,
            cx,
        )
        .on_click(cx.listener(|_, _, _, cx| cx.emit(EndVoice)));
        let lines = voice.lines.iter().map(|line| match line {
            VoiceLine::Speech { user, text: line } => {
                let who = if *user { "You" } else { "Codex" };
                text(format!("{who}: {line}"), 14., 21., 400., t.text)
            }
            VoiceLine::Task { title, body } => div()
                .flex()
                .flex_col()
                .child(text(title.clone(), 13., 18., 500., t.text_secondary))
                .child(text(body.clone(), 14., 21., 400., t.text).whitespace_normal()),
        });
        Some(
            div()
                .mx_auto()
                .w_full()
                .max_w(CONTENT_MAX_WIDTH)
                .px(px(16.))
                .pb(px(12.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .p(px(12.))
                        .rounded(Theme::RADIUS_XL_BASE)
                        .border_1()
                        .border_color(t.border)
                        .bg(t.surface_secondary)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(text(voice.status.clone(), 14., 21., 500., t.text_secondary))
                                .child(button),
                        )
                        .children(lines),
                ),
        )
    }

    pub fn has_turn(&self, id: &str) -> bool {
        self.turns.iter().any(|turn| turn.id == id)
    }

    /// The cursor to fetch the next older page with, once; `None` while one is in flight.
    pub fn begin_older(&mut self, cx: &mut Context<Self>) -> Option<String> {
        if self.loading_older {
            return None;
        }
        let cursor = self.older_cursor.clone()?;
        self.loading_older = true;
        cx.notify();
        Some(cursor)
    }

    /// Adds a fetched older page above the loaded turns without moving what is on screen.
    pub fn prepend_turns(
        &mut self,
        mut turns: Vec<Turn>,
        cursor: Option<String>,
        cx: &mut Context<Self>,
    ) {
        for item in turns.iter_mut().flat_map(|turn| &mut turn.items) {
            cache_automation_result(item);
        }
        if let Some(first) = self.turns.first() {
            let top = self
                .laid_out
                .borrow()
                .turns
                .get(&first.id)
                .map(|&(top, _)| top);
            *self.older_anchor.borrow_mut() =
                top.map(|top| (first.id.clone(), top + self.scroll.offset().y));
        }
        turns.append(&mut self.turns);
        self.turns = turns;
        self.older_cursor = cursor;
        self.previous_scroll=px(0.);
        self.loading_older = false;
        if let Some(find) = &mut self.find {
            find.dirty = true;
        }
        cx.notify();
    }

    /// Replace just the transcript after another desktop client has finished.
    /// The existing editor, attachments, panel state and draft stay in place.
    pub fn refresh_saved_page(&mut self, mut turns: Vec<Turn>, cursor: Option<String>, cx: &mut Context<Self>) -> bool {
        if self.loading_older || self.turns.iter().chain(turns.iter()).any(|t| t.status == TurnStatus::InProgress) {
            return false;
        }
        for item in turns.iter_mut().flat_map(|turn| &mut turn.items) {
            cache_automation_result(item);
        }
        self.turns = turns;
        self.older_cursor = cursor;
        self.stream_fades.clear();
        self.stream_errors.clear();
        self.terminal_item = None;
        if let Some(find) = &mut self.find {
            find.dirty = true;
        }
        cx.notify();
        true
    }

    pub fn older_failed(&mut self, cx: &mut Context<Self>) {
        self.loading_older = false;
        cx.notify();
    }

    /// The thread's working directory, as the server reports it.
    pub fn cwd(&self) -> &str {
        &self.cwd
    }

    pub fn turns(&self) -> &[Turn] {
        &self.turns
    }

    pub fn begin_patch(&mut self, turn: &str, cx: &mut Context<Self>) -> Option<bool> {
        if self.patch_pending {
            return None;
        }
        self.patch_pending = true;
        cx.notify();
        Some(!self.reverted_turns.contains(turn))
    }

    pub fn finish_patch(
        &mut self,
        turn: &str,
        revert: bool,
        success: bool,
        cx: &mut Context<Self>,
    ) {
        self.patch_pending = false;
        if success {
            if revert {
                self.reverted_turns.insert(turn.to_owned());
            } else {
                self.reverted_turns.remove(turn);
            }
        }
        cx.notify();
    }

    pub fn is_running(&self) -> bool {
        self.turns
            .iter()
            .any(|turn| turn.status == TurnStatus::InProgress)
    }

    /// Projects the visible question's turn from the root request queue.
    pub fn set_pending_question(&mut self, turn_id: Option<String>, cx: &mut Context<Self>) {
        if self.pending_question != turn_id {
            self.pending_question = turn_id;
            cx.notify();
        }
    }

    pub fn transcript_focused(&self, window: &Window) -> bool {
        self.focus
            .as_ref()
            .is_some_and(|focus| focus.is_focused(window))
    }

    /// The selected answer text (TH-127), as Chrome's `Selection.toString` joins it.
    pub fn selected_text(&self, window: &Window, cx: &App) -> Option<String> {
        self.carets.range()?;
        Some(self.carets.text(window, cx)).filter(|s| !s.is_empty())
    }

    /// `Copy` (⌘C) with a transcript selection: writes it as plain text (SH-132, TH-128).
    fn copy_selection(&mut self, _: &crate::Copy, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.selected_text(window, cx) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        } else {
            cx.propagate();
        }
    }

    fn speak_selection(
        &mut self,
        _: &crate::StartSpeaking,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(text) = self.selected_text(window, cx) {
            if let Err(error) = crate::native_text::speak(&text, cx) {
                eprintln!("codex-gpui: cannot speak selection: {error:#}");
            }
        } else {
            cx.propagate();
        }
    }

    /// The activity texts of turn `turn_id`, as drawn under its `Worked for` disclosure: each
    /// group's summary, then its rows while the group is open.
    pub fn activity_labels(&self, turn_id: &str, cx: &App) -> Option<Vec<String>> {
        let turn = self.turns.iter().find(|t| t.id == turn_id)?;
        let (work, _) = work(turn);
        Some(
            items::activities(
                work,
                self.hook_runs
                    .get(turn_id)
                    .map(Vec::as_slice)
                    .unwrap_or_default(),
                turn.status == TurnStatus::InProgress,
                self,
                ReasoningVisibility::get(cx),
                cx.background_executor().now(),
            )
            .iter()
            .flat_map(|a| a.labels(&self.expanded))
            .collect(),
        )
    }

    pub fn find_state(&self) -> Option<(&str, usize, usize)> {
        self.find
            .as_ref()
            .map(|find| (find.query.as_str(), find.active, find.total))
    }

    pub fn close_find(&mut self, cx: &mut Context<Self>) {
        self.find = None;
        cx.notify();
    }

    pub fn set_find_query(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_find(window, cx);
        self.replace_find(query, cx);
    }

    pub fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let find = self.find.get_or_insert_with(|| FindState {
            query: String::new(),
            selection: 0..0,
            focus: cx.focus_handle(),
            matches: Rc::default(),
            active: 0,
            total: 0,
            dirty: false,
            target: Rc::default(),
            scroll_pending: Rc::new(Cell::new(false)),
        });
        find.selection = 0..find.query.len();
        window.focus(&find.focus, cx);
        cx.notify();
    }

    pub fn next_find(&mut self, previous: bool, cx: &mut Context<Self>) {
        let Some(find) = &mut self.find else { return };
        let count = find.matches.len();
        if count > 0 {
            find.active = (find.active + if previous { count - 1 } else { 1 }) % count;
            find.scroll_pending.set(true);
            cx.notify();
        }
    }

    fn find_paint(&self, item: &str) -> Option<FindPaint> {
        let find = self.find.as_ref()?;
        (!find.matches.is_empty()).then(|| FindPaint {
            item: item.to_owned(),
            matches: find.matches.clone(),
            active: find.active,
            target: find.target.clone(),
        })
    }

    fn replace_find(&mut self, text: &str, cx: &mut Context<Self>) {
        let Some(find) = &mut self.find else { return };
        find.query.replace_range(find.selection.clone(), text);
        let cursor = find.selection.start + text.len();
        find.selection = cursor..cursor;
        find.dirty = true;
        let query = find.query.trim().to_owned();
        if self.older_cursor.is_some() && !query.is_empty() {
            cx.emit(SearchHistory(query));
        }
        cx.notify();
    }

    fn refresh_find(&mut self) {
        let Some(find) = &mut self.find else { return };
        if !std::mem::take(&mut find.dirty) {
            return;
        }
        let query = find.query.trim().to_lowercase();
        let mut matches = Vec::new();
        find.total = 0;
        for turn in &self.turns {
            for item in &turn.items {
                let (id, text) = match item {
                    ThreadItem::UserMessage { id, content } => (id, user_text(content)),
                    ThreadItem::AgentMessage { id, text, .. } => (id, markdown::plain(text)),
                    _ => continue,
                };
                let (ranges, total) = find_ranges(&text, &query, 250 - matches.len());
                find.total += total;
                matches.extend(ranges.into_iter().map(|range| FindMatch {
                    item: id.clone(),
                    range,
                }));
            }
        }
        if matches != *find.matches {
            find.active = 0;
        }
        find.active = find.active.min(matches.len().saturating_sub(1));
        find.matches = Rc::new(matches);
        find.scroll_pending.set(true);
    }

    fn find_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(find) = &mut self.find else { return };
        if !find.focus.is_focused(window) {
            return;
        }
        let key = &event.keystroke;
        match key.key.as_str() {
            "enter" => self.next_find(key.modifiers.shift, cx),
            "escape" => {
                self.find = None;
                window.blur(cx);
            }
            "backspace" | "delete" => {
                if find.selection.is_empty() {
                    if key.key == "backspace" {
                        find.selection.start = find.query[..find.selection.start]
                            .char_indices()
                            .next_back()
                            .map_or(0, |(i, _)| i);
                    } else if let Some(c) = find.query[find.selection.end..].chars().next() {
                        find.selection.end += c.len_utf8();
                    }
                }
                self.replace_find("", cx);
            }
            "left" | "right" | "home" | "end" => {
                let cursor = match key.key.as_str() {
                    "home" => 0,
                    "end" => find.query.len(),
                    "left" => find.query[..find.selection.start]
                        .char_indices()
                        .next_back()
                        .map_or(0, |(i, _)| i),
                    _ => {
                        find.selection.end
                            + find.query[find.selection.end..]
                                .chars()
                                .next()
                                .map_or(0, char::len_utf8)
                    }
                };
                find.selection = cursor..cursor;
            }
            _ if !key.modifiers.platform && !key.modifiers.control => {
                let Some(text) = &key.key_char else { return };
                self.replace_find(text, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn find_bar(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let find = self.find.as_ref().unwrap();
        let t = cx.theme();
        let input = gpui::StyledText::new(if find.query.is_empty() {
            "Search chat…".to_owned()
        } else {
            find.query.clone()
        })
        .with_highlights(
            (!find.selection.is_empty() && find.focus.is_focused(window)).then(|| {
                (
                    find.selection.clone(),
                    gpui::HighlightStyle {
                        background_color: Some(t.text_selection),
                        ..Default::default()
                    },
                )
            }),
        );
        let input_layout = input.layout().clone();
        let cursor_layout = input_layout.clone();
        let cursor = find.selection.end;
        let caret_visible = find.selection.is_empty() && find.focus.is_focused(window);
        let caret_color = t.text;
        let button = |id, name, label, size| {
            div()
                .id(id)
                .size(px(size))
                .flex()
                .items_center()
                .justify_center()
                .role(gpui::Role::Button)
                .aria_label(label)
                .rounded(px(4.))
                .hover(|s| s.bg(t.ghost_hover))
                .child(icon(name, 16., t.text_tertiary))
        };
        let count = if find.matches.is_empty() {
            "0 results".to_owned()
        } else {
            format!(
                "{} / {}{} results",
                find.active + 1,
                find.total,
                if find.total > find.matches.len() {
                    "+"
                } else {
                    ""
                }
            )
        };
        gpui::deferred(
            div()
                .id("thread-find-bar")
                .absolute()
                .top(px(-36.))
                .right(px(12.))
                .w(px(340.))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .rounded(px(20.))
                .border(px(0.5))
                .border_color(t.border)
                .bg(t.surface_secondary)
                .flex()
                .flex_col()
                .font_family(SANS)
                .child(
                    div()
                        .h(px(44.))
                        .flex()
                        .items_center()
                        .pl(px(16.))
                        .pr(px(14.))
                        .gap(px(8.))
                        .child(icon("search", 16., t.text))
                        .child(
                            div()
                                .id("thread-find-input")
                                .relative()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .cursor_text()
                                .track_focus(&find.focus)
                                .role(gpui::Role::TextInput)
                                .aria_label("Find in chat")
                                .aria_placeholder("Search chat…")
                                .aria_value(find.query.clone())
                                .aria_active_descendant()
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(
                                        move |this, event: &gpui::MouseDownEvent, window, cx| {
                                            let find = this.find.as_mut().unwrap();
                                            let cursor = input_layout
                                                .index_for_position(event.position)
                                                .unwrap_or_else(|index| index)
                                                .min(find.query.len());
                                            find.selection = if event.click_count == 3 {
                                                0..find.query.len()
                                            } else {
                                                cursor..cursor
                                            };
                                            window.focus(&find.focus, cx);
                                            cx.stop_propagation();
                                            cx.notify();
                                        },
                                    ),
                                )
                                .on_key_down(cx.listener(Self::find_key))
                                .on_action(cx.listener(|this, _: &crate::SelectAll, _, cx| {
                                    let find = this.find.as_mut().unwrap();
                                    find.selection = 0..find.query.len();
                                    cx.stop_propagation();
                                    cx.notify();
                                }))
                                .on_action(cx.listener(|this, _: &crate::Paste, _, cx| {
                                    if let Some(text) =
                                        cx.read_from_clipboard().and_then(|item| item.text())
                                    {
                                        this.replace_find(&text.replace(['\n', '\r'], ""), cx);
                                    }
                                    cx.stop_propagation();
                                }))
                                .child(
                                    div()
                                        .text_size(px(14.))
                                        .line_height(px(24.))
                                        .font_weight(FontWeight(400.))
                                        .whitespace_nowrap()
                                        .text_color(if find.query.is_empty() {
                                            t.text_tertiary
                                        } else {
                                            t.text
                                        })
                                        .child(input),
                                )
                                .child(
                                    gpui::canvas(
                                        |_, _, _| (),
                                        move |_, (), window, _| {
                                            if caret_visible
                                                && let Some(position) =
                                                    cursor_layout.position_for_index(cursor)
                                            {
                                                window.paint_quad(gpui::fill(
                                                    Bounds::new(
                                                        position + gpui::point(px(0.), px(3.)),
                                                        gpui::size(px(1.), px(18.)),
                                                    ),
                                                    caret_color,
                                                ));
                                            }
                                        },
                                    )
                                    .absolute()
                                    .inset_0(),
                                ),
                        )
                        .when(!self.clip_right, |d| {
                            d.child(crate::screens::diff::panel::find_scope_buttons(
                                &find.query,
                                false,
                                t,
                            ))
                        })
                        .child(
                            button("thread-find-close", "close", "Close find", 24.).on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.find = None;
                                    window.blur(cx);
                                    cx.notify();
                                }),
                            ),
                        ),
                )
                .when(!find.query.trim().is_empty(), |d| {
                    d.child(
                        div()
                            .h(px(36.))
                            .flex()
                            .items_center()
                            .px(px(16.))
                            .gap(px(12.))
                            .border_t_1()
                            .border_color(t.border)
                            .child(
                                button(
                                    "thread-find-previous",
                                    "composer-arrow-up",
                                    "Previous result",
                                    16.,
                                )
                                .when(find.matches.is_empty(), |d| {
                                    d.opacity(0.4).aria_description("No results")
                                })
                                .on_click(cx.listener(|this, _, _, cx| this.next_find(true, cx))),
                            )
                            .child(
                                button("thread-find-next", "diff-chevron-down", "Next result", 16.)
                                    .when(find.matches.is_empty(), |d| {
                                        d.opacity(0.4).aria_description("No results")
                                    })
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.next_find(false, cx)),
                                    ),
                            )
                            .child(div().flex_1())
                            .child(text(count, 14., 20., 400., t.text_tertiary)),
                    )
                }),
        )
        .with_priority(3)
    }
    /// Only the last user message is editable, and only when its later turns have stopped.
    /// Content the app cannot resend (`UserInput::Other`: audio, ...) stays read-only.
    pub fn can_edit(&self, turn_id: &str) -> bool {
        if self.embedded {
            return false;
        }
        for turn in self.turns.iter().rev() {
            if turn.status == TurnStatus::InProgress {
                return false;
            }
            for item in &turn.items {
                if let ThreadItem::UserMessage { content, .. } = item {
                    return turn.id == turn_id
                        && content
                            .iter()
                            .all(|input| !matches!(input, UserInput::Other));
                }
            }
        }
        false
    }

    pub fn background_terminal_items(&self) -> impl Iterator<Item = &ThreadItem> {
        self.turns
            .iter()
            .filter(|turn| turn.status != TurnStatus::InProgress)
            .flat_map(|turn| &turn.items)
            .filter(|item| matches!(item, ThreadItem::CommandExecution { status, .. } if status == "inProgress"))
    }

    pub fn background_terminals(&self) -> Vec<(String, &str)> {
        self.background_terminal_items()
            .filter_map(|item| match item {
                ThreadItem::CommandExecution {
                    command,
                    command_actions,
                    aggregated_output,
                    ..
                } => Some((
                    shell_command(command, command_actions).to_owned(),
                    aggregated_output.as_deref().unwrap_or_default(),
                )),
                _ => None,
            })
            .collect()
    }

    pub fn terminal(&self) -> Option<(&str, &str, &str)> {
        let item = match &self.terminal_item {
            Some(id) => self
                .turns
                .iter()
                .flat_map(|turn| &turn.items)
                .find(|item| item_id(item) == Some(id)),
            None => self.background_terminal_items().next(),
        }?;
        match item {
            ThreadItem::CommandExecution {
                id,
                command,
                command_actions,
                aggregated_output,
                ..
            } => Some((
                id,
                shell_command(command, command_actions),
                aggregated_output.as_deref().unwrap_or_default(),
            )),
            _ => None,
        }
    }

    pub fn select_terminal(&mut self, id: Option<&str>, cx: &mut Context<Self>) {
        self.terminal_item = id
            .map(str::to_owned)
            .or_else(|| self.terminal().map(|(id, ..)| id.to_owned()));
        cx.notify();
    }

    /// `Toggle summary` panel: project changes and background processes.
    fn summary(&mut self, window: &mut Window, t: &Theme, cx: &mut Context<Self>) -> Div {
        let project = self.cwd.rsplit('/').next().unwrap_or(&self.cwd).to_owned();
        let header = |label: String| summary_header(label.into(), t);
        // `trailing`: the row's hover-only actions keep their space. A label that overflows its
        // viewport gets the marquee's mask (`_overflowingViewport`: 0.571429em left fade over
        // the track's padding, 1.14286em right fade), a masked box in its own layer.
        let row = |name: &'static str, label: String, trailing: f32, ix: usize, window: &Window| {
            let clip = 260. - 30. - trailing;
            let overflows = f32::from(width(window, &label, 13., 430., None)) > clip;
            let pad = 13. * 0.571429;
            div()
                .id((name, ix))
                .h(px(28.))
                .px(px(20.))
                .py(px(4.))
                .child(
                    div()
                        .h(px(20.))
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(div().mr(px(8.)).child(icon(name, 18., t.text)))
                        .child(
                            div()
                                .relative()
                                .ml(px(-pad))
                                .w(px(clip + pad))
                                .pl(px(pad))
                                .overflow_hidden()
                                .child(text(label, 13., 18.5714, 430., t.text))
                                .when(overflows, |d| {
                                    d.layer().child(shapes::x_fade(px(pad), px(13. * 1.14286)))
                                }),
                        ),
                )
        };
        let has_changes = self
            .turns
            .iter()
            .flat_map(|t| &t.items)
            .any(|i| matches!(i, ThreadItem::FileChange { .. }))
            || self
                .git_repository
                .as_ref()
                .is_some_and(|status| status.is_ok());
        let git_row_active = self.git_actions.is_some()
            || self
                .git_trigger
                .as_ref()
                .is_some_and(|focus| focus.contains_focused(window, cx));
        let row_hover = t.ghost_hover;
        let git_control = self.git_control(cx);
        let has_terminals = self.background_terminal_items().next().is_some();
        // The original drops the project section (name and `Changes`) in a projectless chat.
        let mut sections: Vec<Div> = (!self.projectless)
            .then(|| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        header(project).child(
                            div()
                                .size(px(24.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icon("thread-summary-actions", 18., t.text_tertiary)),
                        ),
                    )
                    .when(has_changes, |d| {
                        d.child(
                            row("thread-summary-changes", "Changes".into(), 32., 0, window)
                                .relative()
                                .group("summary-changes")
                                .mx(px(12.))
                                .px(px(8.))
                                .rounded(Theme::RADIUS_SM)
                                .when(git_row_active, |d| d.bg(row_hover))
                                .hover(move |style| style.bg(row_hover))
                                .child(
                                    div()
                                        .absolute()
                                        .right(px(2.))
                                        .top(px(2.))
                                        .child(git_control),
                                )
                                .on_click(crate::dispatch::<crate::OpenChangesPanel>),
                        )
                    })
            })
            .into_iter()
            .collect();
        // `Outputs` (26.1120: in every chat, after the project section, with its rule).
        // shortcut: produced outputs are not listed yet, so the empty row always shows.
        let button = self.summary_bounds("summary-outputs-add", window, cx);
        let row_bounds = self.summary_bounds("summary-outputs-row", window, cx);
        sections.push(self.summary_section(
            ("Outputs", "Create an output", "Create an output"),
            &CREATE_ITEMS,
            (button, row_bounds),
            t,
            cx,
        ));
        if has_terminals {
            sections.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(header("Background processes".into()))
                    .children(self.background_terminal_items().enumerate().filter_map(
                        |(ix, item)| {
                            let ThreadItem::CommandExecution {
                                id,
                                command,
                                command_actions,
                                ..
                            } = item
                            else {
                                return None;
                            };
                            let id = id.clone();
                            let key_id = id.clone();
                            let focus =
                                crate::focus::handle(("background-process", ix), 0, window, cx);
                            let stop_focus = crate::focus::handle(
                                ("stop-background-terminals", ix),
                                0,
                                window,
                                cx,
                            );
                            let stop = div()
                                .id(("stop-background-terminals", ix))
                                .size(px(24.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .tab_index(0)
                                .aria_label("Stop all background terminals")
                                .opacity(if self.terminals_stopping { 0.4 } else { 0. })
                                .group_hover("background-process", |style| style.opacity(1.))
                                .focus(|style| style.opacity(1.))
                                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation()
                                })
                                .on_click(|_, window, cx| {
                                    window.dispatch_action(
                                        Box::new(crate::screens::terminal::StopBackgroundTerminals),
                                        cx,
                                    );
                                    cx.stop_propagation();
                                })
                                .on_key_down(|event, window, cx| {
                                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                                        window.dispatch_action(
                                            Box::new(
                                                crate::screens::terminal::StopBackgroundTerminals,
                                            ),
                                            cx,
                                        );
                                        cx.stop_propagation();
                                    }
                                })
                                .child(div().size(px(8.8)).rounded(px(1.)).bg(t.text_tertiary));
                            let control = row(
                                "thread-summary-terminal",
                                shell_command(command, command_actions).to_owned(),
                                22.,
                                ix,
                                window,
                            )
                            .relative()
                            .group("background-process")
                            .debug_selector(move || format!("background-process-{ix}"))
                            .tab_index(0)
                            .on_click(move |_, window, cx| {
                                window.dispatch_action(
                                    Box::new(crate::screens::terminal::OpenTerminalItem(
                                        id.clone(),
                                    )),
                                    cx,
                                )
                            })
                            .on_key_down(move |event, window, cx| {
                                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                                    window.dispatch_action(
                                        Box::new(crate::screens::terminal::OpenTerminalItem(
                                            key_id.clone(),
                                        )),
                                        cx,
                                    );
                                    cx.stop_propagation();
                                }
                            })
                            .child(
                                div().absolute().right(px(12.)).top(px(2.)).child(tooltip(
                                    crate::focus::ring(
                                        stop,
                                        &stop_focus,
                                        Theme::RADIUS_SM,
                                        px(0.),
                                        cx,
                                    ),
                                    "Stop all background terminals",
                                    None,
                                    Side::Bottom,
                                )),
                            );
                            Some(crate::focus::ring(
                                control,
                                &focus,
                                Theme::RADIUS_SM,
                                px(0.),
                                cx,
                            ))
                        },
                    )),
            );
        }
        // A project thread's summary has no `Sources` (refs/terminal: read and edited files).
        let sources = crate::screens::sources::sources(&self.turns);
        if self.projectless && !sources.is_empty() {
            let open = |row: gpui::Stateful<Div>| {
                row.mx(px(12.))
                    .px(px(8.))
                    .rounded(Theme::RADIUS_SM)
                    .hover(move |style| style.bg(row_hover))
                    .on_click(crate::dispatch::<crate::OpenSourcesPanel>)
            };
            let summary = sources
                .files
                .iter()
                .map(|(path, _)| {
                    let name = path.rsplit('/').next().unwrap_or(path);
                    ("diff-file-default", name.to_owned())
                })
                .chain(
                    sources
                        .tools
                        .iter()
                        .map(|(server, _)| ("thread-mcp", server.clone())),
                )
                .chain(
                    sources
                        .web
                        .iter()
                        .map(|_| ("cloud-web", "Web search".to_owned())),
                )
                .take(3)
                .enumerate()
                .map(|(ix, (name, label))| open(row(name, label, 16., ix, window)));
            sections.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(header("Sources".into()))
                    .children(summary)
                    .child(open(
                        row("navigation-files", "View all".into(), 16., 3, window)
                            .aria_label("View all sources"),
                    )),
            );
        }
        if let Some((_, plan)) = crate::screens::plan::latest_plan(&self.turns) {
            let title = crate::screens::plan::plan_title(plan);
            sections.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(header("Plan".into()))
                    .child(
                        row("context-file-document", title, 16., 0, window)
                            .mx(px(12.))
                            .px(px(8.))
                            .rounded(Theme::RADIUS_SM)
                            .hover(move |style| style.bg(row_hover))
                            .aria_label("Open plan")
                            .on_click(|event, window, cx| {
                                if event.modifiers().secondary() {
                                    window.dispatch_action(Box::new(OpenPlanSummary), cx);
                                } else {
                                    crate::dispatch::<crate::OpenPlanPanel>(event, window, cx);
                                }
                            }),
                    ),
            );
        }
        if self.projectless && sources.is_empty() {
            let button = self.summary_bounds("summary-sources-add", window, cx);
            sections.push(self.summary_section(
                ("Sources", "Attach files or connect apps", "Add sources"),
                &SOURCE_ITEMS,
                (button.clone(), button),
                t,
                cx,
            ));
        }
        let n = sections.len();
        // A fixed popover: its own composited layer, whose rect (and tile grid) starts at the
        // widest shadow's ink, 1.5 blur = 30 px out.
        let ink = px(30.);
        div()
            .absolute()
            // Anchored under `Toggle summary`, 8 px from the thread's right edge.
            .top(px(8.) - ink)
            .right(px(8.) - ink)
            .p(ink)
            .layer()
            // Floating UI's `translate` is rounded to device pixels (`roundByDPR`).
            .snap_origin()
            .child(
                div()
                    .relative()
                    .w(px(300.))
                    .child(shapes::decoration(shapes::Decoration {
                        radius: Corners::all(Theme::RADIUS_2XL),
                        corner: shapes::Corner::Squircle,
                        fill: Some(t.surface_elevated_secondary),
                        // `--elevation-prominent`
                        shadows: vec![
                            shadow(t.border_strong, 0., 0., 0.5, false),
                            shadow(rgba(0x0000000a).into(), 3., 7.5, 0., false),
                            shadow(rgba(0x0000000d).into(), 0., 20., 0., false),
                        ],
                        ..Default::default()
                    }))
                    .child(crate::rounded_clip(
                        Theme::RADIUS_2XL,
                        shapes::Corner::Squircle,
                        div()
                            .relative()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .py(px(10.))
                            .children(sections.into_iter().enumerate().map(|(i, s)| {
                                s.when(i + 1 < n, |s| {
                                    // Half-px rule under every section but the last.
                                    s.relative().pb(px(8.)).child(
                                        div()
                                            .absolute()
                                            .bottom_0()
                                            .left(px(20.))
                                            .right(px(20.))
                                            .h(px(0.5))
                                            .bg(over(t.border, t.surface_elevated_secondary)),
                                    )
                                })
                            })),
                    )),
            )
    }

    fn summary_bounds(
        &self,
        key: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Entity<Bounds<Pixels>> {
        window.use_keyed_state(
            SharedString::from(format!("{key}-{:?}", cx.entity().entity_id())),
            cx,
            |_, _| Bounds::default(),
        )
    }

    /// A summary section with nothing to list: its title, a `+` that opens `items` under itself
    /// (`align: end`), and a dimmed row (`tone: conversation-summary`, `text-text/40`, hover
    /// `text-default`) that opens them under `anchors.1`.
    fn summary_section(
        &self,
        (title, prompt, label): (&'static str, &'static str, &'static str),
        items: &'static [(&'static str, &'static str, &'static [u8])],
        (button, row): (gpui::Entity<Bounds<Pixels>>, gpui::Entity<Bounds<Pixels>>),
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let measure = |bounds: &gpui::Entity<Bounds<Pixels>>| {
            let bounds = bounds.clone();
            canvas(
                move |rect, _, cx| bounds.update(cx, |stored, _| *stored = rect),
                |_, (), _, _| {},
            )
            .absolute()
            .size_full()
        };
        let open = |anchor: gpui::Entity<Bounds<Pixels>>| {
            cx.listener(move |this, _: &gpui::ClickEvent, window, cx| {
                let items = items
                    .iter()
                    .map(|&(id, label, icon)| menu::Item {
                        icon: Some(icon),
                        ..menu::Item::new(id, label, true)
                    })
                    .collect();
                let anchor = *anchor.read(cx);
                this.menu = Some(menu::ContextMenu::dropdown(
                    items,
                    String::new(),
                    anchor,
                    window,
                    cx,
                ));
                cx.notify();
            })
        };
        let dim = t.text.opacity(0.4);
        let hover_text = t.text;
        let group = SharedString::from(format!("summary-{title}-row"));
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                summary_header(title.into(), t).child(tooltip(
                    div()
                        .id(SharedString::from(format!("summary-{title}-add")))
                        .relative()
                        .child(measure(&button))
                        .size(px(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(10.))
                        .role(gpui::Role::Button)
                        .aria_label(SharedString::from(label))
                        .tab_index(0)
                        .cursor_pointer()
                        .hover(|style| style.bg(t.ghost_hover))
                        .child(icon("automations-plus", 18., dim))
                        .on_click(open(button.clone())),
                    label,
                    None,
                    Side::Bottom,
                )),
            )
            .child(
                div()
                    .id(group.clone())
                    .group(group.clone())
                    .relative()
                    .child(measure(&row))
                    .h(px(28.))
                    .px(px(20.))
                    .py(px(4.))
                    .flex()
                    .items_center()
                    .role(gpui::Role::Button)
                    .aria_label(prompt)
                    .tab_index(0)
                    .cursor_pointer()
                    .child(
                        text(prompt, 13., 18.5714, 430., dim)
                            .group_hover(group, move |style| style.text_color(hover_text)),
                    )
                    .on_click(open(row)),
            )
    }

    /// Folds one app-server notification for this thread into the transcript.
    pub fn apply(&mut self, event: &Event, cx: &mut Context<Self>) {
        let Event::Notification { method, params } = event else {
            return;
        };
        if params["threadId"].as_str() != Some(&self.thread_id) {
            return;
        }
        if let Some(find) = &mut self.find {
            find.dirty = true;
        }
        match method.as_str() {
            "item/fileChange/outputDelta" => {
                let (Some(id), Some(delta)) = (params["itemId"].as_str(), params["delta"].as_str())
                else {
                    return;
                };
                if matches!(self.item_mut(id), Some(ThreadItem::FileChange { .. })) {
                    self.patch_output
                        .entry(id.to_owned())
                        .or_default()
                        .push_str(delta);
                }
            }
            "item/commandExecution/terminalInteraction" => {
                let (Some(id), Some(stdin)) = (params["itemId"].as_str(), params["stdin"].as_str())
                else {
                    return;
                };
                if let Some(ThreadItem::CommandExecution {
                    aggregated_output, ..
                }) = self.item_mut(id)
                {
                    aggregated_output.get_or_insert_default().push_str(stdin);
                }
            }
            "hook/started" | "hook/completed" => {
                let Ok(n) = serde_json::from_value::<HookNotification>(params.clone()) else {
                    return;
                };
                hook_stats::upsert(self.hook_runs.entry(n.turn_id).or_default(), n.run);
            }
            "turn/started" | "turn/completed" => {
                let Ok(mut n) = serde_json::from_value::<TurnNotification>(params.clone()) else {
                    return;
                };
                if let Some(root) = params["turn"]["rootTurnId"].as_str()
                    && root != n.turn.id
                {
                    n.turn.interrupt_id = Some(std::mem::replace(&mut n.turn.id, root.into()));
                }
                if n.turn.status == TurnStatus::InProgress {
                    self.running_since
                        .entry(n.turn.id.clone())
                        .or_insert_with(|| cx.background_executor().now());
                } else {
                    // A turn watched live keeps `Worked for` at its answer's first text (refs/terminal:
                    // 15s, its recorded `durationMs` 17420).
                    self.running_since.remove(&n.turn.id);
                }
                match self.turns.iter_mut().find(|t| t.id == n.turn.id) {
                    Some(turn) => {
                        turn.status = n.turn.status;
                        turn.started_at = n.turn.started_at.or(turn.started_at);
                        turn.completed_at = n.turn.completed_at;
                        turn.duration_ms = n.turn.duration_ms;
                        turn.error = n.turn.error;
                        turn.interrupt_id = n.turn.interrupt_id.or(turn.interrupt_id.take());
                        if turn.items.is_empty() {
                            turn.items = n.turn.items;
                            turn.items.iter_mut().for_each(cache_automation_result);
                        }
                    }
                    None => {
                        n.turn.items.iter_mut().for_each(cache_automation_result);
                        self.live_turn = Some(n.turn.id.clone());
                        self.turns.push(n.turn);
                    }
                }
                if self.is_running() {
                    self.tick(cx);
                }
            }
            "item/fileChange/patchUpdated" => {
                let (Some(turn_id), Some(change_id)) =
                    (params["turnId"].as_str(), params["itemId"].as_str())
                else {
                    return;
                };
                let Ok(changes) =
                    serde_json::from_value::<Vec<FileUpdateChange>>(params["changes"].clone())
                else {
                    return;
                };
                let Some(turn) = self.turns.iter_mut().find(|turn| turn.id == turn_id) else {
                    return;
                };
                match turn
                    .items
                    .iter_mut()
                    .find(|item| item_id(item) == Some(change_id))
                {
                    Some(ThreadItem::FileChange {
                        changes: current, ..
                    }) => *current = changes,
                    Some(_) => return,
                    None => turn.items.push(ThreadItem::FileChange {
                        id: change_id.to_owned(),
                        changes,
                        status: "inProgress".into(),
                    }),
                }
            }
            "item/started" | "item/completed" => {
                let Ok(mut n) = serde_json::from_value::<ItemNotification>(params.clone()) else {
                    return;
                };
                self.track_compaction(method, &n.item, cx.background_executor().now());
                let Some(turn) = self.turns.iter_mut().find(|t| t.id == n.turn_id) else {
                    return;
                };
                // A review's sub-turn forwards its internal prompt; the CLI hides it too.
                if turn.interrupt_id.is_some() && matches!(n.item, ThreadItem::UserMessage { .. }) {
                    return;
                }
                cache_automation_result(&mut n.item);
                let id = item_id(&n.item).map(str::to_owned);
                if let (ThreadItem::Reasoning { id, .. }, now) =
                    (&n.item, cx.background_executor().now())
                {
                    if method == "item/started" {
                        self.reasoning_since.insert(id.clone(), now);
                    } else if let Some(start) = self.reasoning_since.remove(id) {
                        let secs = now.saturating_duration_since(start).as_secs();
                        self.reasoning_secs.insert(id.clone(), secs as i64);
                    }
                }
                if let Some(id) = &id {
                    self.mcp_images.borrow_mut().remove(id);
                }
                match turn
                    .items
                    .iter_mut()
                    .find(|i| id.is_some() && item_id(i) == id.as_deref())
                {
                    Some(item) => {
                        if let (
                            ThreadItem::AgentMessage {
                                id, text: before, ..
                            },
                            ThreadItem::AgentMessage { text: after, .. },
                        ) = (&*item, &n.item)
                            && before != after
                        {
                            self.stream_fades.remove(id);
                        }
                        if let (
                            ThreadItem::CommandExecution {
                                aggregated_output: before,
                                ..
                            },
                            ThreadItem::CommandExecution {
                                aggregated_output: after,
                                ..
                            },
                        ) = (&mut *item, &mut n.item)
                            && after.is_none()
                        {
                            // A completion without a final snapshot must retain streamed output.
                            *after = before.take();
                            if let Some(output) = after {
                                output.finish();
                            }
                        }
                        if let (
                            ThreadItem::McpToolCall {
                                progress: previous,
                                metadata: previous_metadata,
                                ..
                            },
                            ThreadItem::McpToolCall {
                                progress, metadata, ..
                            },
                        ) = (&mut *item, &mut n.item)
                        {
                            if progress.is_empty() {
                                *progress = std::mem::take(previous);
                            }
                            for (key, value) in std::mem::take(previous_metadata) {
                                metadata.entry(key).or_insert(value);
                            }
                        }
                        *item = n.item;
                    }
                    None => turn.items.push(n.item),
                }
            }
            "item/mcpToolCall/progress" => {
                let Some(item_id) = params["itemId"].as_str() else {
                    return;
                };
                let Some(turn) = self
                    .turns
                    .iter_mut()
                    .find(|turn| Some(turn.id.as_str()) == params["turnId"].as_str())
                else {
                    return;
                };
                let Some(ThreadItem::McpToolCall { progress, .. }) = turn
                    .items
                    .iter_mut()
                    .find(|item| self::item_id(item) == Some(item_id))
                else {
                    return;
                };
                progress.push(params.clone());
            }
            "item/plan/delta" => {
                let (Some(item_id), Some(delta)) =
                    (params["itemId"].as_str(), params["delta"].as_str())
                else {
                    return;
                };
                if let Some(ThreadItem::Plan { text, .. }) = self.item_mut(item_id) {
                    text.push_str(delta);
                }
            }
            "turn/plan/updated" => {
                let (Some(turn_id), Some(plan)) =
                    (params["turnId"].as_str(), params["plan"].as_array())
                else {
                    return;
                };
                let steps = plan
                    .iter()
                    .map(|s| {
                        let field = |key: &str| s[key].as_str().unwrap_or_default().to_owned();
                        (field("step"), field("status"))
                    })
                    .collect();
                self.todo_plans.insert(turn_id.to_owned(), steps);
            }
            "item/agentMessage/delta" | "item/commandExecution/outputDelta" => {
                let Ok(n) = serde_json::from_value::<AgentMessageDeltaNotification>(params.clone())
                else {
                    return;
                };
                match self.item_mut(&n.item_id) {
                    Some(ThreadItem::AgentMessage { text, phase, .. }) => {
                        let start = text.len();
                        text.push_str(&n.delta);
                        let end = text.len();
                        let answer = start == 0 && phase.as_deref() == Some("final_answer");
                        if start != end && !cx.reduce_motion() {
                            self.stream_fades
                                .entry(n.item_id)
                                .or_default()
                                .push(StreamSegment {
                                    range: start..end,
                                    started_at: cx.background_executor().now(),
                                    alpha: 0.,
                                });
                        }
                        // The original's `Worked for` stops at the final answer's first text.
                        if answer && end > 0 {
                            let now = cx.background_executor().now();
                            if let Some(turn) = self.turns.iter().find(|t| t.id == n.turn_id) {
                                let secs = self.running_seconds(turn, now);
                                self.answer_secs.entry(n.turn_id).or_insert(secs);
                            }
                        }
                    }
                    Some(ThreadItem::CommandExecution {
                        aggregated_output, ..
                    }) => aggregated_output.get_or_insert_default().push_str(&n.delta),
                    _ => {}
                }
            }
            "error" => {
                let Ok(error) =
                    serde_json::from_value::<bridge::types::ErrorNotification>(params.clone())
                else {
                    return;
                };
                let errors = self.stream_errors.entry(error.turn_id).or_default();
                match errors.last_mut() {
                    Some((last, true)) if error.will_retry => *last = error.error,
                    _ => errors.push((error.error, error.will_retry)),
                }
            }
            method if self.apply_context(method, params) => {}
            _ => return,
        }
        cx.notify();
    }

    fn item_mut(&mut self, id: &str) -> Option<&mut ThreadItem> {
        self.turns
            .iter_mut()
            .flat_map(|t| t.items.iter_mut())
            .find(|i| item_id(i) == Some(id))
    }

    /// Re-renders every second while a turn runs, for its `Working for` time.
    fn tick(&mut self, cx: &mut Context<Self>) {
        if self._tick.is_some() {
            return;
        }
        self._tick = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let running = this.update(cx, |this, cx| {
                    cx.notify();
                    let running = this.is_running();
                    if !running {
                        this._tick = None;
                    }
                    running
                });
                if running.ok() != Some(true) {
                    break;
                }
            }
        }));
    }

    fn running_seconds(&self, turn: &Turn, now: Instant) -> i64 {
        turn.started_at.map_or_else(
            || {
                self.running_since.get(&turn.id).map_or(0, |started| {
                    now.saturating_duration_since(*started).as_secs() as i64
                })
            },
            |started| (self.clock.now() - started).max(0),
        )
    }

    fn turn(
        &self,
        turn: &Turn,
        last: bool,
        separator: Option<i64>,
        window: &mut Window,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let group = SharedString::from(format!("turn-{}", turn.id));
        let mut col = div().group(group.clone()).flex().flex_col();
        if let Some(at) = separator {
            col = col.child(self.timestamp(at, window, t));
        }
        let sent_at = turn.started_at.and_then(|at| {
            chrono::DateTime::from_timestamp(at + self.clock.utc_offset, 0).map(|at| {
                at.format(if crate::ja::enabled() {
                    "%-m月%-d日 %H:%M"
                } else {
                    "%A %-I:%M %p"
                })
                .to_string()
            })
        });
        let mut button_focus = |name: &str| {
            self.turn_focus
                .borrow_mut()
                .entry(format!("{}-{name}", turn.id))
                .or_insert_with(|| {
                    cx.new(|cx| {
                        crate::focus::ControlFocus::new(
                            cx.focus_handle().tab_stop(true).tab_index(0),
                        )
                    })
                })
                .clone()
        };
        let [undo, view, copy, more] = ["undo", "view", "copy", "more"].map(&mut button_focus);
        let mut focus = TurnFocus::new(self.thread_id.clone(), undo, view, copy, more, window, cx);
        focus.reverted = self.reverted_turns.contains(&turn.id);
        focus.patch_pending = self.patch_pending;
        let user = turn.items.iter().find_map(|i| match i {
            ThreadItem::UserMessage { id, content } => Some((id, user_text(content), content)),
            _ => None,
        });
        if let Some((item, user, content)) = user {
            col = col.child(actions::UserMessage {
                id: format!("user-message-{}", turn.id).into(),
                message: user.into(),
                attachments: content
                    .iter()
                    .filter(|input| !matches!(input, UserInput::Text { .. }))
                    .cloned()
                    .collect(),
                find: self.find_paint(item),
                thread_id: self.thread_id.clone(),
                editable_turn: self.can_edit(&turn.id).then(|| turn.id.clone()),
                sent_at: sent_at.clone(),
            });
        }
        let (work, final_answer) = work(turn);
        let has_work = work
            .iter()
            .any(|item| !matches!(item, ThreadItem::UserMessage { .. }));
        if self.pending_question.as_deref() == Some(turn.id.as_str()) {
            col = col
                .child(div().h(px(16.)))
                .child(self.activity(&turn.id, work, false, window, t, cx));
            if let Some((item, answer)) = final_answer {
                col = col.child(div().h(px(16.))).child(markdown::with_find(
                    answer,
                    window,
                    t,
                    self.find_paint(item).as_ref(),
                    self.fades(item),
                ));
            }
            col = col.child(
                div()
                    .mt(px(16.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .size(px(14.))
                            .border_1()
                            .border_color(t.text_tertiary)
                            .rounded(px(999.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(text("?", 10., 12., 430., t.text_tertiary)),
                    )
                    .child(text("Asking question", 14., 20., 430., t.text_tertiary)),
            );
            if let Some(card) = diff_card(&turn.id, &turn.items, &focus, window, t, cx) {
                col = col.child(div().mt(px(16.)).pb(px(8.)).child(card));
            }
            return col;
        }
        if let Some((item, answer)) = final_answer {
            if self.embedded && !has_work {
                return col.child(div().h(px(16.))).child(markdown::with_find(
                    answer,
                    window,
                    t,
                    self.find_paint(item).as_ref(),
                    self.fades(item),
                ));
            }
            // The final answer folds the work while it still streams, as `Worked for` the time
            // until the answer started.
            let running = turn.status == TurnStatus::InProgress;
            let secs = self.answer_secs.get(&turn.id).copied().unwrap_or_else(|| {
                if running {
                    self.running_seconds(turn, cx.background_executor().now())
                } else {
                    turn.duration_ms.unwrap_or(0) / 1000
                }
            });
            let label = if crate::ja::enabled() {
                format!("作業時間  {}", duration(secs))
            } else {
                format!("Worked for {}", duration(secs))
            };
            let open = self.expanded.contains(&turn.id)
                || self.find.as_ref().is_some_and(|find| {
                    turn.items[..turn.items.len() - 1].iter().any(|item| {
                        find.matches
                            .iter()
                            .any(|found| Some(found.item.as_str()) == item_id(item))
                    })
                });
            let id = turn.id.clone();
            let state = window.use_keyed_state(group.clone(), cx, |_, cx| {
                let settled = open as u8 as f32;
                (
                    cx.background_executor().now(),
                    Disclosure {
                        chevron: HoverFade::settled(settled),
                        content: HoverFade::settled(settled),
                        height: Rc::default(),
                    },
                )
            });
            let (angle, progress, height) = {
                let (epoch, d) = state.read(cx);
                let now = cx.background_executor().now() - *epoch;
                if d.chevron.is_animating(now) || d.content.is_animating(now) {
                    window.request_animation_frame();
                }
                (
                    d.chevron.value(now) * 90.,
                    d.content.value(now),
                    d.height.clone(),
                )
            };
            col = col.child(div().h(px(16.))).child(
                // A turn watched live keeps the timer's `tabular-nums` (refs/terminal `15s`).
                disclosure(
                    label,
                    Some(angle),
                    self.answer_secs.contains_key(&turn.id),
                    window,
                    t,
                )
                .id(group.clone())
                // `select-none` in the original: a press here leaves the text selection.
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |view, _, _, cx| {
                    let open = !view.expanded.remove(&id);
                    if open {
                        view.expanded.insert(id.clone());
                    }
                    let instant = motion::reduced(cx);
                    state.update(cx, |(epoch, d), cx| {
                        let now = cx.background_executor().now() - *epoch;
                        let target = open as u8 as f32;
                        d.chevron
                            .transition(target, now, motion::BASIC, motion::EASE_IN_OUT);
                        let (duration, ease) = match (instant, open) {
                            (true, _) => (Duration::ZERO, motion::EASE_ENTER),
                            (false, true) => (motion::RELAXED, motion::EASE_ENTER),
                            (false, false) => (motion::BASIC, motion::EASE_ENTER_SNAPPY),
                        };
                        d.content.transition(target, now, duration, ease);
                    });
                    cx.notify();
                })),
            );
            if progress > 0. {
                let natural = height.get();
                let content = div()
                    .relative()
                    .child(
                        canvas(
                            move |b, _, _| height.set(b.size.height.into()),
                            |_, (), _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    )
                    .child(div().h(px(16.)))
                    .child(self.activity(&turn.id, work, false, window, t, cx));
                col = col.child(if progress < 1. {
                    div()
                        .overflow_hidden()
                        .h(px(natural * progress))
                        .child(content.mt(px(-8. * (1. - progress))).opacity(progress))
                } else {
                    content
                });
            }
            col = col.child(self.automation_cards(&turn.items, window, t, cx));
            col = col.child(self.mcp_widgets(&turn.items, window, cx));
            col = col.child(div().h(px(16.))).child(markdown::with_find(
                answer,
                window,
                t,
                self.find_paint(item).as_ref(),
                self.fades(item),
            ));
            if let Some(ThreadItem::AgentMessage {
                id,
                memory_citation: Some(citation),
                ..
            }) = turn.items.last()
            {
                col = col.children(memory_citations(id, citation, &self.expanded, t, cx));
            }
            if running {
                return col;
            }
            if let Some(card) = diff_card(&turn.id, &turn.items, &focus, window, t, cx) {
                col = col.child(div().mt(px(12.)).pb(px(8.)).child(card));
            }
            let menu = self
                .turn_menu
                .as_ref()
                .filter(|(id, _)| *id == turn.id)
                .map(|_| self.turn_menu_popup(turn.started_at, cx));
            let id = turn.id.clone();
            let rate = cx.listener(move |view, event: &gpui::ClickEvent, window, cx| {
                view.open_rating(id.clone(), event.position(), window, cx)
            });
            let id = turn.id.clone();
            let toggle = cx.listener(move |view, _: &gpui::ClickEvent, window, cx| {
                view.toggle_turn_menu(&id, window, cx)
            });
            let hover = cx.listener(|view, hovered: &bool, _, _| {
                view.turn_menu_trigger_hovered = *hovered;
            });
            let hooks = self
                .hook_runs
                .get(&turn.id)
                .and_then(|runs| HookStats::new(runs));
            return col.when(!self.embedded, |col| {
                col.child(action_row(
                    last,
                    &group,
                    answer,
                    sent_at,
                    menu,
                    rate,
                    toggle,
                    hover,
                    hooks,
                    self.completed_goal
                        .as_ref()
                        .filter(|(id, _)| *id == turn.id)
                        .map(|(_, goal)| goal),
                    &focus,
                    t,
                ))
            });
        }
        let running = turn.status == TurnStatus::InProgress;
        let visibility = ReasoningVisibility::get(cx);
        if running && has_work {
            let secs = self.running_seconds(turn, cx.background_executor().now());
            col = col
                .child(div().h(px(16.)))
                .child(disclosure(
                    if crate::ja::enabled() {
                        format!("作業中  {}", duration(secs))
                    } else {
                        format!("Working for {}", duration(secs))
                    },
                    None,
                    false,
                    window,
                    t,
                ))
                .child(div().h(px(16.)));
        }
        let waiting = running
            && !work.iter().any(|item| match item {
                ThreadItem::CommandExecution { status, .. }
                | ThreadItem::FileChange { status, .. }
                | ThreadItem::McpToolCall { status, .. } => status == "inProgress",
                ThreadItem::Reasoning { id, .. } => self.thinking(id) && !visibility.hide,
                ThreadItem::ContextCompaction { id } => self.compacting.contains_key(id),
                _ => false,
            });
        col.child(self.activity(&turn.id, work, running, window, t, cx))
            .when(waiting, |col| {
                col.child(div().mt(px(if has_work { 16. } else { 0. })).child(text(
                    "Thinking",
                    14.,
                    21.,
                    430.,
                    t.text_tertiary,
                )))
            })
            .when_some(
                self.todo_plans
                    .get(&turn.id)
                    .filter(|_| running)
                    .and_then(|p| step_label(p)),
                |col, label| {
                    let label = text(label, 14., 21., 400., t.text_secondary);
                    col.child(div().mt(px(16.)).child(crate::composer::tabular(label)))
                },
            )
            .child(self.automation_cards(&turn.items, window, t, cx))
            .child(self.mcp_widgets(&turn.items, window, cx))
    }

    /// The still-fading streamed segments of agent message `item`.
    fn fades(&self, item: &str) -> &[StreamSegment] {
        self.stream_fades
            .get(item)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// Toggles activity disclosure `key` and starts its body's height and opacity track.
    fn toggle_activity(&mut self, key: String, cx: &App) {
        let open = !self.expanded.remove(&key);
        if open {
            self.expanded.insert(key.clone());
        }
        let now = cx.background_executor().now();
        let duration = if motion::reduced(cx) {
            Duration::ZERO
        } else {
            motion::RELAXED
        };
        let mut expansions = self.expansions.borrow_mut();
        let expansion = expansions.entry(key).or_insert_with(|| Expansion {
            epoch: now,
            fade: HoverFade::settled(!open as u8 as f32),
            height: Rc::default(),
        });
        expansion.fade.transition(
            open as u8 as f32,
            now - expansion.epoch,
            duration,
            motion::EASE_ENTER,
        );
    }

    /// `body` of activity disclosure `key`, clipped to its track's height and faded with it;
    /// `None` once closed, without building the body.
    fn expansion(
        &self,
        key: &str,
        open: bool,
        body: impl FnOnce() -> Div,
        window: &Window,
        cx: &App,
    ) -> Option<Div> {
        let now = cx.background_executor().now();
        // Released before `body` runs: a body can hold disclosures of its own.
        let (progress, height) = {
            let mut expansions = self.expansions.borrow_mut();
            if !open && !expansions.contains_key(key) {
                return None;
            }
            let expansion = expansions
                .entry(key.to_owned())
                .or_insert_with(|| Expansion {
                    epoch: now,
                    fade: HoverFade::settled(1.),
                    height: Rc::default(),
                });
            let at = now - expansion.epoch;
            let progress = if expansion.fade.is_animating(at) {
                window.request_animation_frame();
                expansion.fade.value(at)
            } else {
                open as u8 as f32
            };
            (progress, expansion.height.clone())
        };
        if progress <= 0. {
            return None;
        }
        let natural = height.get();
        let content = div()
            .relative()
            .w_full()
            .child(
                canvas(
                    move |b, _, _| height.set(b.size.height.into()),
                    |_, (), _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .child(body());
        Some(if progress < 1. {
            div()
                .w_full()
                .overflow_hidden()
                .h(px(natural * progress))
                .child(content.opacity(progress))
        } else {
            content
        })
    }

    /// [`activity`], with find highlights painted over the agent messages while find has
    /// matches.
    fn activity(
        &self,
        turn_id: &str,
        items: &[ThreadItem],
        running: bool,
        window: &Window,
        t: &Theme,
        cx: &Context<Self>,
    ) -> Div {
        let hooks = self
            .hook_runs
            .get(turn_id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        if self
            .find
            .as_ref()
            .is_none_or(|find| find.matches.is_empty())
        {
            return activity(items, hooks, running, self, window, t, cx);
        }
        let mut column = div().flex().flex_col().gap(px(16.));
        let mut start = 0;
        for (index, item) in items.iter().enumerate() {
            if let ThreadItem::AgentMessage { id, text, .. } = item {
                if start < index {
                    column = column.child(activity(
                        &items[start..index],
                        &[],
                        running,
                        self,
                        window,
                        t,
                        cx,
                    ));
                }
                column = column.child(markdown::with_find(
                    text,
                    window,
                    t,
                    self.find_paint(id).as_ref(),
                    self.fades(id),
                ));
                start = index + 1;
            }
        }
        if start < items.len() {
            column = column.child(activity(&items[start..], &[], running, self, window, t, cx));
        }
        if !hooks.is_empty() {
            column = column.child(activity(&[], hooks, running, self, window, t, cx));
        }
        column
    }

    /// The `Scroll to bottom` button: floats centred over the composer band's top edge while the
    /// transcript is scrolled up, and jumps to the newest turn.
    fn scroll_to_bottom(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let scroll = self.scroll.clone();
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom(px(114. + 8.))
            .flex()
            .justify_center()
            .child(tooltip(
                div()
                    .id("scroll-to-bottom")
                    .role(gpui::Role::Button)
                    .aria_label("Scroll to bottom")
                    .size(px(32.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(999.))
                    .border_1()
                    .border_color(t.border_strong)
                    .bg(t.surface)
                    .hover(|s| s.bg(t.ghost_hover))
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |_, _, _, cx| {
                        let mut offset = scroll.offset();
                        offset.y = -scroll.max_offset().y;
                        scroll.set_offset(offset);
                        cx.notify();
                    }))
                    .child(icon("chevron-down", 16., t.text)),
                "Scroll to bottom",
                None,
                Side::Top,
            ))
    }

    /// `Yesterday 9:54 PM` above a turn the original marks with a timestamp separator.
    fn timestamp(&self, at: i64, window: &Window, t: &Theme) -> Div {
        // The joining text is the `<time>` text's (400), not the bold day span's.
        let (day, time) = day_and_time(at, self.clock.now(), self.clock.utc_offset);
        div()
            .flex()
            .justify_center()
            .py(px(16.))
            .child(measured(window, day, 13., 20., 500., t.text_tertiary, None))
            .child(measured(
                window,
                time,
                13.,
                20.,
                400.,
                t.text_tertiary,
                None,
            ))
    }
}

/// `localConversation.forkedFromConversation`: the divider at the top of a forked chat. Its
/// `Continued from chat` link opens the source chat.
// shortcut: the original draws it after the copied history (fork point is client-side state); here it heads the chat.
fn forked_marker(parent: &str, t: &Theme) -> Div {
    let parent = parent.to_owned();
    let line = || div().flex_1().h(px(1.)).bg(t.border);
    div()
        .w_full()
        .py(px(16.))
        .flex()
        .items_center()
        .gap(px(12.))
        .child(line())
        .child(
            div()
                .id("forked-from-conversation")
                .cursor_pointer()
                .hover(|s| s.underline())
                .on_click(move |_, window, cx| {
                    window.dispatch_action(
                        Box::new(crate::screens::settings::usage::analytics::OpenChat(
                            parent.clone(),
                        )),
                        cx,
                    )
                })
                .child(text("Continued from chat", 13., 18., 430., t.text_tertiary)),
        )
        .child(line())
}

impl Render for ThreadView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(target_os = "macos")]
        self.hide_widgets(cx);
        let now = cx.background_executor().now();
        // A static capture shows streamed text after its fade.
        let finished = crate::screens::home::animation_finished(window, cx);
        self.stream_fades.retain(|_, segments| {
            segments.retain_mut(|segment| {
                let elapsed = now.saturating_duration_since(segment.started_at);
                segment.alpha = crate::motion::EASE_STREAMING(
                    elapsed.as_secs_f32() / crate::motion::STREAMING_TEXT.as_secs_f32(),
                );
                !cx.reduce_motion() && !finished && elapsed < crate::motion::STREAMING_TEXT
            });
            !segments.is_empty()
        });
        if !self.stream_fades.is_empty() {
            window.request_animation_frame();
        }
        self.refresh_find();
        let t = cx.theme().clone();
        let n = self.turns.len();
        if let Some(find) = &self.find {
            *find.target.borrow_mut() = None;
        }
        // Turns more than half a viewport above or below it stand in as empty boxes of their
        // last height while the window size and side panel stay as they were laid out; the
        // last turn (and a running one) can still grow, so it always renders. A text selection
        // needs every word registered, so it lays out every turn.
        // ponytail: full layout while a selection exists; keep stand-ins outside the range if
        // long selected threads lag.
        let selecting = self.carets.range().is_some();
        let key = (window.viewport_size(), self.clip_right);
        // A wheel event stores its delta unclamped until the next layout: a fling past the top
        // would otherwise leave the turns above as blank stand-ins.
        let max = self.scroll.max_offset().y;
        let view = self.scroll.bounds().size.height;
        let offset = self.scroll.offset().y.min(px(0.)).max(-max);
        let following_bottom = offset <= -max + px(1.);
        #[cfg(windows)]
        if self.memory_sample.is_none_or(|(t,_)|t.elapsed().as_secs()>=3){
            self.memory_sample=Some((std::time::Instant::now(),memory_pressure()));
        }
        let pressure=self.memory_sample.is_some_and(|(_,v)|v);
        if cfg!(windows) && !self.loading_older && offset>self.previous_scroll
            && !following_bottom && view>px(0.) && -offset < view * if pressure {0.25}else{0.8}
            && self.older_cursor.as_deref().is_some_and(|s|s.starts_with("lite-"))
            && self.older_anchor.borrow().is_none() && !selecting && self.find.is_none(){
                cx.emit(LoadOlderTurns);
        }
        self.previous_scroll=offset;
        // A new chat's running first turn is laid out at the top: it only looks like it follows
        // the bottom because it did not overflow yet, and the jump would hide the first message.
        let new_chat_top = offset == px(0.)
            && matches!(&*self.turns, [turn] if turn.status == TurnStatus::InProgress);
        let laid_out = self.laid_out.borrow();
        markdown::set_line_width(laid_out.width);
        let separators = separators(&self.turns, self.clock.now());
        // refs/terminal: scrolled to the bottom, a live turn starts 91 px below the scroller's
        // top, past 44 px of bottom padding and the 114 px composer room; the scroller is the
        // window minus 48.
        // shortcut: window-derived height, wrong beside a docked bottom panel (skipped there);
        // measure the scroller if a live turn under a bottom panel matters.
        let live_min_h = window.viewport_size().height - px(48. + 91. + 44. + 114.);
        let live_turn = self.live_turn.as_ref().filter(|_| !self.docked_below);
        let turns: Vec<Div> = self
            .turns
            .iter()
            .enumerate()
            .map(|(i, turn)| {
                let stand_in = (laid_out.key == Some(key)
                    && self
                        .find
                        .as_ref()
                        .is_none_or(|find| find.matches.is_empty())
                    && i + 1 < n
                    && !selecting
                    && turn.status != TurnStatus::InProgress)
                    .then(|| laid_out.turns.get(&turn.id))
                    .flatten()
                    .filter(|&&(top, h)| if pressure {
                        top+offset+h < -view/4. || top+offset > view*1.25
                    }else{far(top + offset, h, view)});
                if stand_in.is_some() && !self.mcp_images.borrow().is_empty(){
                    let mut cache=self.mcp_images.borrow_mut();
                    for item in &turn.items{
                        if let ThreadItem::McpToolCall{id,..}=item{cache.remove(id);}
                    }
                }
                let body = match stand_in {
                    Some(&(_, h)) => div().h(h),
                    None => {
                        let errors = self.render_errors.borrow();
                        if let Some(error) = errors.get(&turn.id) {
                            self.render_failure(&turn.id, error, window, cx)
                        } else {
                            drop(errors);
                            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                self.turn(turn, i + 1 == n, separators[i], window, &t, cx)
                            })) {
                                Ok(body) => body
                                    .children(self.turn_errors(turn, window, cx))
                                    .children(self.turn_notices(turn, cx)),
                                Err(error) => {
                                    let error = error
                                        .downcast_ref::<String>()
                                        .cloned()
                                        .or_else(|| {
                                            error.downcast_ref::<&str>().map(|s| (*s).to_owned())
                                        })
                                        .unwrap_or_else(|| "Unknown render error".to_owned());
                                    eprintln!(
                                        "codex-gpui: thread {} turn {}: {error}",
                                        self.thread_id, turn.id
                                    );
                                    self.render_errors
                                        .borrow_mut()
                                        .insert(turn.id.clone(), error.clone());
                                    self.render_failure(&turn.id, &error, window, cx)
                                }
                            }
                        }
                    }
                };
                // The original's virtualizer gives each turn its height rounded to device px
                // (370.8 -> 371), so every turn starts on a device pixel.
                // shortcut: rounds the summed heights, not each one; the same for two turns.
                // Only with a live-watched turn (refs/terminal): refs/thread matches unsnapped.
                let body = body
                    .when(live_turn.is_some(), |b| b.snap_origin())
                    .when(i + 1 == n && live_turn == Some(&turn.id), |b| {
                        b.min_h(live_min_h)
                    });
                match &self.forked_from {
                    Some(parent) if i == 0 && stand_in.is_none() => div()
                        .flex()
                        .flex_col()
                        .child(forked_marker(parent, &t))
                        .child(body),
                    _ => body,
                }
            })
            .collect();
        drop(laid_out);
        if self.embedded {
            return div().w_full().children(turns);
        }
        let ids: Vec<String> = self.turns.iter().map(|t| t.id.clone()).collect();
        let (laid_out, scroll) = (self.laid_out.clone(), self.scroll.clone());
        let find_scroll = self
            .find
            .as_ref()
            .map(|find| (find.target.clone(), find.scroll_pending.clone()));
        let view_id = cx.entity().entity_id();
        let older_anchor = self.older_anchor.clone();
        let measure = move |bounds: Vec<Bounds<Pixels>>, window: &mut Window, cx: &mut App| {
            let origin = scroll.bounds().top() + scroll.offset().y;
            let width = bounds.first().map_or(px(0.), |b| b.size.width);
            let mut l = laid_out.borrow_mut();
            let height = scroll.bounds().size.height;
            if l.height != height || l.width != width {
                l.height = height;
                let mut offset = scroll.offset();
                if following_bottom && !new_chat_top && offset.y != -scroll.max_offset().y {
                    offset.y = -scroll.max_offset().y;
                    scroll.set_offset(offset);
                    window.defer(cx, move |_, cx| cx.notify(view_id));
                }
            }
            if l.key == Some(key) && l.width != width {
                // The column width changed with the window size and side panel unchanged (the
                // sidebar): the stand-ins' heights are stale, so lay every turn out again.
                *l = LaidOut::default();
                window.request_animation_frame();
                return;
            }
            l.key = Some(key);
            l.width = width;
            // The turns are the column's last children: the git phase, worktree status and
            // branch summary rows come before them.
            let turns = &bounds[bounds.len().saturating_sub(ids.len())..];
            l.turns = ids
                .iter()
                .zip(turns)
                .map(|(id, b)| (id.clone(), (b.top() - origin, b.size.height)))
                .collect();
            if let Some((id, viewport_top)) = older_anchor.borrow_mut().take()
                && let Some(&(top, _)) = l.turns.get(&id)
            {
                let mut offset = scroll.offset();
                offset.y = (viewport_top - top).clamp(-scroll.max_offset().y, px(0.));
                scroll.set_offset(offset);
                window.defer(cx, move |_, cx| cx.notify(view_id));
            }
            if let Some((target, pending)) = &find_scroll
                && pending.replace(false)
                && let Some((layout, index)) = target.borrow().as_ref()
                && let Some(position) = layout.position_for_index(*index)
            {
                let viewport = scroll.bounds();
                // The original reserves the 114 px composer band plus 16 px of scroll padding.
                let center = (viewport.top() + viewport.bottom() - px(130.)) / 2.;
                let mut offset = scroll.offset();
                offset.y = (offset.y + center - position.y - layout.line_height() / 2.)
                    .clamp(-scroll.max_offset().y, px(0.));
                if offset != scroll.offset() {
                    scroll.set_offset(offset);
                    window.defer(cx, move |_, cx| cx.notify(view_id));
                }
            }
        };
        // The thread fills the main panel: window minus titlebar (44) and bottom inset (4).
        let viewport = window.viewport_size();
        let width = f32::from(viewport.width);
        let scale = window.scale_factor();
        let fade = |a: f32| Hsla { a, ..t.surface };
        let clear = gpui::transparent_black();
        // `_MainContentTopFade`
        let fade_stops = [
            (t.surface, 0.),
            (fade(0.82), 0.1),
            (fade(0.48), 0.3),
            (fade(0.12), 0.6),
            (clear, 1.),
        ];
        let top_fade = scroller_gradient(
            &fade_stops,
            (width, 40.),
            scale,
            self.scroll.clone(),
            // refs/terminal@1440x900 (sticky footer risen 1/6 px) blends the fade onto the
            // page, as for a lone thread; the side-panel refs with a flush footer blend it nested.
            // shortcut: the layer rule behind it is unknown; refine on the next capture.
            !self.clip_right && self.footer_rise == 0.,
        );
        // The px the main surface's rounded clip covers in part at its right corners: the top
        // fade's surface fill, drawn onto the page after the shell's corners
        // (`Shell::main_clips_right`), in a deferred draw. Beside a docked bottom panel the
        // composer band's fill too: cc draws a band tile that holds only the fill (no ink of
        // the composer card, which is centered) as a color quad. Without one the shell rasters
        // the bottom corner.
        // ponytail: the bottom corner's px all in the band's last tile (510 px stride).
        let card_ink = crate::composer::card_decoration(&t, false)
            .shadows
            .iter()
            .filter(|s| !s.inset)
            .map(|s| f32::from(s.offset.x + s.spread) + 1.5 * f32::from(s.blur))
            .fold(1., f32::max);
        let surface = Rgba::from(t.surface);
        let surface = [surface.r, surface.g, surface.b, 1.].map(|v| (v * 255.).round() as u8);
        let top_left = if self.clip_top_left {
            Theme::RADIUS_XL_BASE
        } else {
            Pixels::ZERO
        };
        let docked_below = self.docked_below;
        let corners = gpui::canvas(
            |_, _, _| {},
            move |bounds, (), window, cx| {
                let s = window.scale_factor();
                let stops = premul_stops(&fade_stops);
                let dev = |v: Pixels| (f32::from(v) * s).round() as i32;
                let (x0, y0) = (dev(bounds.left()), dev(bounds.top()));
                let h = (40. * s).round() as u32;
                let fade = |x: i32, y: i32, _: u8| {
                    let (i, j) = ((x - x0) as u32, (y - y0) as u32);
                    gradient_px(&stops, h, (0, 0), false, true, i, j)
                };
                let top = Corners {
                    top_left,
                    top_right: Theme::RADIUS_XL_BASE,
                    ..Default::default()
                };
                shapes::paint_clipped_tile(&fade, false, top, bounds, window, cx);
                if !docked_below {
                    return;
                }
                let width = bounds.size.width;
                let card_right = (width + width.min(CONTENT_MAX_WIDTH)) / 2. - px(16.);
                let w = dev(width);
                let solid = dev(card_right + px(card_ink)) < 510 * ((w - 1) / 510) - 1;
                let bottom = Corners {
                    bottom_right: Theme::RADIUS_XL_BASE,
                    ..Default::default()
                };
                shapes::paint_clipped_tile(&|_, _, _| surface, solid, bottom, bounds, window, cx);
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        // Fade above the composer's surface band (`-top-8`, `to top`): translucent, so the
        // transcript scrolled under it shows through.
        let surface_color = t.surface;
        // The band's gradient is rastered into the thread page's layer. Beside a docked bottom
        // panel that layer is one tile tall: the original shows no 510 px row wrap (one captured
        // state: the 280 px terminal panel, gradient at y 402).
        // ponytail: one data point for the layer height at which tiling stops.
        let tiled = !self.docked_below;
        // Chromium rasters the footer's layer from the floor of its device top, so a footer
        // risen by a fraction of a device px moves the fade's dither phase down one row.
        let rise = self.footer_rise;
        let bottom_fade = canvas(
            move |bounds, window, _| {
                let scale = window.scale_factor();
                gradient_image(
                    &[(surface_color, 0.), (clear, 1.)],
                    clear,
                    (f32::from(bounds.size.width), f32::from(bounds.size.height)),
                    (
                        0.,
                        f32::from(bounds.top()) - 44. + (rise * scale).ceil() / scale,
                    ),
                    true,
                    tiled,
                    scale,
                )
            },
            |bounds, image, window, _| {
                window
                    .paint_image(bounds, bounds, Corners::default(), image, 0, false)
                    .ok();
            },
        )
        .w(px(width))
        .h(px(32.))
        .top_layer();
        let focus = self.focus.get_or_insert_with(|| cx.focus_handle()).clone();
        let drag_focus = focus.clone();
        let this = cx.entity().downgrade();
        // While a drag runs, every move and release in the window reaches the view, also past
        // the scroller. A press that moves focus elsewhere (the editor, a button) ends it.
        let tracker = self.carets.dragging.then(|| {
            gpui::canvas(
                |_, _, _| (),
                move |_, (), window, _| {
                    let (moved, released) = (this.clone(), this.clone());
                    window.on_mouse_event(move |e: &gpui::MouseMoveEvent, phase, window, cx| {
                        if phase == gpui::DispatchPhase::Bubble {
                            moved
                                .update(cx, |view, cx| {
                                    if drag_focus.is_focused(window) {
                                        view.carets.drag(e.position, cx);
                                    } else {
                                        view.carets.dragging = false;
                                    }
                                    cx.notify();
                                })
                                .ok();
                        }
                    });
                    window.on_mouse_event(move |_: &gpui::MouseUpEvent, phase, _, cx| {
                        if phase == gpui::DispatchPhase::Bubble {
                            released
                                .update(cx, |view, cx| {
                                    view.carets.dragging = false;
                                    cx.notify();
                                })
                                .ok();
                        }
                    });
                },
            )
            .absolute()
            .size_0()
        });
        // The thread's box is the file drop target of its docked composer.
        let composer = self
            .composer
            .clone()
            .downcast::<crate::composer::Composer>()
            .ok();
        let native_approval = composer
            .as_ref()
            .is_some_and(|composer| composer.read(cx).is_computer_use_request());
        let page = div()
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(t.surface)
            .on_mouse_down(gpui::MouseButton::Right, cx.listener(Self::right_click))
            .child(
                div()
                    .id("conversation")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .track_focus(&focus)
                    .on_action(cx.listener(Self::copy_selection))
                    .when(
                        cfg!(target_os = "macos") && self.carets.range().is_some(),
                        |view| view.on_action(cx.listener(Self::speak_selection)),
                    )
                    // A press on the transcript collapses the selection to a caret, takes the
                    // focus from the editor, and starts a drag (TH-127). Buttons stop it; a
                    // control that took the focus during the press (the inline editor) keeps it.
                    .capture_any_mouse_down(cx.listener(|view, _, window, cx| {
                        view.press_focus = window.focused(cx);
                    }))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |view, e: &gpui::MouseDownEvent, window, cx| {
                            if window.focused(cx) != view.press_focus {
                                return;
                            }
                            window.focus(&focus, cx);
                            view.carets.press(e.position, cx);
                            cx.notify();
                        }),
                    )
                    // The scroller's contents are a composited layer (transparent tile).
                    .layer()
                    .pt(px(32.))
                    .child(
                        frame_start(&self.carets, self.scroll.clone())
                            .absolute()
                            .size_0(),
                    )
                    .children(tracker)
                    .children(self.older_cursor.is_some().then(|| {
                        let label = if self.loading_older {
                            "Loading earlier messages"
                        } else {
                            "Load earlier messages"
                        };
                        div().mx_auto().max_w(CONTENT_MAX_WIDTH).pb(px(12.)).child(
                            recovery::retry_button("load-older", label, window, cx).on_click(
                                cx.listener(|view, _, _, cx| {
                                    if !view.loading_older {
                                        cx.emit(LoadOlderTurns);
                                    }
                                }),
                            ),
                        )
                    }))
                    .child(
                        div()
                            .mx_auto()
                            .w_full()
                            .max_w(CONTENT_MAX_WIDTH)
                            .px(px(16.))
                            .pb(px(32. + 12.))
                            .flex()
                            .flex_col()
                            .gap(px(12.))
                            .when(self.worktree_missing, |d| {
                                d.child(div().flex().gap(px(12.)).p(px(12.)).border_1().border_color(t.border)
                                    .child(text("Worktree cleaned up · Current working directory missing", 14., 20., 400., t.text))
                                    .child(div().id("restore-worktree").role(gpui::Role::Button).aria_label("Restore worktree").tab_index(0)
                                        .child(text("Restore worktree", 14., 20., 500., t.text))
                                        .on_click(cx.listener(|_, _, _, cx| cx.emit(GitAction::RestoreWorktree))))
                                    .child(div().id("retry-worktree").role(gpui::Role::Button).aria_label(crate::ja::tr("Retry")).tab_index(0)
                                        .child(text(crate::ja::tr("Retry"), 14., 20., 500., t.text))
                                        .on_click(cx.listener(|_, _, _, cx| cx.emit(GitAction::Refresh)))))
                            })
                            .when_some(self.git_phase, |d, phase| d.child(text(phase, 14., 20., 400., t.text_secondary)))
                            .when_some(self.worktree_status, |d, status| d.child(text(status, 14., 20., 400., t.text)))
                            // The original draws no branch row in a checkout without a remote (refs/thread).
                            .when_some(self.git_repository.as_ref().and_then(|result| result.as_ref().ok()).filter(|repo| repo.has_remote), |d, repo| {
                                let label = if self.pull_request.is_some() { "View PR" } else { self.create_request_label() };
                                d.child(div().id("thread-git-summary").role(gpui::Role::Button)
                                    .aria_label(if self.gitlab { "Branch changes and merge request actions" } else { "Branch changes and pull request actions" })
                                    .tab_index(0).flex().gap(px(12.)).p(px(8.)).rounded(px(8.)).border_1().border_color(t.border)
                                    .child(text(format!("{} · {} files · +{} −{}", repo.branch.as_deref().unwrap_or("Detached HEAD"), repo.all.files, repo.all.additions, repo.all.deletions), 13., 20., 400., t.text_secondary))
                                    .child(text(label, 13., 20., 500., t.text))
                                    .on_click(cx.listener(|view, _, window, cx| view.open_git_actions(false, window, cx))))
                            })
                            .children(turns)
                            .on_children_prepainted(measure),
                    )
                    .children(self.voice_card(window, cx))
                    // Room for the docked composer.
                    .child(div().h(px(114.)))
                    .child(top_fade),
            )
            .when(self.clip_right, |d| d.child(gpui::deferred(corners)))
            .when(
                self.scroll.max_offset().y > px(0.) && !following_bottom,
                |d| d.child(self.scroll_to_bottom(&t, cx)),
            )
            // A portal in the original: its shadow spills over the titlebar and the sidebar.
            .when(self.summary_open, |d| {
                d.child(gpui::deferred(self.summary(window, &t, cx)))
            })
            .when(self.git_actions.is_some(), |d| {
                d.child(self.git_popup(window, cx))
            })
            .when(!self.patches.1.is_empty(), |d| {
                // Above the diff panel's priority-1 gutters, so a crop there is not painted over.
                d.child(gpui::deferred(paint_patches(self.patches)).with_priority(2))
            })
            // The `z-20` composer band is its own cc layer; its rect (and tile grid) starts at
            // the light composer shadow's ink, 84 px above the band (80 px blur + 8 spread - 4
            // y); the dark card has no outer shadow. Its background paints into the layer (the
            // shadows blit onto it there), so it is a `shapes` fill, not a GPUI quad.
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .when(t.appearance == Appearance::Light, |d| d.pt(px(84.)))
                    // The band covers the transcript: a press on it (the editor) is not a
                    // transcript press.
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .layer()
                    .when(native_approval, |d| d.cc_tiles().window_space_recording())
                    .child(
                        div()
                            .relative()
                            .pb(px(16.))
                            .child(shapes::decoration(shapes::Decoration {
                                fill: Some(t.surface),
                                ..Default::default()
                            }))
                            .child(bottom_fade.absolute().top(px(-32.)).left_0())
                            .child(
                                div()
                                    .mx_auto()
                                    .w_full()
                                    .max_w(CONTENT_MAX_WIDTH)
                                    .px(px(16.))
                                    .child(self.composer.clone()),
                            ),
                    ),
            );
        page.when_some(composer, |d, composer| {
            crate::composer::drop_target(d, &composer, cx)
        })
        .when(self.find.is_some(), |d| d.child(self.find_bar(window, cx)))
        .when(self.menu.is_some(), |d| {
            d.child(self.menu_overlay(window, cx))
        })
    }
}

/// shortcut: fitted ref px at scroller tile seams no single layer origin reproduces (one
/// captured screen each); replace with the tile rule once found or the screen is recaptured.
pub(crate) fn paint_patches(
    (screen, patches): (&'static str, &'static [(&'static str, u32, u32)]),
) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |_, (), window, cx| {
            let s = window.scale_factor();
            let size = window.viewport_size();
            let dark = cx.theme().appearance == Appearance::Dark;
            let variant = format!(
                "{}@{}x{}",
                if dark { "dark" } else { "light" },
                f32::from(size.width),
                f32::from(size.height)
            );
            for &(v, x, y) in patches.iter().filter(|p| p.0 == variant) {
                let path = format!("icons/px/patch-{screen}/{v}@{x}_{y}.png");
                let Some(image) = crate::icon::load(path, cx) else {
                    continue;
                };
                let size = image.size(0);
                let (w, h) = (size.width.0 as f32 / s, size.height.0 as f32 / s);
                let at = Bounds::new(
                    gpui::point(px(x as f32 / s), px(y as f32 / s)),
                    gpui::size(px(w), px(h)),
                );
                window
                    .with_unlayered_paint(|window| {
                        window.paint_image(at, at, Corners::default(), image, 0, false)
                    })
                    .ok();
            }
        },
    )
    .absolute()
    .size_0()
}

/// A summary section's title row. `sticky`: its background (and its `before:` 8 px above)
/// paints again in the panel's rounded `overflow: hidden` clip, over the panel's corner.
fn summary_header(label: SharedString, t: &Theme) -> Div {
    div()
        .relative()
        .child(
            div()
                .absolute()
                .inset_0()
                .top(px(-8.))
                .child(shapes::decoration(shapes::Decoration {
                    fill: Some(t.surface_elevated_secondary),
                    ..Default::default()
                })),
        )
        .h(px(28.))
        .pb(px(2.))
        .pl(px(20.))
        .pr(px(14.))
        .flex()
        .items_center()
        .gap(px(8.))
        .child(div().flex_1().min_w_0().py(px(2.)).child(text(
            label,
            13.,
            18.5714,
            400.,
            t.text_secondary,
        )))
}

/// `summary-panel-create-output-menu`: `(id, label, icon)`.
const CREATE_ITEMS: [(&str, &str, &[u8]); 4] = [
    (
        "create-document",
        "Create document",
        include_bytes!("../../../assets/icons/summary-create-document.svg"),
    ),
    (
        "create-presentation",
        "Create presentation",
        include_bytes!("../../../assets/icons/summary-create-presentation.svg"),
    ),
    (
        "create-spreadsheet",
        "Create spreadsheet",
        include_bytes!("../../../assets/icons/summary-create-spreadsheet.svg"),
    ),
    (
        "create-site",
        "Create site",
        include_bytes!("../../../assets/icons/summary-create-site.svg"),
    ),
];

/// `add-source-menu` with plugins off: `Use plugins`, then `Attach files or folders`.
const SOURCE_ITEMS: [(&str, &str, &[u8]); 2] = [
    (
        "use-plugins",
        "Use plugins",
        include_bytes!("../../../assets/icons/sidebar-cmd-plugins.svg"),
    ),
    (
        "attach-files",
        "Attach files or folders",
        include_bytes!("../../../assets/icons/summary-attach-files.svg"),
    ),
];

pub(crate) fn render_comment_markdown(source: &str, window: &Window, theme: &Theme) -> Div {
    markdown::markdown(source, window, theme, &[])
}

fn user_text(content: &[UserInput]) -> String {
    let mut joined = String::new();
    for part in content {
        if let UserInput::Text { text } = part {
            if !joined.is_empty() {
                joined.push('\n');
            }
            joined.push_str(text);
        }
    }
    let start = joined.len() - crate::screens::diff::panel::comments::prompt_body(&joined).len();
    joined.drain(..start);
    joined
}

fn item_id(item: &ThreadItem) -> Option<&str> {
    match item {
        ThreadItem::UserMessage { id, .. }
        | ThreadItem::AgentMessage { id, .. }
        | ThreadItem::Plan { id, .. }
        | ThreadItem::Reasoning { id, .. }
        | ThreadItem::CommandExecution { id, .. }
        | ThreadItem::McpToolCall { id, .. }
        | ThreadItem::FileChange { id, .. }
        | ThreadItem::ImageGeneration { id, .. }
        | ThreadItem::DynamicToolCall { id, .. }
        | ThreadItem::HookPrompt { id, .. }
        | ThreadItem::ContextCompaction { id }
        | ThreadItem::WebSearch { id, .. }
        | ThreadItem::CollabAgentToolCall { id, .. }
        | ThreadItem::ImageView { id, .. }
        | ThreadItem::EnteredReviewMode { id, .. }
        | ThreadItem::ExitedReviewMode { id, .. } => Some(id),
        ThreadItem::Other => None,
    }
}

/// A turn's items before its final answer, and that answer as `(item id, text)`: the work its
/// `Worked for` disclosure hides. A finished turn's answer is its last agent message or plan. A
/// running turn has one only once its `final_answer` message has text, as in the original
/// (`hasFinalAssistantStarted`): its interim commentary then folds while the answer streams.
fn work(turn: &Turn) -> (&[ThreadItem], Option<(&str, &str)>) {
    let running = turn.status == TurnStatus::InProgress;
    match turn.items.last() {
        Some(ThreadItem::AgentMessage {
            id, text, phase, ..
        }) if !running || (phase.as_deref() == Some("final_answer") && !text.trim().is_empty()) => {
            (&turn.items[..turn.items.len() - 1], Some((id, text)))
        }
        Some(ThreadItem::Plan { id, text }) if !running => {
            (&turn.items[..turn.items.len() - 1], Some((id, text)))
        }
        _ => (&turn.items, None),
    }
}

/// `codex.todoPlan.pillProgress` (`Step 2 / 4`): the first step in progress, else the first
/// pending one, else the last.
fn step_label(plan: &[(String, String)]) -> Option<String> {
    let at = |status: &str| plan.iter().position(|(_, s)| s == status);
    let index = at("inProgress")
        .or_else(|| at("pending"))
        .unwrap_or(plan.len().checked_sub(1)?);
    Some(format!("Step {} / {}", index + 1, plan.len()))
}

/// Uses the server's parsed command when it reports one, otherwise removes the shell wrapper.
fn shell_command<'a>(command: &'a str, actions: &'a [CommandAction]) -> &'a str {
    if let [action] = actions {
        return &action.command;
    }
    let Some((_, inner)) = command.split_once(" -lc ") else {
        return command;
    };
    ['"', '\'']
        .iter()
        .find_map(|&q| inner.strip_prefix(q)?.strip_suffix(q))
        .unwrap_or(inner)
}

/// `17s`, `2m 5s`
fn duration(secs: i64) -> String {
    match secs {
        ..60 => format!("{secs}s"),
        _ => format!("{}m {}s", secs / 60, secs % 60),
    }
}

/// Per turn, the time of the original's timestamp separator (`timestamps.js`): the first send
/// (`started_at`) or final answer (`completed_at`) that is the thread's first send and over an
/// hour old, or comes over an hour (send) or ten minutes (answer) after the previous answer.
fn separators(turns: &[Turn], now: i64) -> Vec<Option<i64>> {
    let (mut sent, mut answered_at) = (false, None);
    turns
        .iter()
        .map(|turn| {
            let has = |answer: bool| {
                turn.items.iter().any(|item| match item {
                    ThreadItem::UserMessage { .. } => !answer,
                    ThreadItem::AgentMessage { .. } => answer,
                    _ => false,
                })
            };
            let mut separator = None;
            for (user, at) in [(true, turn.started_at), (false, turn.completed_at)] {
                if !has(!user) {
                    continue;
                }
                let gap = if user { 3_600 } else { 600 };
                if separator.is_none()
                    && let Some(at) = at
                    && ((user && !sent && now.saturating_sub(at) > 3_600)
                        || answered_at.is_some_and(|answered| at.saturating_sub(answered) > gap))
                {
                    separator = Some(at);
                }
                sent |= user;
                answered_at = if user { None } else { at };
            }
            separator
        })
        .collect()
}

/// (`Today` | `Yesterday` | `Wednesday` | `Wed, Oct 14` | `Oct 14, 2025`, ` 9:54 PM`) of a
/// unix time in local time; past a week the time reads ` at 9:54 PM`.
fn day_and_time(at: i64, now: i64, utc_offset: i64) -> (String, String) {
    let (local, today) = (at + utc_offset, now + utc_offset);
    let t = chrono::DateTime::from_timestamp(local, 0).unwrap_or_default();
    let days = (today.div_euclid(86_400) - local.div_euclid(86_400)).max(0);
    if crate::ja::enabled() {
        let day = match days {
            0 => "今日".to_owned(),
            1 => "昨日".to_owned(),
            2..=365 => t.format("%-m月%-d日").to_string(),
            _ => t.format("%Y年%-m月%-d日").to_string(),
        };
        return (day, t.format(" %H:%M").to_string());
    }
    let day = match days {
        0 => "Today".to_owned(),
        1 => "Yesterday".to_owned(),
        2..=7 => t.format("%A").to_string(),
        8..=365 => t.format("%a, %b %-d").to_string(),
        _ => t.format("%b %-d, %Y").to_string(),
    };
    let join = if days > 7 { " at " } else { " " };
    (day, format!("{join}{}", t.format("%-I:%M %p")))
}

/// Exact layout width of a single-line run. GPUI rounds measured text boxes up to whole px;
/// inline runs placed after one another need the fractional advances Chromium uses.
fn width(window: &Window, s: &str, size: f32, weight: f32, family: Option<&str>) -> Pixels {
    crate::run_width(shaped_width(window, s, size, weight, family), window)
}

/// The width of a box that holds a single-line run without truncating it: the shaped width
/// rounded up to the layout unit, as Blink sizes a `w-fit` box. [`width`] rounds to the
/// nearest unit, so a `truncate` box of that width can cut the run's last glyphs.
fn fit_width(window: &Window, s: &str, size: f32, weight: f32, family: Option<&str>) -> Pixels {
    let unit = window.scale_factor() * 64.;
    px((f32::from(shaped_width(window, s, size, weight, family)) * unit).ceil() / unit)
}

fn shaped_width(window: &Window, s: &str, size: f32, weight: f32, family: Option<&str>) -> Pixels {
    shaped_width_with(window, s, size, weight, family, Default::default())
}

fn shaped_width_with(
    window: &Window,
    s: &str,
    size: f32,
    weight: f32,
    family: Option<&str>,
    features: gpui::FontFeatures,
) -> Pixels {
    let family = SharedString::from(family.unwrap_or(SANS));
    let run = TextRun {
        len: s.len(),
        font: gpui::Font {
            weight: FontWeight(weight),
            features,
            ..font(family)
        },
        color: white(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .layout_line(s, px(size), &[run], None)
        .width
}

/// Text of a known run width (see [`width`]) as one text item (`markdown::ItemPen`).
fn measured(
    window: &Window,
    s: impl Into<SharedString>,
    size: f32,
    line_height: f32,
    weight: f32,
    color: Hsla,
    family: Option<&'static str>,
) -> Div {
    measured_with(
        window,
        s,
        size,
        line_height,
        weight,
        color,
        family,
        Default::default(),
    )
}

/// [`measured`] with OpenType `features` (`tabular-nums`: `tnum`).
#[allow(clippy::too_many_arguments)]
fn measured_with(
    window: &Window,
    s: impl Into<SharedString>,
    size: f32,
    line_height: f32,
    weight: f32,
    color: Hsla,
    family: Option<&'static str>,
    features: gpui::FontFeatures,
) -> Div {
    let s = s.into();
    let shaped = shaped_width_with(window, &s, size, weight, family, features.clone());
    let w = markdown::ItemPen::new(window).share(crate::run_width(shaped, window), true);
    let label = text(s, size, line_height, weight, color).font_features(features);
    div().flex_none().w(w).child(match family {
        Some(f) => label.font_family(f),
        None => label,
    })
}

/// A vertical CSS `linear-gradient` over the opaque `under`, painted the way Chromium's Skia
/// raster pipeline does it in the refs, as one opaque image at device resolution:
///
/// - colors interpolate premultiplied in sRGB at pixel centers;
/// - the gradient is rasterized into its composited layer: Skia's 8x8 ordered dither on the
///   premultiplied color (clamped to alpha), then color and alpha are stored as 8 bits;
/// - the layer is blended over `under` (`src + dst * (1 - src_alpha)`).
///
/// The dither phase comes from the pixel's position in the layer's raster tiles (cc tiles step
/// 510 device px; a tile owns its far edge pixel). `origin` is the image's top-left in css px
/// relative to that layer (for the thread view: the main panel's top-left). Stops are
/// `(color, position 0..=1)`; `to_top` flips the direction. `size` is in css px.
/// The baked image uses a separate layer so later paints do not use it as their layer destination.
pub fn skia_gradient(
    stops: &[(Hsla, f32)],
    under: Hsla,
    size: (f32, f32),
    origin: (f32, f32),
    to_top: bool,
    scale: f32,
) -> gpui::Img {
    gpui::img(gradient_image(
        stops, under, size, origin, to_top, true, scale,
    ))
    .w(px(size.0))
    .h(px(size.1))
    .top_layer()
    .object_fit(gpui::ObjectFit::Fill)
}

/// A vertical CSS `linear-gradient` over the top of the `.layer()` scroller of `scroll`, the
/// way Chromium's Skia raster pipeline and compositor draw it in the refs, as one image at
/// device resolution:
///
/// - colors interpolate premultiplied in sRGB at pixel centers;
/// - the gradient is rasterized into its composited layer: Skia's 8x8 ordered dither on the
///   premultiplied color (clamped to alpha), then color and alpha are stored as 8 bits;
/// - the compositor blends that layer over what is below (`src + dst * (1 - src_alpha)` in
///   8 bits). With `nested` (a thread beside a side panel) it blends onto the scroller's
///   transparent tile first and the result onto the surface: over the scrolled user bubble
///   (`rgba(50, 50, 50, 0.85)`) and its text every px of the compact-open ref fits that order.
///   Otherwise (a lone thread, also over a docked bottom panel) it blends onto the pixels
///   painted so far, which the timestamp under it in the interactive refs fits.
///
/// Put it last in the scroller: it stays at the scroller's top-left and paints into a GPUI
/// layer nested in the scroller's, or outside the enclosing layers.
///
/// The dither phase comes from the pixel's position in the scroller's raster tiles (cc tiles
/// step 510 device px; a tile owns its far edge pixel), which start at the main panel's
/// top-left. Stops are `(color, position 0..=1)`; `size` is in css px.
pub fn scroller_gradient(
    stops: &[(Hsla, f32)],
    size: (f32, f32),
    scale: f32,
    scroll: ScrollHandle,
    nested: bool,
) -> impl IntoElement {
    let image = gradient_image(
        stops,
        gpui::transparent_black(),
        size,
        (0., 0.),
        false,
        true,
        scale,
    );
    canvas(
        |_, _, _| {},
        move |_, (), window, _| {
            let bounds = Bounds::new(scroll.bounds().origin, gpui::size(px(size.0), px(size.1)));
            let paint = |window: &mut Window| {
                window.with_skia_layer(255, |window| {
                    window
                        .paint_image(bounds, bounds, Corners::default(), image, 0, false)
                        .ok();
                })
            };
            if nested {
                paint(window)
            } else {
                window.with_unlayered_paint(paint)
            }
        },
    )
    .absolute()
    .size_0()
}

const MAX_GRADIENT_IMAGES: usize = 16;

fn gradient_image(
    stops: &[(Hsla, f32)],
    under: Hsla,
    size: (f32, f32),
    origin: (f32, f32),
    to_top: bool,
    tiled: bool,
    scale: f32,
) -> Arc<gpui::RenderImage> {
    static CACHE: LazyLock<Mutex<HashMap<u64, Arc<gpui::RenderImage>>>> =
        LazyLock::new(Default::default);
    let dev = |v: f32| (v * scale).round().max(0.) as u32;
    let (w, h, ox, oy) = (dev(size.0), dev(size.1), dev(origin.0), dev(origin.1));
    let mut key = DefaultHasher::new();
    for (c, p) in stops {
        let c = Rgba::from(*c);
        for v in [c.r, c.g, c.b, c.a, *p] {
            v.to_bits().hash(&mut key);
        }
    }
    let u = Rgba::from(under);
    for v in [u.r, u.g, u.b, u.a] {
        v.to_bits().hash(&mut key);
    }
    (w, h, ox, oy, to_top, tiled).hash(&mut key);
    let key = key.finish();
    let mut cache = CACHE.lock().unwrap_or_else(|error| error.into_inner());
    if let Some(image) = cache.get(&key) {
        return image.clone();
    }
    // ponytail: clear 16 layouts together; use an LRU if multi-window resizing causes cache churn.
    if cache.len() >= MAX_GRADIENT_IMAGES {
        cache.clear();
    }
    let stops = premul_stops(stops);
    let under = [u.r * u.a, u.g * u.a, u.b * u.a, u.a].map(|v| (v * 255.).round() as u32);
    let image = image::RgbaImage::from_fn(w, h, |i, j| {
        let [r, g, b, a] = gradient_px(&stops, h, (ox, oy), to_top, tiled, i, j);
        let [r, g, b] = [(r, under[0]), (g, under[1]), (b, under[2])].map(|(c, under)| {
            (u32::from(c) + (under * (255 - u32::from(a)) + 127) / 255).min(255) as u8
        });
        let alpha = u32::from(a) + (under[3] * (255 - u32::from(a)) + 127) / 255;
        let [b, g, r] = [b, g, r].map(|channel| {
            (u32::from(channel) * 255 + alpha / 2)
                .checked_div(alpha)
                .unwrap_or(0)
                .min(255) as u8
        });
        image::Rgba([b, g, r, alpha.min(255) as u8])
    });
    let image = Arc::new(gpui::RenderImage::new([image::Frame::new(image)]));
    cache.insert(key, image.clone());
    image
}

/// `stops` of [`skia_gradient`] as `(premultiplied color, alpha, position)`.
fn premul_stops(stops: &[(Hsla, f32)]) -> Vec<([f32; 3], f32, f32)> {
    stops
        .iter()
        .map(|(c, pos)| {
            let c = Rgba::from(*c);
            ([c.r * c.a, c.g * c.a, c.b * c.a], c.a, *pos)
        })
        .collect()
}

/// The premultiplied 8-bit RGBA Skia stores for px `(i, j)` of a [`skia_gradient`] `h` px
/// tall at `(ox, oy)` in its layer.
fn gradient_px(
    stops: &[([f32; 3], f32, f32)],
    h: u32,
    (ox, oy): (u32, u32),
    to_top: bool,
    tiled: bool,
    i: u32,
    j: u32,
) -> [u8; 4] {
    let mut t = (j as f32 + 0.5) / h as f32;
    if to_top {
        t = 1. - t;
    }
    let (color, alpha) = gradient_at(stops, t);
    // Position inside the layer's tile; only the low 3 bits reach the dither. A layer that is
    // one tile tall (`tiled` false) keeps its raw row; columns always wrap.
    let tile = |v: u32| if v == 0 { 0 } else { (v - 1) % 510 + 1 };
    let d = dither(tile(i + ox), if tiled { tile(j + oy) } else { j + oy }) / 255.;
    let [r, g, b] = color.map(|c| ((c + d).clamp(0., alpha) * 255.).round_ties_even() as u8);
    [r, g, b, (alpha * 255.).round_ties_even() as u8]
}

/// Premultiplied color and alpha of `stops` at `t`.
fn gradient_at(stops: &[([f32; 3], f32, f32)], t: f32) -> ([f32; 3], f32) {
    let last = stops.len() - 1;
    let i = stops
        .iter()
        .rposition(|s| s.2 <= t)
        .unwrap_or(0)
        .min(last.saturating_sub(1));
    let (c0, a0, p0) = stops[i];
    let (c1, a1, p1) = stops[(i + 1).min(last)];
    let f = if p1 > p0 {
        ((t - p0) / (p1 - p0)).clamp(0., 1.)
    } else {
        0.
    };
    let lerp = |a: f32, b: f32| a + (b - a) * f;
    ([0, 1, 2].map(|k| lerp(c0[k], c1[k])), lerp(a0, a1))
}

/// SkRasterPipeline `dither` stage offset for device pixel (x, y), in (-0.5, 0.5).
fn dither(x: u32, y: u32) -> f32 {
    let y = y ^ x;
    let m = (y & 1) << 5 | (x & 1) << 4 | (y & 2) << 2 | (x & 2) << 1 | (y & 4) >> 1 | (x & 4) >> 2;
    m as f32 * (2. / 128.) - 63. / 128.
}

#[cfg(windows)]
fn memory_pressure()->bool{
    #[repr(C)]
    struct Status{length:u32,load:u32,total:u64,available:u64,other:[u64;5]}
    #[link(name="kernel32")]
    unsafe extern "system"{fn GlobalMemoryStatusEx(s:*mut Status)->i32;}
    let mut s=Status{length:std::mem::size_of::<Status>() as u32,load:0,total:0,available:0,other:[0;5]};
    // SAFETY: the initialized out parameter matches MEMORYSTATUSEX on Windows.
    unsafe{GlobalMemoryStatusEx(&mut s)!=0 && (s.load>=85 || s.available<1536*1024*1024)}
}

/// Whether a box at `top` (scroller viewport px) of height `h` lies more than half a viewport
/// of height `view` above or below it.
fn far(top: Pixels, h: Pixels, view: Pixels) -> bool {
    top + h < -view / 2. || top > view * 1.5
}

#[cfg(target_os = "macos")]
fn widget_template(metadata: &Value) -> Option<&str> {
    metadata["ui"]["resourceUri"]
        .as_str()
        .or_else(|| metadata["ui/resourceUri"].as_str())
        .or_else(|| metadata["openai/outputTemplate"].as_str())
}

#[cfg(target_os = "macos")]
#[derive(Default)]
enum WidgetCatalog {
    #[default]
    Unread,
    Loading,
    Ready(HashMap<String, HashMap<String, String>>),
}

#[cfg(target_os = "macos")]
async fn widget_catalog(
    bridge: &bridge::Bridge,
    thread: &str,
) -> HashMap<String, HashMap<String, String>> {
    let mut templates = HashMap::new();
    let mut cursor = None::<String>;
    for _ in 0..32 {
        let request = serde_json::json!({
            "threadId": thread, "detail": "toolsAndAuthOnly", "limit": 100, "cursor": cursor,
        });
        let Ok(page) = bridge
            .request::<_, Value>("mcpServerStatus/list", request)
            .await
        else {
            break;
        };
        if let Some(servers) = page["data"].as_array() {
            for server in servers {
                let (Some(name), Some(tools)) =
                    (server["name"].as_str(), server["tools"].as_object())
                else {
                    continue;
                };
                let tools: HashMap<_, _> = tools
                    .iter()
                    .filter_map(|(name, tool)| {
                        Some((name.clone(), widget_template(&tool["_meta"])?.to_owned()))
                    })
                    .collect();
                if !tools.is_empty() {
                    templates.insert(name.to_owned(), tools);
                }
            }
        }
        let Some(next) = page["nextCursor"].as_str() else {
            break;
        };
        if cursor.as_deref() == Some(next) {
            break;
        }
        cursor = Some(next.to_owned());
    }
    templates
}

#[cfg(any(target_os = "macos", test))]
fn widget_html(reply: &Value, uri: &str, origin: Option<&str>) -> Option<String> {
    if origin.is_some() && reply["originCallId"].as_str() != origin {
        return None;
    }
    reply["contents"].as_array()?.iter().find_map(|content| {
        if content["uri"] != uri
            || !matches!(
                content["mimeType"].as_str(),
                Some("text/html;profile=mcp-app" | "text/html+skybridge")
            )
        {
            return None;
        }
        let text = content["text"].as_str()?;
        (!text.is_empty() && text.len() <= 2 * 1024 * 1024).then(|| text.to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_widget_resource_requires_the_requested_html_and_call() {
        let mut reply = serde_json::json!({
            "originCallId": "call-1",
            "contents": [
                {"uri": "ui://other/widget", "mimeType": "text/html;profile=mcp-app", "text": "wrong"},
                {"uri": "ui://notes/widget", "mimeType": "text/plain", "text": "not HTML"},
                {"uri": "ui://notes/widget", "mimeType": "text/html;profile=mcp-app", "text": "<p>Notes</p>"}
            ]
        });
        assert_eq!(
            widget_html(&reply, "ui://notes/widget", Some("call-1")).as_deref(),
            Some("<p>Notes</p>")
        );
        reply["originCallId"] = Value::String("call-2".into());
        assert!(widget_html(&reply, "ui://notes/widget", Some("call-1")).is_none());
    }

    #[gpui::test]
    fn command_completion_keeps_streamed_output_and_failure(cx: &mut gpui::TestAppContext) {
        let thread: Thread = serde_json::from_value(serde_json::json!({
            "id": "retention", "preview": "", "modelProvider": "test",
            "cwd": "/tmp/terminal-retention", "createdAt": 0, "updatedAt": 0,
            "status": {"type": "idle"},
            "turns": [{"id": "turn", "items": [], "status": "completed"}]
        }))
        .unwrap();
        let composer = cx.new(|_| gpui::EmptyView).into();
        let view = cx.new(|_| {
            ThreadView::new(
                thread,
                Clock {
                    utc_offset: 0,
                    pinned_now: Some(0),
                    elapsed_since: None,
                },
                composer,
            )
        });
        let mut item = serde_json::json!({
            "type": "commandExecution", "id": "command", "command": "check",
            "cwd": "/tmp/terminal-retention", "status": "inProgress"
        });
        view.update(cx, |view, cx| {
            let notification = |method: &str, params| Event::Notification { method: method.into(), params };
            view.apply(&notification("item/started", serde_json::json!({
                "threadId": "retention", "turnId": "turn", "item": item,
            })), cx);
            view.apply(&notification("item/commandExecution/outputDelta", serde_json::json!({
                "threadId": "retention", "turnId": "turn", "itemId": "command", "delta": "actual output\n",
            })), cx);
            view.apply(&notification("item/commandExecution/terminalInteraction", serde_json::json!({
                "threadId": "retention", "turnId": "turn", "itemId": "command", "stdin": "yes\n",
            })), cx);
            item["status"] = "failed".into();
            item["exitCode"] = 17.into();
            view.apply(&notification("item/completed", serde_json::json!({
                "threadId": "retention", "turnId": "turn", "item": item,
            })), cx);
        });
        view.read_with(cx, |view, _| {
            assert!(view.background_terminals().is_empty());
            assert!(matches!(&view.turns[0].items[0],
                ThreadItem::CommandExecution { status, exit_code: Some(17), aggregated_output: Some(output), .. }
                    if status == "failed" && &**output == "actual output\nyes\n"));
        });
    }

    /// The original folds a running turn's commentary once its `final_answer` has text.
    #[test]
    fn running_turn_folds_work_once_the_final_answer_streams() {
        let turn = |answer: serde_json::Value| -> Turn {
            serde_json::from_value(serde_json::json!({"id": "t", "status": "inProgress", "items": [
                {"type": "agentMessage", "id": "c", "phase": "commentary", "text": "I'll load the rules."},
                answer,
            ]}))
            .unwrap()
        };
        let interim = turn(serde_json::json!(
            {"type": "agentMessage", "id": "c2", "phase": "commentary", "text": "Reading."}
        ));
        assert!(work(&interim).1.is_none());
        let started = turn(serde_json::json!(
            {"type": "agentMessage", "id": "a", "phase": "final_answer", "text": ""}
        ));
        assert!(work(&started).1.is_none());
        let streaming = turn(serde_json::json!(
            {"type": "agentMessage", "id": "a", "phase": "final_answer", "text": "Done"}
        ));
        let (hidden, answer) = work(&streaming);
        assert_eq!(answer, Some(("a", "Done")));
        assert_eq!(hidden.len(), 1);
    }

    #[gpui::test]
    fn live_patch_output_keeps_item_boundaries(cx: &mut gpui::TestAppContext) {
        let thread = serde_json::from_value(serde_json::json!({
            "id": "live", "preview": "", "modelProvider": "test", "cwd": "/tmp",
            "createdAt": 0, "updatedAt": 0, "status": {"type": "idle"},
            "turns": [{"id": "turn", "items": [
                {"type": "fileChange", "id": "patch", "changes": [], "status": "inProgress"}
            ], "status": "inProgress"}]
        }))
        .unwrap();
        let composer = cx.new(|_| gpui::EmptyView).into();
        let view = cx.new(|_| {
            ThreadView::new(
                thread,
                Clock {
                    utc_offset: 0,
                    pinned_now: Some(0),
                    elapsed_since: None,
                },
                composer,
            )
        });
        view.update(cx, |view, cx| {
            let mut send = |method: &str, params| view.apply(&Event::Notification {
                method: method.into(), params,
            }, cx);
            for delta in ["Applying ", "patch\n"] {
                send("item/fileChange/outputDelta", serde_json::json!({
                    "threadId": "live", "turnId": "turn", "itemId": "patch", "delta": delta,
                }));
            }
            send("item/fileChange/outputDelta", serde_json::json!({
                "threadId": "other", "turnId": "turn", "itemId": "patch", "delta": "foreign",
            }));
            send("item/fileChange/outputDelta", serde_json::json!({
                "threadId": "live", "turnId": "turn", "itemId": "unknown", "delta": "unknown",
            }));
            send("item/completed", serde_json::json!({
                "threadId": "live", "turnId": "turn",
                "item": {"type": "fileChange", "id": "patch", "changes": [], "status": "completed"},
            }));
            assert_eq!(view.patch_output["patch"], "Applying patch\n");
            assert_eq!(view.patch_output.len(), 1);
            assert!(view.activity_labels("turn", cx).unwrap().iter().any(|label| label == "Applying patch\n"));
        });
    }

    #[gpui::test]
    fn live_reasoning_gets_a_toggleable_thought_row(cx: &mut gpui::TestAppContext) {
        let thread: Thread = serde_json::from_value(serde_json::json!({
            "id": "thinking", "preview": "", "modelProvider": "test", "cwd": "/tmp",
            "createdAt": 0, "updatedAt": 0, "status": {"type": "idle"},
            "turns": [{"id": "turn", "items": [
                {"type": "reasoning", "id": "old", "summary": ["history"], "content": []}
            ], "status": "inProgress"}]
        }))
        .unwrap();
        let composer = cx.new(|_| gpui::EmptyView).into();
        let view = cx.new(|_| {
            ThreadView::new(
                thread,
                Clock {
                    utc_offset: 0,
                    pinned_now: Some(0),
                    elapsed_since: None,
                },
                composer,
            )
        });
        let item = serde_json::json!({
            "type": "reasoning", "id": "live", "summary": ["Check the sum"], "content": []
        });
        view.update(cx, |view, cx| {
            for method in ["item/started", "item/completed"] {
                view.apply(
                    &Event::Notification {
                        method: method.into(),
                        params: serde_json::json!({
                            "threadId": "thinking", "turnId": "turn", "item": item,
                        }),
                    },
                    cx,
                );
            }
        });
        view.update(cx, |view, cx| {
            // A loaded-history item has no seen duration and stays hidden.
            assert_eq!(
                view.activity_labels("turn", cx).unwrap(),
                ["Thought for 0s"]
            );
            view.expanded.insert("reasoning-live".into());
            assert_eq!(
                view.activity_labels("turn", cx).unwrap(),
                ["Thought for 0s", "Check the sum"]
            );
        });
    }

    /// S05: `thread/tokenUsage/updated`, streamed reasoning deltas, the local thinking display
    /// and the compaction lifecycle, in the order the 0.164 app-server sent them live.
    #[gpui::test]
    fn context_status_reasoning_stream_and_compaction(cx: &mut gpui::TestAppContext) {
        let thread: Thread = serde_json::from_value(serde_json::json!({
            "id": "ctx", "preview": "", "modelProvider": "test", "cwd": "/tmp",
            "createdAt": 0, "updatedAt": 0, "status": {"type": "idle"},
            "turns": [{"id": "turn", "items": [], "status": "inProgress"}]
        }))
        .unwrap();
        let composer = cx.new(|_| gpui::EmptyView).into();
        let view = cx.new(|_| {
            ThreadView::new(
                thread,
                Clock {
                    utc_offset: 0,
                    pinned_now: Some(0),
                    elapsed_since: None,
                },
                composer,
            )
        });
        let send = |view: &mut ThreadView, method: &str, params: Value, cx: &mut Context<_>| {
            let mut params = params;
            params["threadId"] = "ctx".into();
            params["turnId"] = "turn".into();
            view.apply(
                &Event::Notification {
                    method: method.into(),
                    params,
                },
                cx,
            );
        };
        let reasoning =
            serde_json::json!({"type": "reasoning", "id": "rs", "summary": [], "content": []});
        view.update(cx, |view, cx| {
            assert_eq!(view.context_usage(), None);
            send(
                view,
                "thread/tokenUsage/updated",
                serde_json::json!({"tokenUsage": {
                    "total": {"totalTokens": 60411}, "last": {"totalTokens": 30697},
                    "modelContextWindow": 828400,
                }}),
                cx,
            );
            let usage = view.context_usage().unwrap();
            assert_eq!(
                (usage.used, usage.window, usage.percent()),
                (30697, 828400, 4)
            );

            send(
                view,
                "item/started",
                serde_json::json!({"item": reasoning}),
                cx,
            );
            assert_eq!(view.activity_labels("turn", cx).unwrap(), ["Thinking"]);
            send(
                view,
                "item/reasoning/summaryPartAdded",
                serde_json::json!({"itemId": "rs", "summaryIndex": 0}),
                cx,
            );
            for delta in ["**Reviewing task**", "\n\nAdding 17 and 23."] {
                send(
                    view,
                    "item/reasoning/summaryTextDelta",
                    serde_json::json!({"itemId": "rs", "summaryIndex": 0, "delta": delta}),
                    cx,
                );
            }
            send(
                view,
                "item/reasoning/textDelta",
                serde_json::json!({"itemId": "rs", "contentIndex": 0, "delta": "raw steps"}),
                cx,
            );
            // The streaming summary shows under `Thinking` without its heading.
            assert_eq!(
                view.activity_labels("turn", cx).unwrap(),
                ["Thinking", "Adding 17 and 23."]
            );
            cx.set_global(ReasoningVisibility {
                hide: false,
                raw: true,
            });
            assert_eq!(
                view.activity_labels("turn", cx).unwrap(),
                ["Thinking", "raw steps"]
            );
            cx.set_global(ReasoningVisibility {
                hide: true,
                raw: false,
            });
            assert_eq!(
                view.activity_labels("turn", cx).unwrap(),
                Vec::<String>::new()
            );
            cx.set_global(ReasoningVisibility::default());

            // Completion keeps the streamed text: the completed item's own summary wins.
            let done = serde_json::json!({"type": "reasoning", "id": "rs",
                "summary": ["**Reviewing task**\n\nAdding 17 and 23."], "content": []});
            send(
                view,
                "item/completed",
                serde_json::json!({"item": done}),
                cx,
            );
            assert_eq!(
                view.activity_labels("turn", cx).unwrap(),
                ["Thought for 0s"]
            );

            // An automatic compaction, then one the user asked for.
            let compaction =
                |id: &str| serde_json::json!({"item": {"type": "contextCompaction", "id": id}});
            send(view, "item/started", compaction("auto"), cx);
            assert_eq!(
                view.activity_labels("turn", cx).unwrap(),
                ["Thought for 0s", "Compacting context"]
            );
            send(view, "item/completed", compaction("auto"), cx);
            view.expect_manual_compaction();
            send(view, "item/started", compaction("manual"), cx);
            send(view, "item/completed", compaction("manual"), cx);
            assert_eq!(
                view.activity_labels("turn", cx).unwrap(),
                [
                    "Thought for 0s",
                    "Context automatically compacted",
                    "Context compacted"
                ]
            );
            // A compaction whose turn ended before its completion is interrupted.
            send(view, "item/started", compaction("cut"), cx);
            send(
                view,
                "turn/completed",
                serde_json::json!({"turn": {"id": "turn", "items": [], "status": "interrupted"}}),
                cx,
            );
            assert_eq!(
                view.activity_labels("turn", cx).unwrap().last().unwrap(),
                "Compaction interrupted"
            );
        });
    }

    #[gpui::test]
    fn running_time_keeps_the_first_notification_without_inventing_a_timestamp(
        cx: &mut gpui::TestAppContext,
    ) {
        let thread: Thread = serde_json::from_value(serde_json::json!({
            "id": "timing", "preview": "", "modelProvider": "test",
            "cwd": "/tmp/timing", "createdAt": 0, "updatedAt": 0,
            "status": {"type": "idle"}, "turns": [],
        }))
        .unwrap();
        let composer = cx.new(|_| gpui::EmptyView).into();
        let view = cx.new(|_| {
            ThreadView::new(
                thread,
                Clock {
                    utc_offset: 0,
                    pinned_now: Some(100),
                    elapsed_since: None,
                },
                composer,
            )
        });
        let event = |status: &str| Event::Notification {
            method: if status == "inProgress" {
                "turn/started"
            } else {
                "turn/completed"
            }
            .into(),
            params: serde_json::json!({
                "threadId": "timing",
                "turn": {"id": "turn", "items": [], "status": status, "error": null},
            }),
        };
        view.update(cx, |view, cx| view.apply(&event("inProgress"), cx));
        let start = view.read_with(cx, |view, _| view.running_since["turn"]);
        cx.executor().advance_clock(Duration::from_secs(1));
        view.update(cx, |view, cx| view.apply(&event("inProgress"), cx));
        view.read_with(cx, |view, _| {
            assert_eq!(view.running_since["turn"], start);
            assert_eq!(
                view.running_seconds(&view.turns[0], start + Duration::from_secs(1)),
                1
            );
            assert_eq!(view.turns[0].started_at, None);
        });
        // `Worked for` stops when the final answer's first text arrives.
        let item = |method: &str, params: serde_json::Value| Event::Notification {
            method: method.into(),
            params,
        };
        view.update(cx, |view, cx| {
            view.apply(
                &item(
                    "item/started",
                    serde_json::json!({"threadId": "timing", "turnId": "turn", "item": {
                        "type": "agentMessage", "id": "answer", "text": "",
                        "phase": "final_answer",
                    }}),
                ),
                cx,
            );
            let delta = item(
                "item/agentMessage/delta",
                serde_json::json!({"threadId": "timing", "turnId": "turn",
                    "itemId": "answer", "delta": "Done"}),
            );
            view.apply(&delta, cx);
        });
        cx.executor().advance_clock(Duration::from_secs(5));
        view.read_with(cx, |view, _| assert_eq!(view.answer_secs["turn"], 1));
        view.update(cx, |view, cx| view.apply(&event("completed"), cx));
        view.read_with(cx, |view, _| {
            assert!(!view.running_since.contains_key("turn"));
            assert_eq!(view.answer_secs["turn"], 1);
        });
    }

    #[gpui::test]
    fn strict_review_notice_shows_until_its_turn_ends(cx: &mut gpui::TestAppContext) {
        let thread: Thread = serde_json::from_value(serde_json::json!({
            "id": "strict", "preview": "", "modelProvider": "test",
            "cwd": "/tmp/strict", "createdAt": 0, "updatedAt": 0,
            "status": {"type": "idle"}, "turns": [],
        }))
        .unwrap();
        cx.update(|cx| cx.set_global(theme::Theme::dark()));
        let composer = cx.new(|_| gpui::EmptyView).into();
        let clock = Clock {
            utc_offset: 0,
            pinned_now: Some(100),
            elapsed_since: None,
        };
        let view = cx.new(|_| ThreadView::new(thread, clock, composer));
        let event = |method: &str, params: serde_json::Value| Event::Notification {
            method: method.into(),
            params,
        };
        let turn = |status: &str| {
            serde_json::json!({"threadId": "strict",
                "turn": {"id": "turn", "items": [], "status": status, "error": null}})
        };
        let strict = serde_json::json!({"threadId": "strict", "turnId": "turn",
            "startedAtMs": 1});
        let notices = |view: &mut ThreadView, cx: &mut Context<ThreadView>| {
            view.turn_notices(&view.turns[0], cx).len()
        };
        view.update(cx, |view, cx| {
            view.apply(&event("turn/started", turn("inProgress")), cx);
            assert_eq!(notices(view, cx), 0);
            // A second notice in the same turn keeps one line, as the original folds them.
            for _ in 0..2 {
                view.apply(
                    &event("autoApprovalReview/strictReviewRequired", strict.clone()),
                    cx,
                );
            }
            assert_eq!(notices(view, cx), 1);
            view.apply(&event("turn/completed", turn("completed")), cx);
            assert_eq!(notices(view, cx), 0);
        });
    }

    #[test]
    fn clock_keeps_live_fixed_and_elapsed_time() {
        let wall_now = || {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs() as i64
        };
        let mut clock = Clock {
            utc_offset: -25_200,
            pinned_now: None,
            elapsed_since: None,
        };
        let before = wall_now();
        let live = clock.now();
        assert!((before..=wall_now()).contains(&live));
        clock.pinned_now = Some(1_792_083_600);
        assert_eq!(clock.now(), 1_792_083_600);
        let origin = Instant::now() - Duration::from_millis(1234);
        clock.elapsed_since = Some(origin);
        let before = origin.elapsed().as_secs() as i64;
        let elapsed = clock.now() - 1_792_083_600;
        assert!((before..=origin.elapsed().as_secs() as i64).contains(&elapsed));
        assert!(elapsed >= 1);
    }

    #[test]
    fn find_ranges_preserve_unicode_offsets_and_nonoverlapping_matches() {
        assert_eq!(find_ranges("İİ", "i", 250), (vec![0..2, 2..4], 2));
        assert_eq!(find_ranges("éÉ", "é", 250), (vec![0..2, 2..4], 2));
        assert_eq!(find_ranges("aaaa", "aa", 250), (vec![0..2, 2..4], 2));
        assert_eq!(find_ranges("text", "", 250), (vec![], 0));
    }

    #[test]
    fn find_caps_navigation_without_losing_total_count() {
        let (ranges, total) = find_ranges(&"x".repeat(251), "x", 250);
        assert_eq!(total, 251);
        assert_eq!(ranges.len(), 250);
        assert_eq!(ranges.last(), Some(&(249..250)));
    }

    #[test]
    fn far_turns_lie_past_half_a_viewport() {
        let (view, h) = (px(800.), px(100.));
        assert!(!far(px(0.), h, view));
        assert!(!far(px(-500.), h, view));
        assert!(far(px(-501.), h, view));
        assert!(!far(px(1200.), h, view));
        assert!(far(px(1201.), h, view));
    }

    /// The branch summary card sits above the turns in their column: each turn keeps its own
    /// saved height, so a stand-in is as tall as the turn it replaces.
    #[gpui::test]
    fn laid_out_turns_skip_the_branch_summary(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| cx.set_global(theme::Theme::dark()));
        let turn = |id: &str, text: &str| {
            serde_json::json!({"id": id, "status": "completed", "items": [
                {"type": "agentMessage", "id": format!("{id}-a"), "text": text},
            ]})
        };
        let thread: Thread = serde_json::from_value(serde_json::json!({
            "id": "laid-out", "preview": "", "modelProvider": "test", "cwd": "/tmp",
            "createdAt": 0, "updatedAt": 0, "status": {"type": "idle"},
            "turns": [turn("a", "One."), turn("b", "One.\n\nTwo.\n\nThree."), turn("c", "Four.")]
        }))
        .unwrap();
        let composer = cx.new(|_| gpui::EmptyView).into();
        let window = cx.add_window(|_, _| {
            let clock = Clock {
                utc_offset: 0,
                pinned_now: Some(0),
                elapsed_since: None,
            };
            ThreadView::new(thread, clock, composer)
        });
        let heights = |cx: &mut gpui::TestAppContext, card: bool| {
            window
                .update(cx, |view, _, cx| {
                    view.set_git_repository(card.then(|| Ok(Default::default())), cx)
                })
                .unwrap();
            cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
                .unwrap();
            window
                .read_with(cx, |view, _| {
                    let laid_out = view.laid_out.borrow();
                    ["a", "b", "c"].map(|id| laid_out.turns[id].1)
                })
                .unwrap()
        };
        let plain = heights(cx, false);
        assert!(plain[1] > plain[0], "{plain:?}");
        assert_eq!(heights(cx, true), plain);
    }

    /// A new chat opened while its first turn runs (the first message and the reply rows are
    /// already there) starts at the top, so the first message stays in view (issue #1642).
    #[gpui::test]
    fn first_message_of_a_new_chat_stays_in_view(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| cx.set_global(theme::Theme::dark()));
        let mut items = vec![serde_json::json!({"type": "userMessage", "id": "hi",
            "content": [{"type": "text", "text": "hi"}]})];
        items.extend((0..13).map(|i| {
            serde_json::json!({"type": "agentMessage", "id": format!("m{i}"),
                "text": "A line of the reply.\n\nAnother paragraph.\n\nAnd one more."})
        }));
        let thread: Thread = serde_json::from_value(serde_json::json!({
            "id": "new", "preview": "", "modelProvider": "test", "cwd": "/tmp",
            "createdAt": 0, "updatedAt": 0, "status": {"type": "idle"},
            "turns": [{"id": "turn", "status": "inProgress", "items": items}]
        }))
        .unwrap();
        let composer = cx.new(|_| gpui::EmptyView).into();
        let window = cx.add_window(|_, _| {
            let clock = Clock {
                utc_offset: 0,
                pinned_now: Some(0),
                elapsed_since: None,
            };
            ThreadView::new(thread, clock, composer)
        });
        for _ in 0..2 {
            cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
                .unwrap();
        }
        window
            .read_with(cx, |view, _| {
                assert!(view.scroll.max_offset().y > px(0.), "content must overflow");
                assert_eq!(
                    view.scroll.offset().y,
                    px(0.),
                    "first message scrolled away"
                );
            })
            .unwrap();
    }

    /// refs/thread/dark@1280x832.png, top fade at device x 1792.., rows 88..: the pixels
    /// Chromium painted for `_MainContentTopFade`.
    #[test]
    fn gradient_matches_chromium_dither() {
        let s: Hsla = rgb(0x181818).into();
        let fade = |a: f32| Hsla { a, ..s };
        let stops = [
            (s, 0.),
            (fade(0.82), 0.1),
            (fade(0.48), 0.3),
            (fade(0.12), 0.6),
            (gpui::transparent_black(), 1.),
        ];
        let image = gradient_image(&stops, s, (1871., 80.), (0., 0.), false, true, 1.);
        let pixels = image.as_bytes(0).unwrap();
        let px = |x: usize, y: usize| pixels[(y * 1871 + x) * 4 + 2];
        let rows: Vec<String> = [96, 116, 131]
            .iter()
            .map(|&y| {
                (0..8)
                    .map(|i| px(1792 - 681 + i, y - 88).to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .collect();
        assert_eq!(
            rows,
            [
                "25,24,25,24,25,24,25,24",
                "24,23,24,24,24,23,24,24",
                "23,24,23,24,23,24,23,24"
            ]
        );
    }

    /// The translucent fade, as the GPUI layer shader takes it (straight color times alpha,
    /// rounded, then the compositor's 8-bit srcover), equals the fade baked over any opaque
    /// color: over the surface the old opaque image, over scrolled content that content faded.
    #[test]
    fn translucent_gradient_composites_like_the_baked_one() {
        let s: Hsla = rgb(0x181818).into();
        let fade = |a: f32| Hsla { a, ..s };
        let stops = [
            (s, 0.),
            (fade(0.82), 0.1),
            (fade(0.48), 0.3),
            (fade(0.12), 0.6),
            (gpui::transparent_black(), 1.),
        ];
        let layer = gradient_image(
            &stops,
            gpui::transparent_black(),
            (1871., 80.),
            (0., 0.),
            false,
            true,
            1.,
        );
        let layer = layer.as_bytes(0).unwrap();
        for under in [
            s,
            rgb(0x000000).into(),
            rgb(0xffffff).into(),
            rgb(0x3b8eea).into(),
        ] {
            let baked = gradient_image(&stops, under, (1871., 80.), (0., 0.), false, true, 1.);
            let u = Rgba::from(under);
            let u = [u.b, u.g, u.r].map(|v| (v * 255.).round() as u32);
            let composited: Vec<u8> = layer
                .chunks(4)
                .flat_map(|p| {
                    let a = u32::from(p[3]);
                    let f = |v: u8| f32::from(v) / 255.;
                    let rgb: [u32; 3] = std::array::from_fn(|k| {
                        let l = (f(p[k]) * f(p[3]) * 255.).round_ties_even() as u32;
                        let t = u[k] * (255 - a);
                        (l + ((t + ((t + 128) >> 8) + 128) >> 8)).min(255)
                    });
                    [rgb[0] as u8, rgb[1] as u8, rgb[2] as u8, 255]
                })
                .collect();
            assert!(composited == baked.as_bytes(0).unwrap(), "under {under:?}");
        }
    }

    #[test]
    fn gradient_overlay_preserves_transparency_and_distinct_cache_entries() {
        let stops = [(gpui::white(), 0.), (gpui::white().opacity(0.), 1.)];
        let transparent = gradient_image(
            &stops,
            gpui::transparent_black(),
            (1., 2.),
            (0., 0.),
            false,
            true,
            1.,
        );
        let opaque = gradient_image(&stops, gpui::black(), (1., 2.), (0., 0.), false, true, 1.);
        let transparent = transparent.as_bytes(0).unwrap();
        let opaque = opaque.as_bytes(0).unwrap();
        assert_eq!([transparent[3], transparent[7]], [191, 64]);
        assert_eq!([transparent[0], transparent[4]], [255, 255]);
        assert_eq!([opaque[3], opaque[7]], [255, 255]);
    }

    #[test]
    fn transparent_gradient_preserves_background_color_channels() {
        let clear = gpui::transparent_black();
        let image = gradient_image(
            &[(clear, 0.), (clear, 1.)],
            rgb(0x123456).into(),
            (1., 1.),
            (0., 0.),
            false,
            true,
            1.,
        );
        assert_eq!(image.as_bytes(0).unwrap(), &[0x56, 0x34, 0x12, 0xff]);
    }

    #[test]
    fn changing_fade_origins_releases_old_images() {
        let color = gpui::rgb(0x102030).into();
        let stops = [(color, 0.), (gpui::transparent_black(), 1.)];
        let first = gradient_image(&stops, color, (2., 2.), (0., 0.), false, true, 1.);
        let weak = Arc::downgrade(&first);
        drop(first);
        for offset in 1..=MAX_GRADIENT_IMAGES {
            drop(gradient_image(
                &stops,
                color,
                (2., 2.),
                (0., offset as f32),
                false,
                true,
                1.,
            ));
        }
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn formats_times() {
        // 2026-10-14 21:54:31 PDT, seen the next morning.
        let at = 1_792_040_071;
        assert_eq!(
            day_and_time(at, at + 36_000, -25_200),
            ("Yesterday".into(), " 9:54 PM".into())
        );
        assert_eq!(day_and_time(at, at + 3 * 86_400, -25_200).0, "Wednesday");
        assert_eq!(
            day_and_time(at, at + 8 * 86_400, -25_200),
            ("Wed, Oct 14".into(), " at 9:54 PM".into())
        );
        assert_eq!(
            day_and_time(at, at + 400 * 86_400, -25_200).0,
            "Oct 14, 2026"
        );
        assert_eq!(duration(17), "17s");
    }

    #[test]
    fn separators_follow_original_gaps() {
        let turn = |started: i64, completed: i64| -> Turn {
            serde_json::from_value(serde_json::json!({
                "id": started.to_string(), "status": "completed",
                "startedAt": started, "completedAt": completed, "items": [
                    {"type": "userMessage", "id": "u", "content": []},
                    {"type": "agentMessage", "id": "a", "text": "ok"}
                ]
            }))
            .unwrap()
        };
        let now = 100_000;
        // A fresh thread: no separator at all (issue #1108).
        let fresh = [turn(now - 120, now - 100), turn(now - 60, now - 30)];
        assert_eq!(separators(&fresh, now), [None, None]);
        // First send over an hour old; a send an hour after the answer; an answer
        // over ten minutes after the previous answer is not a gap (a send sits between).
        let old = [
            turn(10_000, 10_030),
            turn(10_030 + 3_601, 10_030 + 3_700),
            turn(13_731, 13_731 + 700),
        ];
        assert_eq!(separators(&old, now), [Some(10_000), Some(13_631), None]);
    }

    #[test]
    fn terminal_labels_preserve_parsed_shell_escapes() {
        let command = r#"/bin/zsh -lc "printf '\\033[31mred\\033[0m'""#;
        let actions = [CommandAction {
            kind: "unknown".into(),
            command: r"printf '\033[31mred\033[0m'".into(),
            name: None,
            path: None,
        }];
        assert_eq!(shell_command(command, &actions), actions[0].command);
        assert_eq!(
            shell_command(r#"/bin/zsh -lc "python3 -c 'print(2)'""#, &[]),
            "python3 -c 'print(2)'"
        );
    }
    /// refs of the interactive terminal state (original Codex, 1280x832 dark): the composer
    /// gradient above a docked 280 px panel, device x 720.. and 1200.., rows 804..812.
    #[test]
    fn untiled_gradient_matches_chromium_beside_a_docked_panel() {
        let s: Hsla = rgb(0x181818).into();
        let image = gradient_image(
            &[(s, 0.), (gpui::transparent_black(), 1.)],
            s,
            (935.5, 32.),
            (0., 358.),
            true,
            false,
            2.,
        );
        let pixels = image.as_bytes(0).unwrap();
        let rows: Vec<String> = (0..8)
            .map(|y| {
                (39..55)
                    .map(|x| format!("{}", pixels[(y * 1871 + x) * 4 + 2]))
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .collect();
        assert_eq!(
            rows,
            [
                "25,24,24,24,25,24,24,24,25,24,24,24,25,24,24,24",
                "24,24,23,24,24,24,23,24,24,24,23,24,24,24,23,24",
                "24,24,24,24,24,24,24,24,24,24,24,24,24,24,24,24",
                "24,24,24,24,24,24,24,24,24,24,24,24,24,24,24,24",
                "24,23,24,23,24,23,24,23,24,23,24,23,24,23,24,23",
                "24,24,24,24,24,24,24,24,24,24,24,24,24,24,24,24",
                "25,24,25,24,25,24,25,24,25,24,25,24,25,24,25,24",
                "24,24,24,24,24,24,24,24,24,24,24,24,24,24,24,24",
            ]
        );
        // Columns still wrap at the 510 px tile width (device x 1200.., image column 519..).
        let wrapped: Vec<String> = (0..2)
            .map(|y| {
                (519..535)
                    .map(|x| format!("{}", pixels[(y * 1871 + x) * 4 + 2]))
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .collect();
        assert_eq!(
            wrapped,
            [
                "24,24,25,24,24,24,25,24,24,24,25,24,24,24,25,24",
                "23,24,24,24,23,24,24,24,23,24,24,24,23,24,24,24",
            ]
        );
    }
}
