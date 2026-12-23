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
        let host = self.host.clone();
        let origin = host.clone();
        let task = cx.spawn(async move |this, cx| -> Result<()> {
            let result = cx
                .background_spawn(async move {
                    change(host.as_ref())?;
                    host.sidebar_projects()
                })
                .await;
            this.update(cx, |this, cx| match result {
                Ok(projects) => {
                    if Arc::ptr_eq(&this.host, &origin) {
                        this.project_load = None;
                        this.set_projects(projects, cx);
                    }
                }
                Err(error) => {
                    eprintln!("codex-gpui: cannot update project: {error:#}");
                    this.toast(
                        Toast::danger("プロジェクトを更新できませんでした")
                            .description(format!("{error}")),
                        cx,
                    );
                }
            })
        });
        log_err(task, cx);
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
