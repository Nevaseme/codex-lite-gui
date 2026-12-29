use super::*;

/// A project row menu item that acts on the sidebar's own state; `Edit`, `Move up` and
/// `Remove project` go through [`super::ProjectAction`].
#[derive(Clone, PartialEq)]
pub enum ProjectCommand {
    /// `Pin` (`true`) or `Unpin`: the global state's `pinned-project-ids`.
    Pin(bool),
    MarkRead,
    MoveChat(String),
    Expand(bool),
    OrderChats(Vec<String>),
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
    let project = id.clone();
    row.when(!paused, |row| {
        row.drag_over::<ChatDrag>(|style, _, _, cx| style.bg(cx.theme().background_accent))
            .on_drop(move |chat: &ChatDrag, window, cx| {
                window.dispatch_action(
                    Box::new(ProjectMenuAction {
                        project: project.to_string(),
                        command: ProjectCommand::MoveChat(chat.id.clone()),
                    }),
                    cx,
                );
            })
    })
    .on_drag(drag, |drag: &ProjectDrag, _, _, cx| {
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

    pub(super) fn refresh_projects_button(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let status = match self.membership.sync_state {
            ProjectSync::Idle => "",
            ProjectSync::Waiting => "保留中",
            ProjectSync::Blocked => "要確認",
            ProjectSync::Disabled => "停止中",
        };
        let hint = if status.is_empty() {
            "プロジェクトと会話の所属を更新".to_string()
        } else {
            self.membership.sync_notice.clone().unwrap_or_default()
        };
        let control = focus::handle("refresh-local-projects", -1, window, cx);
        let color = if status.is_empty() {
            cx.theme().text_tertiary
        } else {
            cx.theme().info_solid
        };
        let button = focus::ring(
            div()
                .id("refresh-local-projects")
                .role(gpui::Role::Button)
                .aria_label(if status.is_empty() {
                    "プロジェクトを更新".to_owned()
                } else {
                    format!("プロジェクトを更新（{status}）")
                })
                .h(px(24.))
                .px(px(5.))
                .rounded(px(7.))
                .cursor_pointer()
                .flex()
                .items_center()
                .gap(px(4.))
                .hover(|s| s.bg(cx.theme().ghost_hover))
                .when(!status.is_empty(), |d| {
                    d.child(text(status, 11., 16., 450., color))
                })
                .child(icon("diff-refresh", 14., color)),
            &control,
            px(7.),
            px(0.),
            cx,
        )
        .on_click(|_, window, cx| {
            cx.stop_propagation();
            window.dispatch_action(Box::new(RefreshLocalProjects), cx)
        });
        div()
            .absolute()
            .right(px(3.))
            .top(px(3.))
            .child(tooltip(button, hint, None, Side::Top))
            .into_any_element()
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

/// A pending change can be retried when the desktop closes. A conflict needs
/// the user to review the two versions before another attempt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProjectSync {
    #[default]
    Idle,
    Waiting,
    Blocked,
    Disabled,
}

/// Resolve once when the project or thread snapshot changes, never per rendered row.
/// An explicit None means intentionally unassigned, including a non-local project.
#[derive(Default)]
pub struct Membership {
    pub sync_state: ProjectSync,
    pub sync_notice: Option<String>,
    pub assignments: HashMap<String, Option<String>>,
    roots: Vec<(String, SharedString)>,
    pub thread_orders: HashMap<String, Vec<String>>,
    pub server_projects: HashSet<String>,
}

fn path_key(path: &str) -> String {
    if path.starts_with('\\') || path.as_bytes().get(1) == Some(&b':') || path.starts_with("//") {
        let path = path.replace('\\', "/").to_lowercase();
        let path = path.trim_end_matches('/');
        if let Some(unc) = path.strip_prefix("//?/unc/") {
            return format!("//{unc}");
        }
        return path.strip_prefix("//?/").unwrap_or(path).to_owned();
    }
    path.trim_end_matches('/').to_owned()
}

impl Membership {
    pub fn add_root(&mut self, project: &str, path: &str) {
        if !path.is_empty() {
            self.roots
                .push((path_key(path), project.to_string().into()));
        }
    }

    pub fn owner(&self, thread: &str, cwd: &str) -> Option<&str> {
        if let Some(value) = self.assignments.get(thread) {
            return value.as_deref();
        }
        if cwd.is_empty() {
            return None;
        }
        let path = path_key(cwd);
        let mut best = None;
        let mut length = 0;
        for (root, id) in &self.roots {
            if (best.is_none() || root.len() > length)
                && path
                    .strip_prefix(root.as_str())
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            {
                best = Some(id.as_ref());
                length = root.len();
            }
        }
        best
    }
}

impl HomeSidebar {
    pub fn indexed_project(&self, id: &str) -> bool {
        self.membership.server_projects.contains(id)
    }

    pub fn mark_assigned(&mut self, thread: &str, id: &str) {
        self.membership
            .assignments
            .insert(thread.to_owned(), Some(id.to_owned()));
        self.project_owners
            .insert(thread.to_owned(), id.to_owned().into());
    }

    pub(super) fn ordered_chats<'a>(
        &'a self,
        project: &'a Project,
    ) -> Vec<&'a (String, SharedString, i64)> {
        let mut rows: Vec<_> = self.project_chats(project).collect();
        if let Some(order) = self
            .membership
            .thread_orders
            .get(project.id.as_ref())
            .filter(|v| !v.is_empty())
        {
            let ranks: HashMap<_, _> = order
                .iter()
                .enumerate()
                .map(|(i, id)| (id.as_str(), i))
                .collect();
            rows.sort_by_key(|(id, _, _)| ranks.get(id.as_str()).copied());
        }
        rows
    }

    pub(super) fn chat_drop(
        &self,
        row: Stateful<Div>,
        project: &Project,
        thread: &str,
        pos: usize,
        ranks: Option<std::rc::Rc<HashMap<String, usize>>>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        if !self.local_projects {
            return row;
        }
        let id = project.id.clone();
        let target = thread.to_owned();
        row.drag_over::<ChatDrag>(move |style, drag, _, cx| {
            let style = style.border_color(cx.theme().info_solid);
            if ranks
                .as_ref()
                .and_then(|r| r.get(&drag.id))
                .is_some_and(|idx| *idx < pos)
            {
                style.border_b_2()
            } else {
                style.border_t_2()
            }
        })
        .on_drop(cx.listener(move |this, drag: &ChatDrag, window, cx| {
            if drag.id == target {
                return;
            }
            let Some(project) = this.projects.iter().find(|p| p.id == id) else {
                return;
            };
            let mut order: Vec<_> = this
                .ordered_chats(project)
                .into_iter()
                .map(|r| r.0.clone())
                .collect();
            let Some(pos) = order.iter().position(|v| v == &target) else {
                return;
            };
            // Match project moves: after when dragging down, before when dragging up.
            let command = if let Some(old) = order.iter().position(|v| v == &drag.id) {
                order.remove(old);
                order.insert(pos, drag.id.clone());
                ProjectCommand::OrderChats(order)
            } else {
                ProjectCommand::MoveChat(drag.id.clone())
            };
            window.dispatch_action(
                Box::new(ProjectMenuAction {
                    project: id.to_string(),
                    command,
                }),
                cx,
            );
        }))
    }

    pub fn set_membership(&mut self, membership: Membership) {
        self.membership = membership;
    }

    pub fn belongs_to_project(&self, thread: &str, id: &str) -> bool {
        self.project_owners
            .get(thread)
            .is_some_and(|owner| owner.as_ref() == id)
    }

    pub(super) fn refresh_project_owners(&mut self) {
        let mut fallback = Membership::default();
        let index = if self.membership.roots.is_empty() && self.membership.assignments.is_empty() {
            for p in &self.projects {
                for path in &p.roots {
                    fallback.add_root(&p.id, path);
                }
            }
            &fallback
        } else {
            &self.membership
        };
        self.project_owners.clear();
        for (thread, _, _) in &self.threads {
            let cwd = self
                .cwds
                .get(thread)
                .map(|s| s.as_ref())
                .unwrap_or_default();
            if let Some(id) = index.owner(thread, cwd) {
                self.project_owners
                    .insert(thread.clone(), id.to_owned().into());
            }
        }
    }
}
