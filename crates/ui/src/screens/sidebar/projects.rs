use super::*;

/// A project row menu item that acts on the sidebar's own state; `Edit`, `Move up` and
/// `Remove project` go through [`super::ProjectAction`].
#[derive(Clone, PartialEq)]
pub enum ProjectCommand {
    /// `Pin` (`true`) or `Unpin`: the global state's `pinned-project-ids`.
    Pin(bool),
    MarkRead,
    Archive,
    Arrange {
        paused: bool,
        target: Option<String>,
    },
}

#[derive(Clone, PartialEq, Action)]
#[action(namespace = sidebar, no_json)]
pub struct ProjectMenuAction {
    pub project: String,
    pub command: ProjectCommand,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PausedProject {
    pub id: SharedString,
    pub label: SharedString,
    pub root: Option<SharedString>,
}

#[derive(Clone)]
struct ProjectDrag {
    id: SharedString,
    label: SharedString,
    index: usize,
    paused: bool,
}

impl Render for ProjectDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(9.))
            .h(px(28.))
            .rounded(px(8.))
            .bg(t.background_accent)
            .border_1()
            .border_color(t.border)
            .child(icon("folder", 14., t.text_secondary))
            .child(
                text(self.label.clone(), 13., 18., 430., t.text)
                    .max_w(px(200.))
                    .truncate(),
            )
    }
}

fn dispatch_move(
    id: &str,
    paused: bool,
    target: Option<String>,
    window: &mut Window,
    cx: &mut App,
) {
    window.dispatch_action(
        Box::new(ProjectMenuAction {
            project: id.to_owned(),
            command: ProjectCommand::Arrange { paused, target },
        }),
        cx,
    );
}

pub(super) fn movable(
    row: Stateful<Div>,
    id: SharedString,
    label: SharedString,
    index: usize,
    paused: bool,
) -> Stateful<Div> {
    let drag = ProjectDrag {
        id: id.clone(),
        label,
        index,
        paused,
    };
    let target = id.clone();
    row.on_drag(drag, |drag: &ProjectDrag, _, _, cx| {
        cx.new(|_| drag.clone())
    })
    .drag_over::<ProjectDrag>(move |style, drag, _, cx| {
        if drag.id == id {
            return style;
        }
        let style = style.border_color(cx.theme().info_solid);
        if drag.paused == paused && drag.index < index {
            style.border_b_2()
        } else {
            style.border_t_2()
        }
    })
    .on_drop(move |drag: &ProjectDrag, window, cx| {
        if drag.id != target {
            dispatch_move(&drag.id, paused, Some(target.to_string()), window, cx);
        }
    })
}

pub(super) fn destination(row: Div, paused: bool) -> Div {
    row.drag_over::<ProjectDrag>(move |style, drag, _, cx| {
        if paused != drag.paused {
            style.bg(cx.theme().ghost_hover)
        } else {
            style
        }
    })
    .on_drop(move |drag: &ProjectDrag, window, cx| {
        if drag.paused != paused {
            dispatch_move(&drag.id, paused, None, window, cx);
        }
    })
}

impl HomeSidebar {
    pub fn set_paused_projects(&mut self, rows: Vec<PausedProject>, local: bool) {
        self.local_projects = local && cfg!(windows);
        if rows.is_empty() {
            self.paused_expanded = false;
        }
        self.paused_projects = rows;
    }

    pub(super) fn paused_group(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        if !self.local_projects || (self.paused_projects.is_empty() && !cx.has_active_drag()) {
            return None;
        }
        let t = cx.theme();
        let hover = t.ghost_hover;
        let muted = t.text_tertiary;
        let secondary = t.text_secondary;
        let title = crate::ja::tr("Paused projects");
        let count = self.paused_projects.len();
        let expanded = self.paused_expanded;
        let header = destination(div(), true)
            .id("paused-projects")
            .role(gpui::Role::Button)
            .aria_label(title)
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(8.))
            .h(px(30.))
            .rounded(px(8.))
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .child(icon(
                if expanded {
                    "chevron-down"
                } else {
                    "chevron-right"
                },
                13.,
                muted,
            ))
            .child(text(title, 13., 19., 450., secondary).flex_1())
            .child(text(count.to_string(), 12., 18., 430., muted))
            .on_click(cx.listener(|this, _, _, cx| {
                this.paused_expanded = !this.paused_expanded;
                cx.notify();
            }));
        let mut group = div().flex().flex_col().child(header);
        if expanded {
            for (index, project) in self.paused_projects.iter().enumerate() {
                let id = project.id.clone();
                let restore = id.clone();
                let handle = focus::handle(
                    SharedString::from(format!("restore-project-{id}")),
                    0,
                    window,
                    cx,
                );
                let button = focus::ring(
                    div()
                        .id(SharedString::from(format!("resume-{id}")))
                        .role(gpui::Role::Button)
                        .aria_label(format!(
                            "{} {}",
                            crate::ja::tr("Restore project"),
                            project.label
                        ))
                        .cursor_pointer()
                        .px(px(6.))
                        .rounded(px(6.))
                        .hover(move |s| s.bg(hover))
                        .child(text(crate::ja::tr("Restore"), 12., 22., 500., secondary)),
                    &handle,
                    px(6.),
                    px(2.),
                    cx,
                )
                .on_click(move |_, window, cx| dispatch_move(&restore, false, None, window, cx));
                let label = text(project.label.clone(), 13., 20., 430., secondary)
                    .flex_1()
                    .min_w(px(0.))
                    .truncate();
                let row = div()
                    .id(SharedString::from(format!("paused-{id}")))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(29.))
                    .pl(px(15.))
                    .pr(px(4.))
                    .child(icon("folder", 14., muted))
                    .child(label)
                    .child(button);
                let row = movable(row, id, project.label.clone(), index, true);
                group = if let Some(root) = &project.root {
                    group.child(tooltip(row, root.clone(), None, Side::Top))
                } else {
                    group.child(row)
                };
            }
        }
        Some(group)
    }
}
