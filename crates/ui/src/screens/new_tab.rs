//! The side panel's `New tab` page (the original's `thread-side-panel-new-tab`): `Tools`
//! that open a tab, `Recents`, the workspace's recently opened files, and `Suggested`, the
//! chat's output artifacts.

use crate::{
    icon::icon,
    icon_button,
    screens::{
        settings::keyboard_shortcuts::shortcut_label,
        thread::view::menu::{ContextMenu, Item},
    },
    text,
};
use gpui::{
    Bounds, Context, EventEmitter, Hsla, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Pixels, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, canvas, div, prelude::FluentBuilder as _, px,
};
use theme::{ActiveTheme as _, Theme};

/// The original's `Suggested` cap (`loadArtifactSuggestions` keeps 24).
pub const SUGGESTED: usize = 24;

/// `/tmp/x` as macOS canonicalizes it (`/private/tmp/x`), so one project is one path
/// whichever form a server or a link wrote. Other platforms have no such aliases.
pub fn canonical_path(path: &str) -> String {
    if cfg!(target_os = "macos") {
        macos_alias(path)
    } else {
        path.to_owned()
    }
}

fn macos_alias(path: &str) -> String {
    for dir in ["/tmp", "/var", "/etc"] {
        if path
            .strip_prefix(dir)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        {
            return format!("/private{path}");
        }
    }
    path.to_owned()
}

/// The chat's output artifacts as absolute paths, newest turn first: saved generated images
/// and the links in a completed turn's answer to documents (the original's turn artifacts).
/// shortcut: no output citations or websites; add them when the app parses those.
pub fn output_artifacts(turns: &[bridge::types::Turn], cwd: &str) -> Vec<String> {
    use bridge::types::{ThreadItem, TurnStatus};
    use pulldown_cmark::{Event, Parser, Tag};
    let root = std::path::Path::new(cwd);
    let mut paths: Vec<String> = Vec::new();
    for turn in turns.iter().rev() {
        let images = turn.items.iter().filter_map(|item| match item {
            ThreadItem::ImageGeneration {
                saved_path: Some(path),
                ..
            } => Some(path.clone()),
            _ => None,
        });
        let answer = turn
            .items
            .iter()
            .rev()
            .find_map(|item| match item {
                ThreadItem::AgentMessage { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .filter(|_| turn.status == TurnStatus::Completed)
            .unwrap_or_default();
        let documents = Parser::new(answer)
            .filter_map(|event| match event {
                Event::Start(Tag::Link { dest_url, .. }) if !dest_url.contains("://") => {
                    // `path:12` cites a line.
                    let dest = dest_url
                        .rsplit_once(':')
                        .filter(|(_, line)| line.parse::<u32>().is_ok())
                        .map_or(&*dest_url, |(path, _)| path);
                    let ext = std::path::Path::new(dest).extension()?.to_str()?;
                    ["docx", "pdf", "tex", "pptx", "xlsx"]
                        .contains(&ext.to_ascii_lowercase().as_str())
                        .then(|| dest.to_owned())
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        for path in images.chain(documents) {
            let path = root.join(path);
            // The original leaves out the agent's scratch folders.
            if [".codex_scratch", "work"]
                .iter()
                .any(|dir| path.starts_with(root.join(dir)))
            {
                continue;
            }
            // `join` uses `\` on Windows; keep one separator on every platform.
            let path = canonical_path(&path.to_string_lossy().replace('\\', "/"));
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
    }
    paths
}

/// A `Suggested` row's icon and the original's `threadWorkspace.newTab.artifact.fileType`.
fn file_type(path: &str) -> (&'static str, &'static str) {
    let ext = std::path::Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ext.as_str() {
        "pdf" => ("summary-create-document", "PDF"),
        "docx" | "tex" => ("summary-create-document", "Document"),
        "pptx" => ("summary-create-presentation", "Presentation"),
        "xlsx" => ("summary-create-spreadsheet", "Spreadsheet"),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" => ("diff-file-image", "Image"),
        _ => ("side-tab-file", "File"),
    }
}

/// What a row of the page opens; the app replaces the `New tab` tab with it.
#[derive(Clone, Debug, PartialEq)]
pub enum NewTabPick {
    /// `Files`: the workspace's `Open file` tab.
    Files,
    Changes,
    /// The interactive terminal as a side tab.
    Terminal,
    /// `Terminal options` ▸ `Open bottom terminal`.
    BottomTerminal,
    Browser,
    /// `Side chat`: the current chat forked into a side chat.
    SideChat,
    /// A recent file, relative to the workspace.
    File(String),
}

pub struct NewTabPage {
    /// `Files` shows only for a local thread with a workspace.
    files: bool,
    /// `Changes` shows only when the thread has a diff.
    changes: bool,
    /// The original hides `Terminal options` while the bottom terminal is open.
    bottom_open: bool,
    recents: Vec<String>,
    /// The chat's output artifacts that exist, absolute ([`output_artifacts`]).
    suggested: Vec<String>,
    /// The page's content box: the original's `@container`, two columns from `@md`.
    width: Pixels,
    options: Bounds<Pixels>,
    menu: Option<ContextMenu>,
}

impl EventEmitter<NewTabPick> for NewTabPage {}

/// `px-panel`: the Electron window's `--padding-panel-base`, `calc(var(--spacing) * 5)`.
const PADDING: f32 = 20.;
/// Tailwind's `@md` container width (28 rem).
const TWO_COLUMNS: f32 = 448.;

impl NewTabPage {
    pub fn new(
        files: bool,
        changes: bool,
        bottom_open: bool,
        recents: Vec<String>,
        suggested: Vec<String>,
    ) -> Self {
        Self {
            files,
            changes,
            bottom_open,
            recents,
            suggested,
            width: px(0.),
            options: Bounds::default(),
            menu: None,
        }
    }

    /// `text-sm font-medium text-default`.
    fn heading(label: &'static str, cx: &Context<Self>) -> impl IntoElement {
        text(label, 13., 18.5714, 500., cx.theme().text)
    }

    /// The original's `X` row: a `min-h-10` button on a `bg-primary-soft-alpha` pill, with
    /// its shortcut as a `kbd` chip and an optional trailing action beside the button.
    fn row(
        &self,
        id: SharedString,
        glyph: &'static str,
        label: SharedString,
        shortcut: Option<String>,
        pick: NewTabPick,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let t = cx.theme();
        let chip = shortcut.map(|keys| {
            div().ml_auto().flex_none().pl(px(8.)).child(
                text(keys, 12., 12., 400., t.text_secondary)
                    .px(px(6.))
                    .py(px(2.))
                    .rounded(Theme::RADIUS_MD)
                    .bg(t.text_secondary.opacity(0.1)),
            )
        });
        div()
            .id(id.clone())
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .rounded(Theme::RADIUS_MD)
            .bg(t.primary_soft_alpha)
            .hover(|s| s.bg(t.ghost_hover))
            .child(
                div()
                    .id(SharedString::from(format!("{id}-button")))
                    .debug_selector({
                        let id = id.to_string();
                        move || id
                    })
                    .role(gpui::Role::Button)
                    .aria_label(label.clone())
                    .min_h(px(40.))
                    .flex_1()
                    .min_w_0()
                    .px(px(10.))
                    .py(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(pick.clone())))
                    .child(icon(glyph, 16., t.text_secondary).flex_none())
                    .child(text(label, 13., 18.5714, 400., t.text).flex_1().truncate())
                    .children(chip),
            )
    }

    /// The original's `Suggested` row: a `h-9 w-11` icon, then the name over its file type.
    fn suggestion(&self, ix: usize, path: &str, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let (glyph, kind) = file_type(path);
        let name = std::path::Path::new(path).file_name().map_or_else(
            || path.to_owned(),
            |name| name.to_string_lossy().into_owned(),
        );
        let pick = NewTabPick::File(path.to_owned());
        div()
            .id(("new-tab-suggested", ix))
            .role(gpui::Role::Button)
            .aria_label(SharedString::from(name.clone()))
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(12.))
            .py(px(8.))
            .rounded(Theme::RADIUS_LG)
            .cursor_pointer()
            .hover(|s| s.bg(t.ghost_hover))
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(pick.clone())))
            .child(
                div()
                    .flex_none()
                    .h(px(36.))
                    .w(px(44.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(glyph, 16., t.text_secondary)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(text(name, 13., 20., 400., t.text).truncate())
                    .child(text(kind, 11., 16., 400., t.text_tertiary).truncate()),
            )
    }

    /// `Terminal options`: a ghost toolbar `…` button whose menu holds `Open bottom terminal`.
    fn terminal_options(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        let entity = cx.entity();
        icon_button(
            "new-tab-terminal-options",
            icon("thread-chat-actions", 16., t.text_tertiary),
            &t,
        )
        .relative()
        .role(gpui::Role::Button)
        .aria_label("Terminal options")
        .when(self.menu.is_some(), |d| d.bg(t.ghost_hover))
        .on_click(cx.listener(|this, _, window, cx| {
            cx.stop_propagation();
            if this.menu.take().is_none() {
                let items = vec![Item {
                    icon: Some(include_bytes!(
                        "../../../../assets/icons/thread-terminal.svg"
                    )),
                    accelerator: shortcut_label("toggleBottomPanel", cx).map(Into::into),
                    ..Item::new("open-bottom-terminal", "Open bottom terminal", true)
                }];
                this.menu = Some(ContextMenu::app_dropdown(
                    items,
                    String::new(),
                    this.options,
                    window,
                    cx,
                ));
            }
            cx.notify();
        }))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, (), _, cx| entity.update(cx, |page, _| page.options = bounds),
            )
            .absolute()
            .inset_0(),
        )
    }
}

impl Render for NewTabPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme().clone();
        // The original's action order (files, side chat, browser, review, terminal), rows with
        // a shortcut first. `New page` needs Pages, which the app does not have.
        let mut tools = vec![
            (
                "new-tab-files",
                "navigation-files",
                "Files",
                shortcut_label("searchFiles", cx),
                NewTabPick::Files,
            ),
            (
                "new-tab-side-chat",
                "new-tab-side-chat",
                "Side chat",
                shortcut_label("openSideChat", cx),
                NewTabPick::SideChat,
            ),
            (
                "new-tab-browser",
                "project-marker-globe",
                "Browser",
                shortcut_label("openBrowserTab", cx),
                NewTabPick::Browser,
            ),
            (
                "new-tab-changes",
                "diff-word-changes",
                "Changes",
                shortcut_label("openReviewTab", cx),
                NewTabPick::Changes,
            ),
            (
                "new-tab-terminal",
                "thread-terminal",
                "Terminal",
                shortcut_label("toggleTerminal", cx),
                NewTabPick::Terminal,
            ),
        ];
        tools.retain(|tool| match tool.4 {
            NewTabPick::Files => self.files,
            NewTabPick::Changes => self.changes,
            _ => true,
        });
        tools.sort_by_key(|tool| tool.3.is_none());
        let tools: Vec<_> = tools
            .into_iter()
            .map(|(id, glyph, label, shortcut, pick)| {
                let terminal = pick == NewTabPick::Terminal && !self.bottom_open;
                self.row(id.into(), glyph, label.into(), shortcut, pick, cx)
                    .when(self.menu.is_some() && terminal, |d| d.bg(t.ghost_hover))
                    .when(terminal, |d| d.child(self.terminal_options(cx)))
            })
            .collect();
        let recents: Vec<_> = self
            .recents
            .clone()
            .into_iter()
            .enumerate()
            .map(|(ix, path)| {
                self.row(
                    format!("new-tab-recent-{ix}").into(),
                    "navigation-files",
                    path.clone().into(),
                    None,
                    NewTabPick::File(path),
                    cx,
                )
            })
            .collect();
        let columns = if self.width >= px(TWO_COLUMNS) { 2 } else { 1 };
        let section = |heading, rows: Vec<_>| {
            div().flex().flex_col().gap(px(16.)).child(heading).child(
                div()
                    .grid()
                    .grid_cols(columns)
                    .gap_x(px(16.))
                    .gap_y(px(4.))
                    .children(rows),
            )
        };
        let entity = cx.entity();
        // `bg-surface-canvas`: `color-mix(in srgb, var(--color-surface) 98%, black)`, which
        // scales every sRGB channel and so the HSL lightness alone.
        let canvas_bg = Hsla {
            l: t.surface.l * 0.98,
            ..t.surface
        };
        div()
            .id("new-tab-page")
            .relative()
            .size_full()
            .overflow_y_scroll()
            .bg(canvas_bg)
            .px(px(PADDING))
            .py(px(32.))
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, (), _, cx| {
                        let width = bounds.size.width - px(2. * PADDING);
                        entity.update(cx, |page, cx| {
                            if page.width != width {
                                page.width = width;
                                cx.notify();
                            }
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(
                div()
                    .mx_auto()
                    .w_full()
                    .max_w(px(768.))
                    .flex()
                    .flex_col()
                    .gap(px(40.))
                    .child(section(Self::heading("Tools", cx), tools))
                    .when(!recents.is_empty(), |d| {
                        d.child(section(Self::heading("Recents", cx), recents))
                    })
                    .when(!self.suggested.is_empty(), |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(12.))
                                .child(text("Suggested", 13., 18.5714, 500., t.text_secondary))
                                .children(self.suggested.iter().enumerate().map(|(ix, path)| {
                                    // `divide-y divide-border-subtle`
                                    div()
                                        .when(ix > 0, |d| d.border_t_1())
                                        .border_color(t.border_subtle)
                                        .child(self.suggestion(ix, path, cx))
                                })),
                        )
                    }),
            )
            .children(self.menu.as_ref().map(|menu| {
                menu.overlay(
                    "new-tab-terminal-menu",
                    "Terminal options",
                    |page: &mut Self| &mut page.menu,
                    |page, _, _, _, cx| {
                        page.bottom_open = true;
                        cx.emit(NewTabPick::BottomTerminal)
                    },
                    window,
                    cx,
                )
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::{macos_alias, output_artifacts};

    #[test]
    fn macos_alias_maps_only_the_symlinked_roots() {
        assert_eq!(macos_alias("/tmp/p/a.pdf"), "/private/tmp/p/a.pdf");
        assert_eq!(macos_alias("/var"), "/private/var");
        assert_eq!(macos_alias("/private/tmp/p"), "/private/tmp/p");
        assert_eq!(macos_alias("/tmpfoo/p"), "/tmpfoo/p");
        assert_eq!(macos_alias("/repo/tmp/p"), "/repo/tmp/p");
    }

    #[test]
    fn output_artifacts_list_new_turns_first_and_skip_sources() {
        let turns: Vec<bridge::types::Turn> = serde_json::from_value(serde_json::json!([
            {"id": "1", "status": "completed", "items": [
                {"type": "agentMessage", "id": "a", "text": "[Report](report.pdf) and [deck](/abs/deck.pptx)"}
            ]},
            {"id": "2", "status": "completed", "items": [
                {"type": "imageGeneration", "id": "i", "status": "completed", "savedPath": "/abs/cat.png"},
                {"type": "agentMessage", "id": "b", "text": "Earlier draft"},
                {"type": "agentMessage", "id": "c", "text": "[Code](src/main.rs) [Report](report.pdf:3) [tmp](work/x.pdf) [web](https://a.com/b.pdf)\n\n```\n[block](block.pdf)\n```"}
            ]},
            {"id": "3", "status": "inProgress", "items": [
                {"type": "agentMessage", "id": "d", "text": "[Pending](pending.pdf)"}
            ]}
        ]))
        .unwrap();
        assert_eq!(
            output_artifacts(&turns, "/repo"),
            ["/abs/cat.png", "/repo/report.pdf", "/abs/deck.pptx"]
        );
    }
}
