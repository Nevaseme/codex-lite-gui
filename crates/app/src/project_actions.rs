use super::*;
use gpui::Div;
use ui::screens::sidebar::projects::{ProjectCommand, ProjectMenuAction};

/// The archive dialog's id for a project's chats, so `archive_section` can tell it from a section.
pub(crate) const PROJECT_PREFIX: &str = "project:";

pub(super) fn actions(root: Div, cx: &mut Context<Root>) -> Div {
    root.on_action(cx.listener(|this, action: &ProjectMenuAction, window, cx| {
        this.project_menu_action(action, window, cx);
    }))
}

type ProjectChange = Box<dyn FnOnce(&dyn host::Host) -> Result<()> + Send>;

#[derive(Default)]
pub(super) struct ProjectWrites {
    pub running: bool,
    pending: std::collections::VecDeque<(Arc<dyn host::Host>, ProjectChange)>,
}

impl Root {
    fn project_menu_action(
        &mut self,
        action: &ProjectMenuAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = action.project.clone();
        match action.command.clone() {
            ProjectCommand::Arrange { paused, target } => {
                if self.host_id != "local" || !cfg!(windows) {
                    return;
                }
                self.store_project(cx, move |host| {
                    host.arrange_project(&id, paused, target.as_deref())
                });
            }
            ProjectCommand::Expand(expanded) => {
                self.store_project(cx, move |host| host.save_project_view(&id, Some(expanded), None));
            }
            ProjectCommand::OrderChats(order) => {
                self.store_project(cx, move |host| host.save_project_view(&id, None, Some(&order)));
            }
            ProjectCommand::MoveChat(thread) => {
                if self.host_id != "local" || !cfg!(windows) {
                    return;
                }
                if !self.threads.iter().any(|t| t.id == thread) {
                    return;
                }
                self.store_project(cx, move |host| host.move_chat_to_project(&thread, &id));
            }
            ProjectCommand::Pin(pinned) => {
                self.store_project(cx, move |host| host.set_project_pinned(&id, pinned));
            }
            ProjectCommand::MarkRead => {
                let members = self.project_threads(&id, cx);
                self.sidebar.update(cx, |sidebar, cx| {
                    sidebar.unread.retain(|thread| !members.contains(thread));
                    cx.notify();
                });
            }
            ProjectCommand::Archive => {
                if self.dialog.is_some() {
                    return;
                }
                let members = self.project_threads(&id, cx);
                if members.is_empty() {
                    return;
                }
                let running = self
                    .threads
                    .iter()
                    .any(|t| members.contains(&t.id) && t.status == ThreadStatus::Active);
                let Some(label) = self.project_label(&id, cx) else {
                    return;
                };
                let dialog = cx.new(|cx| {
                    Dialog::archive_section(
                        format!("{PROJECT_PREFIX}{id}"),
                        label,
                        members.len(),
                        running,
                        cx,
                    )
                });
                self.show_dialog(dialog, window, cx);
            }
        }
    }

    /// Runs `change` on the host's project store off the UI thread, then reloads the rows.
    fn store_project(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&dyn host::Host) -> Result<()> + Send + 'static,
    ) {
        // Keep the host captured by the gesture. Mutations finish in dispatch
        // order even when a slow CLI request precedes a fast local operation.
        let writes = &mut self.project_writes;
        writes
            .pending
            .push_back((self.host.clone(), Box::new(change)));
        if writes.running {
            return;
        }
        writes.running = true;
        let task = cx.spawn(async move |this, cx| -> Result<()> {
            loop {
                let work = this.update(cx, |this, _| {
                    let writes = &mut this.project_writes;
                    let job = writes.pending.pop_front();
                    writes.running = job.is_some();
                    job
                })?;
                let Some((origin, change)) = work else { break };
                let host = origin.clone();
                let result = cx
                    .background_spawn(async move { change(host.as_ref()) })
                    .await;
                let refresh = this.update(cx, |this, cx| {
                    if !Arc::ptr_eq(&this.host, &origin) {
                        return false;
                    }
                    if let Err(error) = result {
                        // The CLI may have succeeded before desktop reconciliation failed.
                        this.toast(
                            Toast::danger("プロジェクトの変更を確認してください")
                                .description(format!("{error:#}")),
                            cx,
                        );
                    }
                    this.project_writes.pending.is_empty()
                })?;
                if !refresh {
                    continue;
                }
                let host = origin.clone();
                let rows = cx
                    .background_spawn(async move { host.sidebar_projects() })
                    .await;
                this.update(cx, |this, cx| {
                    if !Arc::ptr_eq(&this.host, &origin) || !this.project_writes.pending.is_empty()
                    {
                        return;
                    }
                    match rows {
                        Ok(rows) => {
                            this.project_load = None;
                            this.set_projects(rows, cx);
                        }
                        Err(error) => this.toast(
                            Toast::danger("一覧を読み直せませんでした")
                                .description(format!("{error:#}")),
                            cx,
                        ),
                    }
                })?;
            }
            Ok(())
        });
        log_err(task, cx);
    }

    pub(super) fn update_project_sync(
        &mut self,
        membership: &ui::screens::sidebar::projects::Membership,
        cx: &mut Context<Self>,
    ) {
        use ui::screens::sidebar::projects::ProjectSync;
        if self.project_notice != membership.sync_notice {
            self.project_notice = membership.sync_notice.clone();
            if let Some(note) = self.project_notice.clone() {
                self.toast(
                    if membership.sync_state == ProjectSync::Blocked {
                        Toast::danger(note)
                    } else {
                        Toast::info(note)
                    },
                    cx,
                );
            }
        }
        if membership.sync_state != ProjectSync::Waiting || self.host_id != "local" {
            self.project_retry = None;
            return;
        }
        // Only an explicitly enabled, pending batch gets a timer. Leave idle
        // profiles alone. The guarded writer rechecks locks and conflicts.
        #[cfg(windows)]
        if self.project_retry.is_none() {
            let origin = self.host.clone();
            self.project_retry = Some(cx.spawn(async move |root, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(6)).await;
                    if cx
                        .background_spawn(async { crate::resources::desktop_running() })
                        .await
                    {
                        continue;
                    }
                    let done = root.update(cx, |this, cx| {
                        if this.project_writes.running {
                            return false;
                        }
                        this.project_retry = None;
                        if Arc::ptr_eq(&origin, &this.host) {
                            this.refresh_local_projects(cx);
                        }
                        true
                    });
                    if !matches!(done, Ok(false)) {
                        break;
                    }
                }
            }));
        }
    }

    fn project_label(&self, id: &str, cx: &App) -> Option<String> {
        let sidebar = self.sidebar.read(cx);
        let project = sidebar.projects().iter().find(|p| p.id.as_ref() == id)?;
        Some(project.label.to_string())
    }

    /// Archive and mark-read must target the exact same set as the sidebar.
    pub(crate) fn project_threads(&self, id: &str, cx: &App) -> Vec<String> {
        let sidebar = self.sidebar.read(cx);
        self.threads
            .iter()
            .filter(|t| sidebar.belongs_to_project(&t.id, id))
            .map(|t| t.id.clone())
            .collect()
    }
}
