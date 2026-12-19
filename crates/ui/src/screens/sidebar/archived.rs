//! `Show` ▸ `Archived chats` (26.1120 `recents-show-archived`): the Recents section, headed
//! `Archived`, lists `thread/list` with `archived: true`, newest first. Each row opens its chat
//! and has an `Unarchive` button. The choice is not saved, as in the original.
use super::*;

/// The original's `maxItems`: rows shown before `Show more`.
const ARCHIVED_PAGE: usize = 50;

/// A row's `Unarchive {title}`: `thread/unarchive` on that thread (its id). The app answers
/// with [`HomeSidebar::unarchived`].
#[derive(Clone, PartialEq, Action)]
#[action(namespace = sidebar, no_json)]
pub struct UnarchiveThread(pub String);

pub(super) struct ArchivedRecents {
    /// `(thread id, row label)`; `None` while `thread/list` runs.
    threads: Option<anyhow::Result<Vec<(String, SharedString)>>>,
    /// Rows whose `thread/unarchive` is in flight: their button shows the spinner.
    restoring: HashSet<String>,
    expanded: bool,
    _load: gpui::Task<()>,
}

impl HomeSidebar {
    pub(super) fn toggle_archived(&mut self, cx: &mut Context<Self>) {
        self.archived = match self.archived.take() {
            Some(_) => None,
            None => Some(ArchivedRecents {
                threads: None,
                restoring: HashSet::new(),
                expanded: false,
                _load: load(cx),
            }),
        };
        cx.notify();
    }

    /// The app's answer to [`UnarchiveThread`]: the row leaves the list once its chat is back.
    pub fn unarchived(&mut self, id: &str, ok: bool, cx: &mut Context<Self>) {
        if let Some(archived) = &mut self.archived {
            archived.restoring.remove(id);
            if ok && let Some(Ok(threads)) = &mut archived.threads {
                threads.retain(|(thread, _)| thread != id);
            }
            cx.notify();
        }
    }

    /// The archived view's rows or its loading, error or empty state; `None` while it is off.
    pub(super) fn archived_list(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let archived = self.archived.as_ref()?;
        let t = cx.theme();
        Some(match &archived.threads {
            None => div()
                .id("archived-loading")
                .role(gpui::Role::Status)
                .h(px(30.))
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(6.))
                .child(icon("sidebar-cmd-spinner", 16., t.text_secondary))
                .child(text(
                    "Loading archived chats…",
                    14.,
                    20.,
                    430.,
                    t.text_secondary,
                ))
                .into_any_element(),
            Some(Err(_)) => div()
                .id("retry-archived")
                .role(gpui::Role::Button)
                .aria_label("Retry")
                .h(px(30.))
                .px(px(8.))
                .flex()
                .items_center()
                .justify_between()
                .rounded(RADIUS_ROW)
                .cursor_pointer()
                .hover(|s| s.bg(t.ghost_hover))
                .child(text(
                    "Could not load archived chats",
                    14.,
                    20.,
                    430.,
                    t.text_secondary,
                ))
                .child(text("Retry", 14., 20., 430., t.text_tertiary))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.archived = None;
                    this.toggle_archived(cx);
                }))
                .into_any_element(),
            Some(Ok(threads)) if threads.is_empty() => div()
                .px(px(8.))
                .py(px(8.))
                .child(text("No archived chats", 14., 20., 430., t.text_secondary))
                .into_any_element(),
            Some(Ok(threads)) => {
                let shown = if archived.expanded {
                    threads.len()
                } else {
                    threads.len().min(ARCHIVED_PAGE)
                };
                let paging = (threads.len() > ARCHIVED_PAGE).then(|| {
                    let label = if archived.expanded {
                        "Show less"
                    } else {
                        "Show more"
                    };
                    div().py(px(4.)).flex().child(
                        self.paging_button("archived-paging".into(), label, window, cx)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(archived) = &mut this.archived {
                                    archived.expanded ^= true;
                                }
                                cx.notify();
                            })),
                    )
                });
                div()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .children(threads[..shown].iter().map(|(id, label)| {
                        let restoring = archived.restoring.contains(id);
                        archived_row(id, label.clone(), restoring, window, cx)
                    }))
                    .children(paging)
                    .into_any_element()
            }
        })
    }
}

fn load(cx: &mut Context<HomeSidebar>) -> gpui::Task<()> {
    let bridge = cx
        .try_global::<crate::screens::settings::AppServer>()
        .map(|server| server.0.clone());
    cx.spawn(async move |this, cx| {
        let threads = match bridge {
            Some(bridge) => archived_threads(&bridge, ARCHIVED_PAGE).await,
            None => Err(anyhow::anyhow!("no App Server")),
        };
        let threads = threads.map(|threads| {
            threads
                .iter()
                .map(|thread| {
                    let label = title(thread).trim().to_owned();
                    let label = if label.is_empty() {
                        "Untitled chat".into()
                    } else {
                        label.into()
                    };
                    (thread.id.clone(), label)
                })
                .collect()
        });
        this.update(cx, |this, cx| {
            if let Some(archived) = &mut this.archived {
                archived.threads = Some(threads);
                cx.notify();
            }
        })
        .ok();
    })
}

/// A Recents-style row: hover fill, the title clipped with the right fade, and on hover or
/// focus the `Unarchive` button (`w-[52px] pe-1.5 me-0.5` action slot, `min-w-[36px]` reserve).
fn archived_row(
    id: &str,
    label: SharedString,
    restoring: bool,
    window: &mut Window,
    cx: &mut Context<HomeSidebar>,
) -> Stateful<Div> {
    let group = SharedString::from(format!("archived-row-{id}"));
    let row_focus = focus::handle(group.clone(), 0, window, cx);
    let button_focus = focus::handle(SharedString::from(format!("unarchive-{id}")), 0, window, cx);
    let shown = restoring || row_focus.read(cx).handle.contains_focused(window, cx);
    let t = cx.theme();
    let (open, restore, selector) = (id.to_owned(), id.to_owned(), format!("unarchive-{id}"));
    let button = div()
        .id(SharedString::from(selector.clone()))
        .debug_selector(move || selector)
        .role(gpui::Role::Button)
        .aria_label(SharedString::from(format!("Unarchive {label}")))
        .size(px(20.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .opacity(if shown { 1. } else { 0. })
        .group_hover(group.clone(), |s| s.opacity(1.))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(crate::motion::ButtonVisual {
            glyph: icon(
                if restoring {
                    "sidebar-cmd-spinner"
                } else {
                    "sidebar-unarchive"
                },
                14.,
                t.text_tertiary,
            ),
            radius: px(6.),
            hover: t.ghost_hover,
            foreground: t.text.opacity(0.85),
            selected: false,
        })
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            if let Some(archived) = &mut this.archived
                && archived.restoring.insert(restore.clone())
            {
                window.dispatch_action(Box::new(UnarchiveThread(restore.clone())), cx);
                cx.notify();
            }
        }));
    focus::ring(
        div()
            .id(group.clone())
            .debug_selector({
                let group = group.clone();
                move || group.to_string()
            })
            .group(group.clone())
            .role(gpui::Role::Button)
            .aria_label(label.clone())
            .relative()
            .tab_group()
            .h(px(30.))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .opacity(0.)
                    .group_hover(group.clone(), |s| s.opacity(1.))
                    .child(shapes::decoration(shapes::Decoration {
                        radius: Corners::all(RADIUS_ROW),
                        corner: shapes::Corner::Squircle,
                        fill: Some(t.ghost_hover),
                        ..Default::default()
                    })),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(5.))
                    .right(px(if shown { 47. } else { 8. }))
                    .group_hover(group.clone(), |s| s.right(px(47.)))
                    .h(px(20.))
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .pl(px(8.))
                            .overflow_hidden()
                            .layer()
                            .child(text(label, 14., 20., 430., t.text_default_nav))
                            .child(shapes::x_fade(px(8.), px(16.))),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .right(px(2.))
                    .h_full()
                    .w(px(52.))
                    .pr(px(6.))
                    .flex()
                    .items_center()
                    .justify_end()
                    .child(focus::ring(
                        button,
                        &button_focus,
                        Theme::RADIUS_FULL,
                        px(1.),
                        cx,
                    )),
            ),
        &row_focus,
        RADIUS_ROW,
        px(0.),
        cx,
    )
    .on_click(cx.listener(move |_, _, _, cx| cx.emit(OpenThread(open.clone()))))
}
