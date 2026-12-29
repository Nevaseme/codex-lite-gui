//! Desktop host services, separate from the `codex app-server` JSON-RPC connection.
//!
//! `ReplayHost` matches the complete recorded request, including HTTP headers and identity.
//! It returns the original wire response, including errors and binary responses.
//! `LocalHost` reads legacy definitions from `automations/<id>/automation.toml` and local
//! run metadata from `sqlite/codex.db` under `CODEX_HOME` (default: `~/.codex`).
//! It never migrates the original database or reads another account's automation rows.
//! Definition writes are atomic; status updates persist local recurrence metadata without running tasks.
//! `automation-run-now` starts a run on the app-server that `with_bridge` supplies.
//! `CloudHost` adds the original's `httpFetch` service for ChatGPT backend requests (usage,
//! beacons, hosted automations, suggested-task conversations): it consumes the renderer's
//! `X-OpenAI-Attach-*` headers, attaches the token that `codex app-server` holds
//! (`getAuthStatus` with `includeToken`) plus the account route from `account/read`, retries once
//! after a 401 with a refreshed token, and answers the original wire shapes, including errors.
//! The token never reaches logs, errors, or `Debug` output.
//! Local fetches support automations, Git, read-only pull requests, scoped file reads,
//! native app discovery, open-in requests, personal instructions, and first-run workspace creation.
//! Unsupported endpoints return errors.
//! `Root` loads the automation list off the UI thread when the Scheduled route opens.
//! `Root` owns the loading state and displays failures from these services.
//!
//! Storage evidence: Codex 26.1007.30912, `src-BJv5Mk7n.js` functions `jF`, `NF`, `QF`,
//! `Z$`, `Q$`, and `$$`. HTTP evidence: `main-CqEoQDOU.js` `performDesktopFetch`, `fetchHttp`,
//! `A_`, `j_`, `M_`; `bootstrap-CooIJpZm.js` `on`, `rn`, `Xt`; `src-BJv5Mk7n.js` `Kn`, `qn`,
//! `getAuthToken`. The checked-in recording retains the original oracle responses.

use anyhow::{Context as _, Result, bail, ensure};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use bridge::Bridge;
use rusqlite::{Connection, OpenFlags, OptionalExtension as _, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write as _;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use ui::screens::connections::{Connection as RemoteConnection, SshDraft};
use ui::screens::diff::panel::ReviewRepository;
use ui::screens::sidebar::Project;
use url::Url;

mod app_tools;
mod state_fields;
mod project_layout;
mod project_sync;
use ui::screens::sidebar::projects::PausedProject;
pub type SidebarProjects = (
    Vec<Project>, Vec<PausedProject>, ui::screens::sidebar::projects::Membership,
);
pub use app_tools::{AppToolEvents, AppTools, ToolEvent};
mod automation_schedule;
pub mod automation_source;
pub mod computer_use;
pub mod computer_use_native;
pub mod connections;
mod context_files;
mod diff_files;
mod diff_repositories;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod directories;
mod environments;
mod git;
pub(crate) use git::app_server_command;
pub mod git_pr;
mod native_apps;
mod open_in;
mod projectless;

/// The installed macOS apps (`native-desktop-apps`), for Settings ▸ Computer history.
pub(crate) fn native_desktop_apps(params: &Value) -> Result<Vec<native_apps::NativeApp>> {
    native_apps::list(params)
}
pub use projectless::Workspace;
mod github_pull_requests;
pub(crate) mod run_now;
mod settings_git;
mod skills;
mod ssh_discovery;
mod suggested_task;
pub mod voice;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "transport", content = "request", rename_all = "kebab-case")]
pub enum Request {
    Fetch {
        method: String,
        url: String,
        body: String,
    },
    Http(Value),
}

impl Request {
    pub fn post(endpoint: &str, params: Option<Value>) -> Self {
        Self::Fetch {
            method: "POST".into(),
            url: format!("vscode://codex/{endpoint}"),
            body: params.map_or_else(String::new, |p| p.to_string()),
        }
    }
}

pub trait Host: Send + Sync {
    /// Returns the original wire response. Call this off the UI thread for a local host.
    /// Only trusted native UI code calls this service.
    /// Derive `cwd` from the active workspace, never from model-provided input.
    fn fetch(&self, request: &Request) -> Result<Value>;

    /// A local media view can pass the original bytes directly to its decoder.
    fn local_preview(&self, _params: &Value) -> Option<Result<(Vec<u8>, Option<String>)>> {
        None
    }

    /// Binds context-file events to this host's view, replacing any prior binding.
    fn bind_context_files(&self) -> Option<async_channel::Receiver<PathBuf>> {
        None
    }

    /// Delivers each server-sent event as its `event:` name (if any) and its JSON `data`.
    fn stream(
        &self,
        request: &Request,
        cancelled: &std::sync::atomic::AtomicBool,
        on_event: &mut dyn FnMut(Option<&str>, Value) -> bool,
    ) -> Result<()> {
        let response = self.fetch(request)?;
        let wire = response_wire(&response);
        let status = wire["status"].as_u64().context("missing stream status")?;
        ensure!((200..300).contains(&status), "stream HTTP status {status}");
        let body = wire["body"].as_str().context("missing stream body")?;
        event_stream(std::io::Cursor::new(body), cancelled, on_event)
    }
    fn computer_use_native(&self) -> Option<Arc<computer_use_native::NativeComputerUse>> {
        None
    }
    /// Sends a Computer History (`skysight`) Apple-Event request to the signed native service.
    fn skysight(&self, request_type: &str, payload: &Value, timeout_seconds: u32) -> Result<Value> {
        self.computer_use_native()
            .context("Chronicle is unavailable")?
            .service_request(request_type, payload, timeout_seconds)
    }
    /// Whether the Computer History service exists: macOS with the signed service installed.
    fn skysight_available(&self) -> bool {
        self.computer_use_native()
            .is_some_and(|native| native.service_installed())
    }

    fn supports_cloud_search(&self) -> bool {
        false
    }

    /// Invalidates cached account credentials after a login or logout.
    fn invalidate_identity(&self) {}

    fn take_app_tool_events(&self) -> Option<AppToolEvents> {
        None
    }

    fn app_tool_thread_config(
        &self,
        _thread_id: &str,
        _thread_source: Option<&str>,
    ) -> Result<Option<Value>> {
        Ok(None)
    }
    /// Reads the original sidebar project state off the UI thread.
    fn projects(&self) -> Result<Vec<Project>> {
        bail!("sidebar project state is unsupported by this host")
    }

    fn sidebar_projects(&self) -> Result<SidebarProjects> {
        self.projects().map(|rows| (rows, Vec::new(), Default::default()))
    }

    fn record_project_change(&self, _kind: &str, _id: &str, _input: &Value) -> Result<()> {
        Ok(())
    }

    fn save_project_view(&self, _id: &str, _expanded: Option<bool>, _order: Option<&[String]>) -> Result<()> {
        bail!("This host cannot change the project view")
    }

    fn move_chat_to_project(&self, _thread: &str, _id: &str) -> Result<()> {
        bail!("This host cannot move chats")
    }

    fn arrange_project(&self, _id: &str, _pause: bool, _target: Option<&str>) -> Result<()> {
        bail!("local project layout is unsupported by this host")
    }

    fn terminal_workspaces(&self, _thread_id: &str, cwd: &str) -> Result<Vec<String>> {
        Ok(vec![cwd.to_owned()])
    }

    fn review_repositories(&self, _thread: &str, _cwd: &str) -> Result<Vec<ReviewRepository>> {
        bail!("review repositories are unsupported by this host")
    }

    fn add_project(&self, _root: &Path) -> Result<String> {
        bail!("adding a local project is unsupported by this host")
    }

    /// `File > New Project…` (`createLocal`): registers `name` over `roots`, the first primary, or
    /// over a new `name` folder under Documents/ChatGPT when `roots` is empty, and returns the
    /// primary root. `threads` (`(id, cwd)`) are first pinned to the project that owns them now,
    /// so the new roots do not take them over.
    fn create_project(
        &self,
        _name: &str,
        _roots: &[PathBuf],
        _appearance: Option<Value>,
        _threads: &[(String, String)],
    ) -> Result<String> {
        bail!("creating a local project is unsupported by this host")
    }

    fn create_identified_project(&self,name:&str,roots:&[PathBuf],appearance:Option<Value>,threads:&[(String,String)]) -> Result<(String,Option<String>)> {
        self.create_project(name,roots,appearance,threads).map(|root|(root,None))
    }

    /// `Pin`/`Unpin` on a project row: adds `id` to or drops it from `pinned-project-ids`.
    fn set_project_pinned(&self, _id: &str, _pinned: bool) -> Result<()> {
        bail!("pinning a project is unsupported by this host")
    }

    /// Each chat's emoji from `sidebar-thread-metadata` (`{threadId: {emoji}}`).
    fn thread_emojis(&self) -> Result<Vec<(String, String)>> {
        Ok(Vec::new())
    }

    /// `Change emoji` in `Rename chat`: sets or (`None`) clears the chat's emoji.
    fn set_thread_emoji(&self, _thread: &str, _emoji: Option<&str>) -> Result<()> {
        bail!("chat emoji is unsupported by this host")
    }

    fn prepare_projectless(&self, _prompt: &str) -> Result<Workspace> {
        bail!("projectless workspaces are unsupported by this host")
    }

    fn record_projectless(&self, _thread: &str, _workspace: &Workspace) -> Result<()> {
        bail!("projectless thread storage is unsupported by this host")
    }

    fn clear_inbox_unreads(&self) -> Result<()> {
        bail!("Clearing unread tasks is unsupported by this host")
    }

    /// Returns the trusted native Settings service, never a model-callable tool.
    fn computer_use_settings(&self) -> Result<&computer_use::ComputerUseSettings> {
        bail!("Computer Use settings are unsupported by this host")
    }

    fn voice_settings(&self) -> Result<voice::Settings> {
        bail!("Voice settings are unsupported by this host")
    }
    fn remote_connections(&self) -> Result<connections::SavedConnections> {
        bail!("Remote connections are unsupported by this host")
    }
    fn save_remote_connection(&self, _draft: &SshDraft) -> Result<RemoteConnection> {
        bail!("Saving remote connections is unsupported by this host")
    }
    fn delete_remote_connection(&self, _host_id: &str) -> Result<()> {
        bail!("Deleting remote connections is unsupported by this host")
    }
    fn set_remote_auto_connect(&self, _host_id: &str, _enabled: bool) -> Result<()> {
        bail!("Remote connections are unsupported by this host")
    }
    fn discover_remote_ssh(&self) -> Result<Vec<String>> {
        bail!("SSH discovery is unsupported by this host")
    }
    fn record_mobile_setup(&self) -> Result<()> {
        bail!("Mobile setup persistence is unsupported by this host")
    }

    /// Settles completion and returns its failed-runs-only policy, or `None` if no run finished.
    fn finish_automation_run(&self, _thread_id: &str, _turn: &Value) -> Result<Option<bool>> {
        Ok(None)
    }

    fn mark_automation_run_read(&self, _thread_id: &str) -> Result<bool> {
        Ok(false)
    }

    fn archive_automation_run(&self, _thread_id: &str) -> Result<bool> {
        Ok(false)
    }

    /// The signed-in ChatGPT identity the renderer puts on its backend requests; `None`
    /// without a ChatGPT sign-in. Call this off the UI thread for a cloud host.
    fn identity(&self) -> Option<Identity> {
        None
    }

    /// The signed-in ChatGPT account user (`chatgpt_account_user_id`, else `account_user_id`);
    /// `None` without a ChatGPT sign-in. Call this off the UI thread for a cloud host.
    fn account_user_id(&self) -> Option<String> {
        None
    }

    /// The managed worktrees of `thread_id` that the original's archive queue has already
    /// detached or is still archiving for the signed-in owner (`getPendingArchives`); none
    /// without a ChatGPT sign-in. Call this off the UI thread.
    fn pending_worktree_archives(&self, _thread_id: &str) -> Result<Vec<PendingArchive>> {
        Ok(Vec::new())
    }
}

pub(crate) fn thread_host(
    host_id: &str,
    bridge: Arc<Bridge>,
    settings: Option<crate::host_settings::Settings>,
) -> Arc<dyn Host> {
    let cloud = CloudHost::from_env(app_server_credentials(bridge.clone()))
        .with_bridge(bridge)
        .with_settings(settings);
    if host_id == "local" {
        Arc::new(cloud)
    } else {
        Arc::new(RemoteThreadHost(cloud))
    }
}

struct RemoteThreadHost(CloudHost);

impl Host for RemoteThreadHost {
    fn fetch(&self, request: &Request) -> Result<Value> {
        match request {
            Request::Http(_) => self.0.fetch(request),
            Request::Fetch { .. } => {
                bail!("Local desktop services are unavailable for a remote thread")
            }
        }
    }

    fn stream(
        &self,
        request: &Request,
        cancelled: &std::sync::atomic::AtomicBool,
        on_event: &mut dyn FnMut(Option<&str>, Value) -> bool,
    ) -> Result<()> {
        ensure!(
            matches!(request, Request::Http(_)),
            "Local desktop services are unavailable for a remote thread"
        );
        self.0.stream(request, cancelled, on_event)
    }

    fn identity(&self) -> Option<Identity> {
        self.0.identity()
    }

    fn account_user_id(&self) -> Option<String> {
        self.0.account_user_id()
    }

    fn invalidate_identity(&self) {
        self.0.invalidate_identity();
    }

    fn supports_cloud_search(&self) -> bool {
        self.0.supports_cloud_search()
    }
}

#[cfg(test)]
mod remote_thread_tests {
    use super::*;

    #[test]
    fn remote_thread_never_reads_or_changes_local_automation_storage() {
        let home = tempfile::tempdir().unwrap();
        let host = RemoteThreadHost(CloudHost::new(
            LocalHost::new(home.path()),
            Box::new(|_| Ok(None)),
            "http://127.0.0.1",
        ));
        for endpoint in [
            "list-automations",
            "automation-create",
            "automation-update",
            "automation-delete",
        ] {
            let error = host
                .fetch(&Request::post(endpoint, Some(json!({"id": "same-id"}))))
                .unwrap_err();
            assert!(error.to_string().contains("remote thread"));
        }
        assert!(!home.path().join("automations").exists());
    }
}

/// A worktree root with a pending archive (`electron-managed-worktree-archives`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingArchive {
    pub root: String,
}

/// What the webview client sends with a ChatGPT backend request: the account and user of
/// the session (`expectedIdentity`, `ChatGPT-Account-ID`) and the device id (`oai-did`).
#[derive(Clone, Debug, PartialEq)]
pub struct Identity {
    pub account_id: String,
    pub user_id: String,
    pub device_id: String,
}

/// The Codex app changelog feed (`codex-app-changelog`): public, read without credentials.
pub const CHANGELOG_FEED: &str = "https://learn.chatgpt.com/docs/changelog/codex-app.json";

/// The Scheduled page's read-only suggestion request.
pub fn suggested_automations() -> Request {
    Request::Http(json!({
        "url": "/suggested_automations",
        "method": "GET",
        "headers": {
            "OAI-Language": "en-US",
            "X-OpenAI-Attach-Auth": "1",
            "X-OpenAI-Attach-Integrity-State": "1",
            "originator": "Codex Desktop",
            "X-OpenAI-Task-Suggestions-Surface": "scheduled_page",
        },
        "returnErrorResponse": true,
    }))
}

/// Mobile setup's `Get started` read (`XNn`: `/wham/remote/control/mfa_requirement`), as
/// recorded in `refs/interactions/host.json`.
pub fn mfa_requirement() -> Request {
    Request::Http(json!({
        "url": "/wham/remote/control/mfa_requirement",
        "method": "GET",
        "headers": {
            "OAI-Language": "en-US",
            "X-OpenAI-Attach-Auth": "1",
            "X-OpenAI-Attach-Integrity-State": "1",
            "originator": "Codex Desktop",
        },
        "returnErrorResponse": true,
    }))
}

/// The MFA-status read after a `required` answer (`yNn`: `$l.safeGet("/accounts/mfa_info")`),
/// with the original's default headers, like `mfa_requirement`.
pub fn mfa_info() -> Request {
    Request::Http(json!({
        "url": "/accounts/mfa_info",
        "method": "GET",
        "headers": {
            "OAI-Language": "en-US",
            "X-OpenAI-Attach-Auth": "1",
            "X-OpenAI-Attach-Integrity-State": "1",
            "originator": "Codex Desktop",
        },
        "returnErrorResponse": true,
    }))
}

/// An account settings call to the ChatGPT backend (`path` under `/backend-api`), with the
/// original's default headers; the cloud host attaches the sign-in and the account header.
pub fn backend(method: &str, path: &str, body: Option<&Value>) -> Request {
    let mut request = json!({
        "url": path,
        "method": method,
        "headers": {
            "OAI-Language": "en-US",
            "X-OpenAI-Attach-Auth": "1",
            "originator": "Codex Desktop",
        },
        "returnErrorResponse": true,
    });
    if let Some(body) = body {
        request["body"] = body.to_string().into();
    }
    Request::Http(request)
}

/// The HTTP status and JSON body of a [`backend`] response; an empty or non-JSON body is
/// `Null`. Only a transport failure is an error, so callers can read the backend's error codes.
pub fn backend_response(response: &Value) -> Result<(u16, Value)> {
    let response = response_wire(response);
    if response["responseType"] == "error" {
        bail!("host error {}: {}", response["status"], response["error"]);
    }
    let status = response["status"].as_u64().context("missing host status")?;
    let body = response
        .get("bodyJsonString")
        .or_else(|| response.get("body"))
        .and_then(Value::as_str)
        .and_then(|body| serde_json::from_str(body).ok())
        .unwrap_or(Value::Null);
    Ok((u16::try_from(status)?, body))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Exchange {
    pub request: Request,
    pub response: Value,
}

pub struct ReplayHost {
    exchanges: Vec<Exchange>,
    project_snapshot: Option<ProjectSnapshot>,
}

impl ReplayHost {
    pub fn from_recording(recording: &str) -> Result<Self> {
        #[derive(Deserialize)]
        struct Recording {
            exchanges: Vec<Exchange>,
            #[serde(default)]
            project_snapshot: Option<ProjectSnapshot>,
        }
        let recording: Recording = serde_json::from_str(recording)?;
        Ok(Self {
            exchanges: recording.exchanges,
            project_snapshot: recording.project_snapshot,
        })
    }

    pub fn from_oracle(oracle: &str) -> Result<Self> {
        let oracle: serde_json::Map<String, Value> = serde_json::from_str(oracle)?;
        let mut exchanges = Vec::new();
        for (key, response) in oracle {
            let request = if let Some(key) = key.strip_prefix("fetch ") {
                let mut parts = key.splitn(3, ' ');
                Request::Fetch {
                    method: parts.next().context("missing method")?.into(),
                    url: parts.next().context("missing URL")?.into(),
                    body: serde_json::from_str(parts.next().context("missing body")?)?,
                }
            } else if let Some(key) = key.strip_prefix("svc httpFetch.fetch ") {
                let args: Vec<Value> = serde_json::from_str(key)?;
                Request::Http(args.get(1).context("missing HTTP request")?.clone())
            } else {
                continue;
            };
            exchanges.push(Exchange { request, response });
        }
        Ok(Self {
            exchanges,
            project_snapshot: None,
        })
    }
}

impl Host for ReplayHost {
    fn fetch(&self, request: &Request) -> Result<Value> {
        self.exchanges
            .iter()
            .find(|e| e.request == *request)
            .map(|e| e.response.clone())
            .context("no recorded host response for this exact request")
    }

    fn supports_cloud_search(&self) -> bool {
        self.exchanges.iter().any(|exchange| {
            matches!(&exchange.request, Request::Http(request) if request["url"] == "/global/search")
        })
    }

    fn projects(&self) -> Result<Vec<Project>> {
        self.project_snapshot
            .as_ref()
            .context("no recorded sidebar project snapshot")?
            .rows()
    }

    fn terminal_workspaces(&self, thread_id: &str, cwd: &str) -> Result<Vec<String>> {
        Ok(crate::terminal::source_directories(
            self.project_snapshot
                .as_ref()
                .map(|snapshot| &snapshot.state),
            thread_id,
            cwd,
        ))
    }

    /// The identity of the first recorded request that carries one.
    fn identity(&self) -> Option<Identity> {
        self.exchanges.iter().find_map(|e| {
            let Request::Http(http) = &e.request else {
                return None;
            };
            Some(Identity {
                account_id: http["expectedIdentity"]["accountId"].as_str()?.to_owned(),
                user_id: http["expectedIdentity"]["userId"].as_str()?.to_owned(),
                device_id: http["headers"]["oai-did"].as_str()?.to_owned(),
            })
        })
    }
}

#[derive(Deserialize)]
struct ProjectSnapshot {
    state: Value,
    codex_home: PathBuf,
    workspace_roots: Vec<String>,
    existing_paths: Option<Vec<String>>,
}

impl ProjectSnapshot {
    fn rows(&self) -> Result<Vec<Project>> {
        let existing = self.existing_paths.as_ref().map(|paths| {
            paths
                .iter()
                .map(|path| {
                    normalized_project_path(path)
                        .trim_end_matches('/')
                        .to_owned()
                })
                .collect::<HashSet<_>>()
        });
        project_rows(&self.state, &self.codex_home, |path, normalized| {
            Ok(existing.as_ref().map(|existing| {
                self.workspace_roots.iter().any(|root| root == path)
                    && existing.contains(normalized.trim_end_matches('/'))
            }))
        })
    }
}

fn project_rows(
    state: &Value,
    codex_home: &Path,
    mut exists: impl FnMut(&str, &str) -> Result<Option<bool>>,
) -> Result<Vec<Project>> {
    let Some(projects) = state["local-projects"].as_object() else {
        return Ok(Vec::new());
    };
    let managed_root = normalized_project_path(&codex_home.join("worktrees").to_string_lossy());
    let mut rows = Vec::with_capacity(projects.len());
    // The original's `na.PINNED_PROJECT_IDS`: a top-level global state key.
    let pinned = &state["pinned-project-ids"];
    for stored in projects.values() {
        let (Some(id), Some(name), Some(roots)) = (
            stored["id"].as_str(),
            stored["name"].as_str(),
            stored["rootPaths"].as_array(),
        ) else {
            continue;
        };
        if !stored["createdAt"].is_number()
            || !stored["updatedAt"].is_number()
            || roots.iter().any(|root| !root.is_string())
        {
            continue;
        }
        let mut root = roots.first().and_then(Value::as_str);
        if cfg!(windows) && roots.len()>1 {
            for candidate in roots.iter().filter_map(Value::as_str) {
                if exists(candidate,&normalized_project_path(candidate))? != Some(false) {
                    root=Some(candidate);
                    break;
                }
            }
        }
        let normalized = root.map(normalized_project_path);
        let worktree = root
            .zip(normalized.as_deref())
            .is_some_and(|(path, normalized)| {
                is_worktree_path(normalized, &managed_root, is_windows_path(path))
            });
        let missing = match root.zip(normalized.as_deref()) {
            Some((path, normalized)) => exists(path, normalized)?.is_some_and(|exists| !exists),
            None => false,
        };
        let label = if name.trim().is_empty() {
            id
        } else {
            name.trim()
        };
        let expanded_key = format!("sidebar-project-expanded-v1-codex:{id}");
        rows.push(Project {
            id: id.to_owned().into(),
            label: label.to_owned().into(),
            new_chat_label: if worktree {
                "New chat in this worktree".into()
            } else {
                format!("Start new chat in {label}").into()
            },
            root: root.map(|root| root.to_owned().into()),
            roots: roots
                .iter()
                .filter_map(|root| Some(root.as_str()?.to_owned().into()))
                .collect(),
            worktree,
            missing,
            expanded: state["electron-persisted-atom-state"][&expanded_key] != false,
            pinned: pinned
                .as_array()
                .is_some_and(|ids| ids.iter().any(|pin| pin == id)),
            // The original's `Or`: app-server stores seconds, the desktop store milliseconds.
            updated_at: stored["updatedAt"].as_i64().map(|at| {
                if at < 1_000_000_000_000 {
                    at
                } else {
                    at / 1000
                }
            }),
        });
    }
    if let Some(order) = state["project-order"].as_array() {
        let ranks: HashMap<_, _> = order
            .iter()
            .enumerate()
            .filter_map(|(rank, id)| id.as_str().map(|id| (id, rank)))
            .collect();
        rows.sort_by_key(|project| ranks.get(project.id.as_ref()).copied());
    }
    // Stable: pinned projects first, each group in `project-order`.
    rows.sort_by_key(|project| !project.pinned);
    Ok(rows)
}

pub(crate) fn project_metadata(mut metadata: Value, appearance: Option<Value>) -> Result<Value> {
    if metadata.is_null() {
        metadata = json!({});
    }
    let fields = metadata
        .as_object_mut()
        .context("Invalid project metadata")?;
    fields.remove("appearance.color");
    fields.remove("appearance.marker");
    if let Some(appearance) = appearance {
        fields.insert("appearance.color".into(), appearance["color"].clone());
        fields.insert(
            "appearance.marker".into(),
            appearance["marker"].to_string().into(),
        );
    }
    Ok(metadata)
}

pub(crate) async fn create_server_project(
    bridge: &Bridge,
    name: &str,
    paths: &[String],
    appearance: Option<Value>,
) -> Result<String> {
    let (root, _) = create_server_row(bridge, name, paths, appearance).await?;
    Ok(root)
}

async fn create_server_row(bridge:&Bridge, name:&str, paths:&[String], appearance:Option<Value>)->Result<(String,Value)> {
    let root = paths.first().context("Add a project folder")?;
    bridge.initialize("codex-gpui",env!("CARGO_PKG_VERSION")).await?;
    let fallback = root
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(root);
    let name = if name.trim().is_empty() {
        fallback
    } else {
        name.trim()
    };
    let reply: Value = bridge
        .request(
            "project/create",
            json!({
                "name": name,
                "roots": paths.iter().map(|path| json!({"path": path})).collect::<Vec<_>>(),
                "metadata": project_metadata(json!({}), appearance)?,
                "idempotencyKey": crate::uuid_v4(),
            }),
        )
        .await?;
    Ok((root.clone(),reply))
}

pub(crate) async fn app_server_projects(
    bridge: &Bridge,
    home: &Path,
    mut state: Value,
    local: bool,
) -> Result<Vec<Project>> {
    // Startup reads projects while `Root::connect` is still sending `initialize`; the server
    // answers `Not initialized` to any earlier request. `initialize` is shared and idempotent.
    bridge
        .initialize("codex-gpui", env!("CARGO_PKG_VERSION"))
        .await?;
    let mut cursor: Option<String> = None;
    let mut seen = HashSet::new();
    let mut projects = serde_json::Map::new();
    let mut order = Vec::new();
    loop {
        let page: Value = bridge
            .request("project/list", json!({"cursor": cursor, "limit": 100}))
            .await?;
        for project in page["data"].as_array().context("missing project list")? {
            let id = project["id"].as_str().context("missing project ID")?;
            let roots = project["roots"]
                .as_array()
                .context("missing project roots")?
                .iter()
                .map(|root| root["path"].as_str().context("missing project root path"))
                .collect::<Result<Vec<_>>>()?;
            projects.insert(
                id.into(),
                json!({
                    "id": id, "name": project["name"], "rootPaths": roots,
                    "createdAt": project["createdAt"], "updatedAt": project["updatedAt"],
                }),
            );
            order.push(Value::from(id));
        }
        cursor = page["nextCursor"].as_str().map(str::to_owned);
        let Some(next) = &cursor else { break };
        ensure!(
            seen.insert(next.clone()),
            "App-server repeated a project cursor"
        );
    }
    state["local-projects"] = projects.into();
    state["project-order"] = order.into();
    project_rows(&state, home, |path, _| {
        Ok(local.then(|| Path::new(path).exists()))
    })
}

fn is_windows_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    path.starts_with("//")
        || path.starts_with("\\\\")
        || (bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'/' | b'\\'))
}

fn normalized_project_path(path: &str) -> String {
    let windows = is_windows_path(path);
    let path = if path.contains('\\') {
        Cow::Owned(path.replace('\\', "/"))
    } else {
        Cow::Borrowed(path)
    };
    let mut normalized = PathBuf::with_capacity(path.len());
    for component in Path::new(path.as_ref()).components() {
        match component {
            Component::ParentDir if normalized.file_name().is_some_and(|name| name != "..") => {
                normalized.pop();
            }
            Component::ParentDir if !normalized.has_root() => normalized.push(".."),
            Component::ParentDir | Component::CurDir => {}
            component => normalized.push(component),
        }
    }
    let mut normalized = normalized
        .into_os_string()
        .into_string()
        .expect("project paths are UTF-8");
    if windows {
        normalized.make_ascii_lowercase();
    }
    normalized
}

fn is_worktree_path(path: &str, managed_root: &str, windows: bool) -> bool {
    if path
        .strip_prefix(managed_root)
        .is_some_and(|suffix| suffix.is_empty() || suffix.starts_with('/'))
    {
        return true;
    }
    let workspace_root = if windows {
        "/openai/codex/workspaces"
    } else {
        "/OpenAI/Codex/workspaces"
    };
    path.match_indices("/worktrees").any(|(index, _)| {
        let tail = &path[index + "/worktrees".len()..];
        if !tail.is_empty() && !tail.starts_with('/') {
            return false;
        }
        let prefix = &path[..index];
        prefix.ends_with("/.codex")
            || prefix.ends_with("/.codex-workspaces")
            || prefix.ends_with(workspace_root)
            || prefix
                .rsplit_once("/instances/")
                .is_some_and(|(root, instance)| {
                    !instance.is_empty()
                        && !instance.contains('/')
                        && (root.ends_with("/.codex-workspaces") || root.ends_with(workspace_root))
                })
    })
}

pub fn response_wire(response: &Value) -> &Value {
    let response = response.get("value").unwrap_or(response);
    response.pointer("/response/__response").unwrap_or(response)
}

/// Decodes a JSON response without turning HTTP errors or binary bodies into empty data.
pub fn json_body(response: &Value) -> Result<Value> {
    Ok(serde_json::from_str(json_body_text(response)?)?)
}

pub(crate) fn json_body_text(response: &Value) -> Result<&str> {
    let response = response_wire(response);
    if response["responseType"] == "error" {
        bail!("host error {}: {}", response["status"], response["error"]);
    }
    let status = response["status"].as_u64().context("missing host status")?;
    ensure!((200..300).contains(&status), "host HTTP status {status}");
    let body = response
        .get("bodyJsonString")
        .or_else(|| response.get("body"))
        .and_then(Value::as_str)
        .context("host response has no JSON body")?;
    Ok(body)
}

pub struct LocalHost {
    home: PathBuf,
    workspace_parent: PathBuf,
    ssh_home: Option<PathBuf>,
    /// The `codex app-server` that `automation-run-now` starts runs on; the original's main
    /// process holds the same connection.
    bridge: Option<Arc<Bridge>>,
    #[cfg(target_os = "macos")]
    app_tools: Mutex<Option<Arc<AppTools>>>,
    opener: PathBuf,
    host_settings_path: PathBuf,
    settings: Option<crate::host_settings::Settings>,
    computer_use_settings: Option<computer_use::ComputerUseSettings>,
    native_computer_use: Arc<computer_use_native::NativeComputerUse>,
    context_files: context_files::ContextFiles,
}

impl LocalHost {
    pub fn new(home: impl Into<PathBuf>) -> Self {
        let home = home.into();
        Self {
            computer_use_settings: None,
            native_computer_use: Arc::new(computer_use_native::NativeComputerUse::new(&home)),
            workspace_parent: home.join("projects"),
            home,
            ssh_home: crate::env::home(),
            bridge: None,
            #[cfg(target_os = "macos")]
            app_tools: Mutex::new(None),
            opener: "/usr/bin/open".into(),
            host_settings_path: crate::user_data::user_data_dir("codex-gpui")
                .join("host-settings.json"),
            settings: None,
            context_files: context_files::ContextFiles::default(),
        }
    }

    pub fn with_bridge(mut self, bridge: Arc<Bridge>) -> Self {
        self.bridge = Some(bridge);
        self
    }

    pub fn app_tools(&self) -> Result<Option<Arc<AppTools>>> {
        #[cfg(target_os = "macos")]
        if let Some(bridge) = self.bridge.as_ref().filter(|bridge| !bridge.is_acp()) {
            let mut cached = self.app_tools.lock().unwrap();
            if let Some(tools) = cached.as_ref() {
                return Ok(Some(tools.clone()));
            }
            let tools = Arc::new(AppTools::start(&self.home, bridge.clone())?);
            *cached = Some(tools.clone());
            return Ok(Some(tools));
        }
        Ok(None)
    }

    pub fn with_settings(mut self, settings: Option<crate::host_settings::Settings>) -> Self {
        self.settings = settings;
        self
    }

    pub fn with_computer_use_settings(
        mut self,
        settings: computer_use::ComputerUseSettings,
    ) -> Self {
        self.computer_use_settings = Some(settings);
        self
    }

    pub fn with_ssh_home(mut self, home: impl Into<PathBuf>) -> Self {
        self.ssh_home = Some(home.into());
        self
    }

    /// Uses an alternate OS application opener with macOS `open` arguments.
    pub fn with_opener(mut self, opener: impl Into<PathBuf>) -> Self {
        self.opener = opener.into();
        self
    }

    pub fn from_env() -> Self {
        let user_home = crate::env::home();
        let mut host = Self::new(crate::env::codex_home().unwrap_or_else(|| ".codex".into()));
        host.computer_use_settings = user_home
            .clone()
            .filter(|home| home.is_absolute())
            .map(|home| computer_use::ComputerUseSettings::new(home, &host.home));
        host.workspace_parent = user_home.unwrap_or_default().join("Documents/ChatGPT");
        host
    }

    fn read_global_fields(&self, keys: &[&str], projects: bool, overlay: bool) -> Result<Value> {
        if cfg!(windows) && overlay && !keys.is_empty() && keys.iter().all(|k|
            matches!(*k, "local-projects" | "project-order" | "thread-project-assignments" | "projectless-thread-ids" | "pinned-project-ids" | project_layout::KEY))
        {
            let mut view = self.project_view()?;
            let mut selected=json!({});
            for key in keys {
                if let Some(v)=view.get_mut(*key){ selected[*key]=v.take(); }
            }
            return Ok(selected);
        }
        let path = self.home.join(".codex-global-state.json");
        let mut state = match fs::read(path) {
            Ok(bytes) => state_fields::select(&bytes, keys, projects)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => json!({}),
            Err(error) => return Err(error.into()),
        };
        if overlay && cfg!(windows) && !cfg!(test)
            && let Ok(bytes) = fs::read(self.home.join(".codex-lite-state.json"))
            && let Value::Object(fields) = state_fields::select(&bytes, keys, projects)?
        {
            state.as_object_mut().expect("projected object").extend(fields);
        }
        Ok(state)
    }

    fn read_global_state(&self) -> Result<Value> {
        let path = self.home.join(".codex-global-state.json");
        let contents = match fs::read(&path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => b"{}".to_vec(),
            Err(error) => return Err(error).context("read original sidebar project state"),
        };
        let mut state: Value =
            serde_json::from_slice(&contents).context("decode original sidebar project state")?;
        if cfg!(windows) && !cfg!(test) {
            if let Ok(bytes) = fs::read(self.home.join(".codex-lite-state.json")) {
                let overlay: serde_json::Map<String, Value> = serde_json::from_slice(&bytes)?;
                if let Some(map) = state.as_object_mut() {
                    map.extend(overlay);
                }
            }
        }
        ensure!(
            state.is_object(),
            "original sidebar project state must be an object"
        );
        Ok(state)
    }

    /// `getPendingArchives` over the original's persisted queue: the entries of `owner` for this
    /// host's `thread_id` that are neither completed, detaching nor failed.
    fn queued_archives(&self, owner: &str, thread_id: &str) -> Result<Vec<PendingArchive>> {
        let state = self.read_global_fields(&["electron-managed-worktree-archives"], false, true)?;
        Ok(state["electron-managed-worktree-archives"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|entry| {
                entry["kind"] == "attached"
                    && entry["owner"] == owner
                    && entry["hostId"] == "local"
                    && entry["threadId"] == thread_id
                    && !matches!(
                        entry["phase"].as_str(),
                        Some("completed" | "detaching" | "failed")
                    )
            })
            .filter_map(|entry| {
                Some(PendingArchive {
                    root: entry["root"].as_str()?.to_owned(),
                })
            })
            .collect())
    }

    fn update_global_state(&self, update: impl FnOnce(&mut Value) -> Result<bool>) -> Result<()> {
        self.update_sidebar_state(false, update)
    }

    fn update_sidebar_state(&self, refresh_pins: bool, update: impl FnOnce(&mut Value) -> Result<bool>) -> Result<()> {
        fs::create_dir_all(&self.home)?;
        // ponytail: native-writer lock only; coordinate with the original app for cross-app isolation.
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.home.join(if cfg!(windows) && !cfg!(test) {
                ".codex-lite-state.lock"
            } else {
                ".codex-global-state.lock"
            }))?;
        lock.lock()?;
        if cfg!(windows) && !cfg!(test) {
            let path = self.home.join(".codex-lite-state.json");
            let mut overlay: serde_json::Map<String, Value> = match fs::read(&path) {
                Ok(bytes) => serde_json::from_slice(&bytes)?,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Default::default(),
                Err(e) => return Err(e.into()),
            };
            let mut before = self.read_global_state()?;
            if refresh_pins {
                // Compare and mutate the same translated IDs as the visible sidebar.
                // Do this under the Lite lock, without copying projects into the overlay.
                before["pinned-project-ids"] = self.project_view()?["pinned-project-ids"].take();
            }
            let mut state = before.clone();
            if update(&mut state)? {
                for (k, v) in state.as_object().context("invalid sidebar state")? {
                    if before.get(k) != Some(v) {
                        overlay.insert(k.clone(), v.clone());
                    }
                }
                for k in before.as_object().unwrap().keys() {
                    if state.get(k).is_none() {
                        overlay.insert(k.clone(), Value::Null);
                    }
                }
                let mut file = tempfile::NamedTempFile::new_in(&self.home)?;
                serde_json::to_writer(&mut file, &overlay)?;
                file.as_file().sync_all()?;
                file.persist(path)?;
            }
            return Ok(());
        }
        let path = self.home.join(".codex-global-state.json");
        let mut state: Value = match fs::read(&path) {
            Ok(contents) => serde_json::from_slice(&contents)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => json!({}),
            Err(error) => return Err(error).context("read global state before updating it"),
        };
        ensure!(state.is_object(), "global state must be an object");
        if update(&mut state)? {
            let mut file = tempfile::NamedTempFile::new_in(&self.home)?;
            serde_json::to_writer_pretty(&mut file, &state)?;
            file.as_file().sync_all()?;
            file.persist(path)?;
        }
        Ok(())
    }

    fn set_thread_project_assignment(&self, thread_id: &str, project_id: &str) -> Result<()> {
        self.update_global_state(|state| {
            if state["thread-project-assignments"].is_null() {
                state["thread-project-assignments"] = json!({});
            }
            let assignments = state["thread-project-assignments"]
                .as_object_mut()
                .context("thread-project-assignments must be an object")?;
            let assignment = json!({"projectKind": "local", "projectId": project_id});
            assignments.insert(thread_id.to_owned(), assignment);
            Ok(true)
        })
    }

    fn agents_md_path(&self) -> Result<PathBuf> {
        fs::create_dir_all(&self.home)?;
        let path = self.home.join("AGENTS.md");
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error).context("create personal instructions"),
        }
        Ok(path)
    }

    fn agents_md(&self) -> Result<Value> {
        let path = self.agents_md_path()?;
        let contents = fs::read_to_string(&path).context("read personal instructions")?;
        let has_override = match fs::read_to_string(path.with_file_name("AGENTS.override.md")) {
            Ok(contents) => !contents.trim().is_empty(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(error) => return Err(error).context("read personal instructions override"),
        };
        Ok(json!({"path": path, "contents": contents, "hasOverride": has_override}))
    }

    fn save_agents_md(&self, contents: &str) -> Result<Value> {
        let path = self.agents_md_path()?;
        let target = path.canonicalize()?;
        fs::OpenOptions::new()
            .write(true)
            .open(&target)
            .context("open personal instructions for writing")?;
        let mut file =
            tempfile::NamedTempFile::new_in(target.parent().context("instructions parent")?)?;
        file.as_file()
            .set_permissions(fs::metadata(&target)?.permissions())?;
        file.write_all(contents.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist(target).context("save personal instructions")?;
        Ok(json!({"path": path}))
    }

    fn onboarding_workspace(&self) -> Result<Value> {
        let path = self.new_workspace_folder("New project")?;
        match self.add_project(&path) {
            Ok(root) => Ok(json!({"success": true, "root": root})),
            Err(error) => {
                let _ = fs::remove_dir(&path);
                Err(error)
            }
        }
    }

    /// Creates `name`, or `name 2`, `name 3`… when taken, under the default workspace folder.
    fn new_workspace_folder(&self, name: &str) -> Result<PathBuf> {
        fs::create_dir_all(&self.workspace_parent)?;
        for index in 1usize.. {
            let name = if index == 1 {
                name.to_owned()
            } else {
                format!("{name} {index}")
            };
            let path = self.workspace_parent.join(name);
            match fs::create_dir(&path) {
                Ok(()) => return Ok(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error).context("create default project folder"),
            }
        }
        unreachable!()
    }

    fn database(&self, flags: OpenFlags) -> Result<Option<Connection>> {
        let path = self.home.join("sqlite/codex.db");
        match fs::metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
            Ok(_) => Ok(Some(Connection::open_with_flags(path, flags)?)),
        }
    }

    fn automations(&self) -> Result<Value> {
        let directory = self.home.join("automations");
        let entries = match fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(json!({"items": []})),
            Err(e) => return Err(e.into()),
        };
        let db = self.database(OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut items = Vec::new();
        for entry in entries {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let id = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path().join("automation.toml");
            let text = match fs::read_to_string(&path) {
                Ok(text) => text,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e).with_context(|| path.display().to_string()),
            };
            // The original skips malformed definitions and directory/id mismatches.
            let Ok(mut item) = definition(&id, &text) else {
                continue;
            };
            if item["status"] == "DELETED" {
                continue;
            }
            if let Some(db) = &db {
                let cached = db
                    .query_row(
                        "SELECT next_run_at, next_run_nominal_at, last_run_at, rrule, status,
                     account_id, user_id, installation_id FROM automations WHERE id = ?",
                        [&id],
                        |row| {
                            Ok((
                                row.get::<_, Option<i64>>(0)?,
                                row.get::<_, Option<i64>>(1)?,
                                row.get::<_, Option<i64>>(2)?,
                                row.get::<_, String>(3)?,
                                row.get::<_, String>(4)?,
                                row.get::<_, Option<String>>(5)?,
                                row.get::<_, Option<String>>(6)?,
                                row.get::<_, Option<String>>(7)?,
                            ))
                        },
                    )
                    .optional()?;
                if let Some((next, nominal, last, rrule, status, account, user, installation)) =
                    cached
                {
                    if account.is_some() || user.is_some() || installation.is_some() {
                        continue;
                    }
                    item["lastRunAt"] = json!(last);
                    if item["status"] == "ACTIVE"
                        && item["status"] == status
                        && item["rrule"] == rrule
                    {
                        item["nextRunAt"] = json!(next);
                        item["nextRunNominalAt"] = json!(nominal);
                    }
                }
            }
            items.push(item);
        }
        items.sort_by_key(|v| std::cmp::Reverse(v["updatedAt"].as_i64().unwrap_or_default()));
        Ok(json!({"items": items}))
    }

    /// The original git worker's `create-worktree`, default local root
    /// `$CODEX_HOME/worktrees`. Without `startingState` it starts where an automation run
    /// does: the remote default branch, else `HEAD`.
    fn create_worktree(&self, params: &Value) -> Result<Value> {
        let cwd = Path::new(params["cwd"].as_str().context("missing worktree cwd")?);
        let root = params["worktreesRoot"]
            .as_str()
            .map(str::trim)
            .filter(|root| !root.is_empty())
            .map_or_else(|| self.home.join("worktrees"), PathBuf::from);
        ensure!(
            cwd.is_absolute() && root.is_absolute(),
            "worktree paths must be absolute"
        );
        let start = &params["startingState"];
        ensure!(
            start.is_null() || (start["type"] == "branch" && start["remoteRef"].is_null()),
            "unsupported worktree starting state"
        );
        let environment = params["localEnvironmentConfigPath"].as_str().map(Path::new);
        let worktree = if params["worktreesRoot"]
            .as_str()
            .is_some_and(|root| !root.trim().is_empty())
        {
            self.refresh_worktree_upstream(cwd);
            git::create_worktree(&root, cwd, start["branchName"].as_str(), environment)?
        } else {
            self.managed_worktree(cwd, start["branchName"].as_str(), environment)?
        }
        .context("Not a git repository")?;
        Ok(json!({"worktreeGitRoot": worktree.git_root,
            "worktreeWorkspaceRoot": worktree.workspace_root, "setupError": null}))
    }

    fn create_automation(&self, params: &Value) -> Result<Value> {
        let required = |key| {
            params[key]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .with_context(|| format!("missing automation {key}"))
        };
        let name = required("name")?;
        let prompt = required("prompt")?;
        let rrule = required("rrule")?;
        ensure!(
            automation_schedule::next_run(
                rrule,
                "cron",
                "new",
                chrono::Utc::now().timestamp_millis(),
                rrule::Tz::LOCAL,
                "",
            )
            .is_some(),
            "invalid automation recurrence or no future runs"
        );
        let cwds: Vec<String> = if params["kind"] == "heartbeat" {
            Vec::new()
        } else {
            serde_json::from_value(params["cwds"].clone())?
        };
        ensure!(
            params["kind"] == "heartbeat"
                || !cwds.is_empty() && cwds.iter().all(|cwd| Path::new(cwd).is_absolute()),
            "task requires an absolute local project path"
        );
        let id = device_id();
        let now = chrono::Utc::now().timestamp_millis();
        let mut raw = json!({
            "version": 1, "id": id, "name": name, "prompt": prompt, "rrule": rrule,
            "status": "ACTIVE", "cwds": cwds, "created_at": now, "updated_at": now,
            "execution_environment": "local"
        });
        if params.get("projectId").is_some() {
            raw["target"] = json!({"type": "projectless"});
        }
        let mut raw = toml::Table::try_from(raw)?;
        patch_automation(&mut raw, params, None)?;
        let contents = toml::to_string(&raw)?;
        self.write_automation(&id, &contents)?;
        Ok(json!({"item": definition(&id, &contents)?}))
    }

    /// `automation-delete` (original `src-BJv5Mk7n.js` `aI`, wrapped like the main process's
    /// `delete`): removes the definition directory and its cached row and answers
    /// `{item, success, status}`. `deleted` and `not_found` succeed; account-owned rows are
    /// outside LocalHost and answer `not_found` untouched.
    fn delete_automation(&self, params: &Value) -> Result<Value> {
        let id = params["id"].as_str().context("missing automation id")?;
        let valid = !id.is_empty() && id != "." && id != ".." && !id.contains(['/', '\\', '\0']);
        let directory = self.home.join("automations").join(id);
        let item = valid
            .then(|| fs::read_to_string(directory.join("automation.toml")).ok())
            .flatten()
            .and_then(|text| definition(id, &text).ok());
        let status = if valid {
            self.remove_automation(id, &directory)?
        } else {
            "invalid_id"
        };
        let success = matches!(status, "deleted" | "not_found");
        Ok(json!({"item": item, "success": success, "status": status}))
    }

    fn remove_automation(&self, id: &str, directory: &Path) -> Result<&'static str> {
        let db = self.database(OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        let mut cached = false;
        if let Some(db) = &db {
            let owner = db
                .query_row(
                    "SELECT account_id IS NOT NULL OR user_id IS NOT NULL OR installation_id IS NOT NULL
                     FROM automations WHERE id = ?",
                    [id],
                    |row| row.get::<_, bool>(0),
                )
                .optional()?;
            if owner == Some(true) {
                return Ok("not_found");
            }
            cached = owner.is_some();
        }
        let present = match fs::symlink_metadata(directory) {
            Ok(_) => {
                let root = self.home.join("automations").canonicalize()?;
                ensure!(
                    directory.canonicalize()?.parent() == Some(root.as_path())
                        && root.starts_with(self.home.canonicalize()?),
                    "automation directory escapes CODEX_HOME"
                );
                true
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
            Err(e) => return Err(e.into()),
        };
        let existed = present && directory.join("automation.toml").exists() || cached;
        if let Some(db) = &db
            && db
                .execute("DELETE FROM automations WHERE id = ?", [id])
                .is_err()
        {
            return Ok("state_cleanup_failed");
        }
        if present && fs::remove_dir_all(directory).is_err() && directory.exists() {
            return Ok("remove_failed");
        }
        if let Some(db) = &db {
            // The original clears the runs of a removed definition and ignores failure.
            db.execute("DELETE FROM automation_runs WHERE automation_id = ?", [id])
                .ok();
        }
        Ok(if existed { "deleted" } else { "not_found" })
    }

    /// Saves a validated original-format definition, not an automation scheduling command.
    /// Existing schedule metadata remains in the original database for its scheduler to reconcile.
    pub fn write_automation(&self, id: &str, contents: &str) -> Result<()> {
        definition(id, contents)?;
        if let Some(db) = self.database(OpenFlags::SQLITE_OPEN_READ_ONLY)? {
            ensure_unowned_automation(&db, id)?;
        }
        let root = self.home.join("automations");
        fs::create_dir_all(&root)?;
        let root = root.canonicalize()?;
        ensure!(
            root.starts_with(self.home.canonicalize()?),
            "automations root escapes CODEX_HOME"
        );
        let directory = root.join(id);
        fs::create_dir_all(&directory)?;
        ensure!(
            directory.canonicalize()?.starts_with(&root),
            "automation directory escapes CODEX_HOME"
        );
        let mut file = tempfile::NamedTempFile::new_in(&directory)?;
        file.write_all(contents.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist(directory.join("automation.toml"))?;
        Ok(())
    }

    fn update_automation(&self, params: &Value) -> Result<Value> {
        let id = params["id"].as_str().context("missing automation id")?;
        check_automation_id(id)?;
        let status = params["status"]
            .as_str()
            .context("missing automation status")?;
        ensure!(
            matches!(status, "ACTIVE" | "PAUSED"),
            "invalid automation status"
        );
        let missing = "Automation does not exist in the app and could not be updated. It may have been deleted manually by the user.";
        let read_error = |error: std::io::Error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                anyhow::Error::msg(missing)
            } else {
                error.into()
            }
        };
        let root = self
            .home
            .join("automations")
            .canonicalize()
            .map_err(read_error)?;
        let path = root
            .join(id)
            .join("automation.toml")
            .canonicalize()
            .map_err(read_error)?;
        ensure!(
            root.starts_with(self.home.canonicalize()?) && path.starts_with(&root),
            "automation directory escapes CODEX_HOME"
        );
        let mut db = self.database(OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        let transaction = db
            .as_mut()
            .map(|db| db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate))
            .transpose()?;
        if let Some(transaction) = &transaction {
            ensure_unowned_automation(transaction, id)?;
        }
        let original = fs::read_to_string(&path).map_err(read_error)?;
        let mut item = definition(id, &original)?;
        let mut raw: toml::Table = toml::from_str(&original)?;
        ensure!(item["status"] != "DELETED", "{missing}");
        validate_automation_edits(&item, params)?;
        patch_automation(&mut raw, params, Some(&item))?;
        let previous = item;
        item = definition(id, &toml::to_string(&raw)?)?;
        let last: Option<i64> = if let Some(transaction) = &transaction {
            transaction
                .query_row(
                    "SELECT last_run_at FROM automations WHERE id = ?",
                    [id],
                    |row| row.get(0),
                )
                .optional()?
                .flatten()
        } else {
            None
        };
        let rule = item["rrule"]
            .as_str()
            .context("missing automation recurrence")?;
        let now = chrono::Utc::now().timestamp_millis();
        // Resume always recalculates; a cached database time is never reused.
        let (next, nominal) = if status == "PAUSED" {
            ensure!(
                automation_schedule::valid(rule, now),
                "invalid automation recurrence"
            );
            (None, None)
        } else {
            // Original ZF: an unreadable salt is replaced, and a failed save still schedules this run.
            let salt_path = root.join(".run-jitter-salt");
            let salt = fs::read_to_string(&salt_path)
                .map(|salt| salt.trim().to_owned())
                .unwrap_or_default();
            let salt = if salt.is_empty() {
                let salt = device_id();
                let _ = fs::write(&salt_path, format!("{salt}\n"));
                salt
            } else {
                salt
            };
            let (next, nominal) = automation_schedule::next_run(
                rule,
                item["kind"].as_str().context("missing automation kind")?,
                id,
                now,
                rrule::Tz::LOCAL,
                &salt,
            )
            .context(automation_schedule::NO_FUTURE_RUN)?;
            (Some(next), Some(nominal))
        };
        if let Some(transaction) = &transaction {
            let mut updates = vec![
                "status=excluded.status".to_owned(),
                "next_run_at=excluded.next_run_at".to_owned(),
                "next_run_nominal_at=excluded.next_run_nominal_at".to_owned(),
                "updated_at=excluded.updated_at".to_owned(),
                "rrule=excluded.rrule".to_owned(),
                "name=excluded.name".to_owned(),
                "prompt=excluded.prompt".to_owned(),
            ];
            for (field, column) in AUTOMATION_EDIT_FIELDS.iter().copied().chain([
                ("target", "target_type"),
                ("target", "project_id"),
                ("pluginTemplateId", "plugin_template_id"),
            ]) {
                if !matches!(field, "name" | "prompt" | "rrule") && previous[field] != item[field] {
                    updates.push(format!("{column}=excluded.{column}"));
                }
            }
            let sql = format!(
                "INSERT INTO automations
             (id, name, prompt, status, next_run_at, next_run_nominal_at, last_run_at, cwds,
              target_type, project_id, rrule, model, reasoning_effort, created_at, updated_at,
              kind, target_thread_id, execution_environment, local_environment_config_path,
              plugin_template_id, notification_policy, auto_archive)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15,
                     ?16, ?17, ?18, ?19, ?20, ?21, ?22)
             ON CONFLICT(id) DO UPDATE SET {}",
                updates.join(", ")
            );
            transaction.execute(
                &sql,
                params![
                    id,
                    item["name"].as_str(),
                    item["prompt"].as_str(),
                    status,
                    next,
                    nominal,
                    last,
                    item.get("cwds")
                        .map_or_else(|| "[]".to_owned(), Value::to_string),
                    item["target"]["type"].as_str(),
                    item["target"]["projectId"].as_str(),
                    rule,
                    item["model"].as_str(),
                    item["reasoningEffort"].as_str(),
                    item["createdAt"].as_i64(),
                    now,
                    item["kind"].as_str(),
                    item["targetThreadId"].as_str(),
                    item["executionEnvironment"].as_str(),
                    item["localEnvironmentConfigPath"].as_str(),
                    item["pluginTemplateId"].as_str(),
                    item["notificationPolicy"].as_str(),
                    item["autoArchive"].as_bool().unwrap_or(false)
                ],
            )?;
        }
        raw.insert("status".into(), status.into());
        raw.insert("updated_at".into(), now.into());
        self.write_automation(id, &toml::to_string(&raw)?)?;
        if let Some(transaction) = transaction
            && let Err(error) = transaction.commit()
        {
            self.write_automation(id, &original).context(format!(
                "restore automation after database commit failed: {error}"
            ))?;
            return Err(error).context("persist automation update");
        }
        item["status"] = json!(status);
        item["updatedAt"] = json!(now);
        item["nextRunAt"] = json!(next);
        item["nextRunNominalAt"] = json!(nominal);
        item["lastRunAt"] = json!(last);
        Ok(json!({"item": item}))
    }

    /// Applies the original inbox read-state update, restricted to local, unowned automations.
    pub fn mark_inbox_read(&self, thread_id: &str, read_at: Option<i64>) -> Result<bool> {
        let Some(db) = self.database(OpenFlags::SQLITE_OPEN_READ_WRITE)? else {
            return Ok(false);
        };
        Ok(db.execute(
            "UPDATE automation_runs SET read_at = ? WHERE thread_id = ? AND automation_id IN
             (SELECT id FROM automations WHERE account_id IS NULL AND user_id IS NULL AND installation_id IS NULL)",
            params![read_at, thread_id],
        )? > 0)
    }

    fn inbox(&self, params: &Value) -> Result<Value> {
        let limit = match params.get("limit").filter(|v| !v.is_null()) {
            Some(limit) => limit
                .as_i64()
                .filter(|n| *n >= 0)
                .context("invalid inbox limit")?,
            None => 200,
        };
        let thread = params
            .get("threadId")
            .filter(|v| !v.is_null())
            .map(|v| v.as_str().context("invalid inbox threadId"))
            .transpose()?;
        let automation = params
            .get("automationId")
            .filter(|v| !v.is_null())
            .map(|v| v.as_str().context("invalid inbox automationId"))
            .transpose()?;
        let Some(db) = self.database(OpenFlags::SQLITE_OPEN_READ_ONLY)? else {
            return Ok(
                json!({"items": [], "unreadRunCounts": {"total": 0, "automationIds": [], "unreadRuns": []}}),
            );
        };
        let mut query = db.prepare(
            "SELECT r.thread_id, r.automation_id, a.name,
             COALESCE(a.name, NULLIF(r.inbox_title, ''), r.thread_title),
             COALESCE(NULLIF(r.inbox_summary, ''), r.archived_assistant_message, r.archived_user_message, a.prompt),
             r.archived_assistant_message, r.archived_user_message, r.archived_reason,
             r.source_cwd, r.read_at, r.created_at, r.status
             FROM automation_runs r JOIN automations a ON a.id = r.automation_id
             WHERE a.account_id IS NULL AND a.user_id IS NULL AND a.installation_id IS NULL
             AND r.status IN ('IN_PROGRESS', 'PENDING_REVIEW', 'ACCEPTED', 'ARCHIVED')
             AND (?1 IS NULL OR r.thread_id = ?1)
             AND (?3 IS NULL OR r.automation_id = ?3)
             ORDER BY r.status = 'IN_PROGRESS' DESC, r.status = 'PENDING_REVIEW' DESC, r.created_at DESC LIMIT ?2")?;
        let items = query.query_map(params![thread, limit, automation], |r| Ok(json!({
            "id": r.get::<_, String>(0)?, "threadId": r.get::<_, String>(0)?,
            "automationId": r.get::<_, String>(1)?, "automationName": r.get::<_, Option<String>>(2)?,
            "title": r.get::<_, Option<String>>(3)?, "description": r.get::<_, Option<String>>(4)?,
            "archivedAssistantMessage": r.get::<_, Option<String>>(5)?,
            "archivedUserMessage": r.get::<_, Option<String>>(6)?, "archivedReason": r.get::<_, Option<String>>(7)?,
            "sourceCwd": r.get::<_, Option<String>>(8)?, "readAt": r.get::<_, Option<i64>>(9)?,
            "createdAt": r.get::<_, i64>(10)?, "status": r.get::<_, String>(11)?
        })))?.collect::<rusqlite::Result<Vec<_>>>()?;
        let mut unread = db.prepare(
            "SELECT r.automation_id, r.thread_id FROM automation_runs r JOIN automations a ON a.id = r.automation_id
             WHERE r.read_at IS NULL AND r.status IN ('PENDING_REVIEW', 'ACCEPTED')
             AND a.account_id IS NULL AND a.user_id IS NULL AND a.installation_id IS NULL")?;
        let runs = unread.query_map([], |r| Ok(json!({"automationId": r.get::<_, String>(0)?, "threadId": r.get::<_, String>(1)?})))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut ids = Vec::new();
        for run in &runs {
            if !ids.contains(&run["automationId"]) {
                ids.push(run["automationId"].clone());
            }
        }
        Ok(
            json!({"items": items, "unreadRunCounts": {"total": runs.len(), "automationIds": ids, "unreadRuns": runs}}),
        )
    }
}

impl Host for LocalHost {
    fn local_preview(&self, params: &Value) -> Option<Result<(Vec<u8>, Option<String>)>> {
        Some(diff_files::preview_bytes(params))
    }

    fn take_app_tool_events(&self) -> Option<AppToolEvents> {
        self.app_tools()
            .ok()?
            .and_then(|tools| tools.subscribe_events())
    }

    fn app_tool_thread_config(
        &self,
        thread_id: &str,
        thread_source: Option<&str>,
    ) -> Result<Option<Value>> {
        #[cfg(target_os = "macos")]
        {
            let attempt = (|| -> Result<Option<Value>> {
                let registered = self
                    .app_tools
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|tools| tools.owns_thread(thread_id));
                let owned = if registered || thread_source == Some("automation") {
                    true
                } else if let Some(db) = self.database(OpenFlags::SQLITE_OPEN_READ_ONLY)? {
                    db.query_row(
                        "SELECT EXISTS(SELECT 1 FROM automation_runs AS r JOIN automations AS a ON a.id=r.automation_id WHERE r.thread_id=?1 AND a.account_id IS NULL AND a.user_id IS NULL AND a.installation_id IS NULL)
                         OR EXISTS(SELECT 1 FROM automations WHERE kind='heartbeat' AND target_thread_id=?1 AND account_id IS NULL AND user_id IS NULL AND installation_id IS NULL)",
                        [thread_id], |row| row.get::<_, bool>(0),
                    )?
                } else {
                    false
                };
                if !owned {
                    return Ok(None);
                }
                let Some(tools) = self.app_tools()? else {
                    return Ok(None);
                };
                let config = tools.thread_config()?;
                tools.register_thread(thread_id);
                Ok(Some(config))
            })();
            match attempt {
                Ok(config) => Ok(config),
                Err(error) => {
                    eprintln!(
                        "codex-gpui: optional app tools are unavailable for this thread: {error:#}"
                    );
                    Ok(None)
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (thread_id, thread_source);
            Ok(None)
        }
    }

    fn clear_inbox_unreads(&self) -> Result<()> {
        if let Some(db) = self.database(OpenFlags::SQLITE_OPEN_READ_WRITE)? {
            db.execute(
                "UPDATE automation_runs SET read_at = ? WHERE read_at IS NULL
                 AND status IN ('PENDING_REVIEW', 'ACCEPTED') AND automation_id IN
                 (SELECT id FROM automations WHERE account_id IS NULL AND user_id IS NULL AND installation_id IS NULL)",
                params![chrono::Utc::now().timestamp_millis()],
            )?;
        }
        Ok(())
    }

    fn bind_context_files(&self) -> Option<async_channel::Receiver<PathBuf>> {
        Some(self.context_files.bind())
    }

    fn prepare_projectless(&self, prompt: &str) -> Result<Workspace> {
        self.create_projectless_workspace(prompt)
    }

    fn record_projectless(&self, thread: &str, workspace: &Workspace) -> Result<()> {
        self.record_projectless_thread(thread, workspace)
    }

    fn voice_settings(&self) -> Result<voice::Settings> {
        Ok(voice::Settings::new(
            self.home.clone(),
            self.host_settings_path.clone(),
        ))
    }
    fn remote_connections(&self) -> Result<connections::SavedConnections> {
        self.saved_connections()
    }
    fn record_mobile_setup(&self) -> Result<()> {
        LocalHost::record_mobile_setup(self)
    }
    fn save_remote_connection(&self, draft: &SshDraft) -> Result<RemoteConnection> {
        self.save_connection(draft)
    }
    fn delete_remote_connection(&self, host_id: &str) -> Result<()> {
        self.delete_connection(host_id)
    }
    fn set_remote_auto_connect(&self, host_id: &str, enabled: bool) -> Result<()> {
        self.set_connection_auto_connect(host_id, enabled)
    }
    fn discover_remote_ssh(&self) -> Result<Vec<String>> {
        let home = self
            .ssh_home
            .as_deref()
            .context("Home directory is unavailable")?;
        ssh_discovery::discover(home)
    }
    fn computer_use_settings(&self) -> Result<&computer_use::ComputerUseSettings> {
        self.computer_use_settings
            .as_ref()
            .context("Computer Use settings require an explicit user home")
    }

    fn computer_use_native(&self) -> Option<Arc<computer_use_native::NativeComputerUse>> {
        Some(self.native_computer_use.clone())
    }

    fn sidebar_projects(&self) -> Result<SidebarProjects> {
        if !cfg!(windows) {
            return self.projects().map(|rows| (rows, Vec::new(), Default::default()));
        }
        #[cfg(windows)]
        let sync = self.reconcile_desktop();
        let mut state = self.project_view()?;
        let mut membership = project_sync::membership(&state);
        #[cfg(windows)]
        { (membership.sync_state, membership.sync_notice) = sync; }
        let paused = project_layout::split(&mut state).into_iter()
            .map(|(id, name, root)| PausedProject {
                id: id.into(), label: name.into(), root: root.map(Into::into),
            }).collect();
        let active = project_rows(&state, &self.home, |path, _| Ok(Some(Path::new(path).exists())))?;
        Ok((active, paused, membership))
    }

    fn arrange_project(&self, id: &str, pause: bool, target: Option<&str>) -> Result<()> {
        ensure!(cfg!(windows), "Windows only");
        self.arrange_shared(id, pause, target)
    }

    fn save_project_view(&self, id: &str, expanded: Option<bool>, order: Option<&[String]>) -> Result<()> {
        self.save_view(id,expanded,order)
    }

    fn move_chat_to_project(&self, thread: &str, id: &str) -> Result<()> {
        self.assign_chat(thread, id)
    }

    fn record_project_change(&self, kind:&str, id:&str, data:&Value)->Result<()> {
        #[cfg(windows)]
        self.record_desktop(kind,id,data)?;
        Ok(())
    }

    fn projects(&self) -> Result<Vec<Project>> {
        if cfg!(windows) {
            return project_rows(&self.project_view()?, &self.home, |path, _| Ok(Some(Path::new(path).exists())));
        }
        if let Some(bridge) = self.bridge.as_ref().filter(|b| !b.is_acp()) {
            return pollster::block_on(app_server_projects(
                bridge,
                &self.home,
                self.read_global_state()?,
                true,
            ));
        }
        let state = self.read_global_fields(
            &["local-projects", "pinned-project-ids", "project-order"], true, true,
        )?;
        project_rows(&state, &self.home, |path, _| {
            Ok(Some(Path::new(path).exists()))
        })
    }

    fn terminal_workspaces(&self, thread_id: &str, cwd: &str) -> Result<Vec<String>> {
        let state = if cfg!(windows) {
            let mut state = self.project_view()?;
            if state["thread-project-assignments"][thread_id].is_null()
                && let Some(id) = project_sync::membership(&state).owner(thread_id, cwd)
            {
                state["thread-project-assignments"][thread_id] = json!({"projectKind":"local","projectId":id});
            }
            Some(state)
        } else {
            Some(self.read_global_fields(&["local-projects", "thread-project-assignments"], false, true)?)
        };
        Ok(crate::terminal::source_directories(
            state.as_ref(),
            thread_id,
            cwd,
        ))
    }

    fn review_repositories(&self, thread: &str, cwd: &str) -> Result<Vec<ReviewRepository>> {
        diff_repositories::discover(self, thread, cwd)
    }

    fn finish_automation_run(&self, thread_id: &str, turn: &Value) -> Result<Option<bool>> {
        self.finish_run(thread_id, turn)
    }

    fn mark_automation_run_read(&self, thread_id: &str) -> Result<bool> {
        self.mark_inbox_read(thread_id, Some(chrono::Utc::now().timestamp_millis()))
    }

    fn archive_automation_run(&self, thread_id: &str) -> Result<bool> {
        if self
            .bridge
            .as_ref()
            .and_then(|bridge| bridge.automation_turn(thread_id))
            .is_some_and(|run| run.auto_archive)
        {
            return Ok(false);
        }
        let Some(db) = self.database(OpenFlags::SQLITE_OPEN_READ_WRITE)? else {
            return Ok(false);
        };
        Ok(db.execute(
            "UPDATE automation_runs SET status = 'ARCHIVED', updated_at = ?,
             archived_reason = COALESCE(archived_reason, 'auto') WHERE thread_id = ?
             AND status IN ('PENDING_REVIEW', 'ACCEPTED') AND automation_id IN
             (SELECT id FROM automations WHERE account_id IS NULL AND user_id IS NULL AND installation_id IS NULL)",
            params![chrono::Utc::now().timestamp_millis(), thread_id],
        )? > 0)
    }

    fn add_project(&self, root: &Path) -> Result<String> {
        let root = root
            .canonicalize()
            .context("resolve selected project folder")?;
        ensure!(root.is_dir(), "selected project must be a folder");
        let root = root.to_str().context("project path must be UTF-8")?;
        if let Some(bridge) = self.bridge.as_ref().filter(|b| !b.is_acp()) {
            let projects = self.projects()?;
            if !projects
                .iter()
                .any(|project| project.roots.iter().any(|p| p.as_ref() == root || Path::new(p.as_ref()).canonicalize().ok().as_deref() == Some(Path::new(root))))
            {
                let name = Path::new(root)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(root);
                pollster::block_on(bridge.initialize("codex-gpui", env!("CARGO_PKG_VERSION")))?;
                let reply: Value = pollster::block_on(bridge.request(
                    "project/import",
                    json!({"name": name, "roots": [{"path": root}], "idempotencyKey": crate::uuid_v4()}),
                ))?;
                if let Some(id)=reply["project"]["id"].as_str(){self.record_project_change("create", id,&reply)?;}
            }
            return Ok(root.to_owned());
        }
        self.update_global_state(|state| {
            if state["local-projects"].is_null() {
                state["local-projects"] = json!({});
            }
            let projects = state["local-projects"]
                .as_object_mut()
                .context("local-projects must be an object")?;
            if projects.values().any(|project| {
                project["rootPaths"].as_array().is_some_and(|roots| {
                    roots.iter().any(|path| {
                        path.as_str().is_some_and(|path| {
                            path == root
                                || Path::new(path).canonicalize().ok().as_deref()
                                    == Some(Path::new(root))
                        })
                    })
                })
            }) {
                return Ok(false);
            }
            let id = crate::uuid_v4();
            let now = chrono::Utc::now().timestamp_millis();
            let name = Path::new(root)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(root);
            projects.insert(
                id.clone(),
                json!({
                    "id": id, "name": name, "rootPaths": [root],
                    "createdAt": now, "updatedAt": now,
                }),
            );
            if state["project-order"].is_null() {
                state["project-order"] = json!([]);
            }
            state["project-order"]
                .as_array_mut()
                .context("project-order must be an array")?
                .push(id.into());
            Ok(true)
        })?;
        Ok(root.to_owned())
    }

    fn create_project(
        &self,
        name: &str,
        roots: &[PathBuf],
        appearance: Option<Value>,
        threads: &[(String, String)],
    ) -> Result<String> {
        self.create_identified_project(name, roots, appearance, threads).map(|p|p.0)
    }

    fn create_identified_project(&self,name:&str,roots:&[PathBuf],appearance:Option<Value>,threads:&[(String,String)]) -> Result<(String,Option<String>)> {
        let name = name.trim();
        let created = if roots.is_empty() {
            let folder = name.replace(['/', '\\', ':'], "-");
            let folder = folder.trim_matches(['.', ' ']);
            Some(self.new_workspace_folder(if folder.is_empty() {
                "New project"
            } else {
                folder
            })?)
        } else {
            None
        };
        let mut registered = false;
        let result = (|| {
            let mut paths = Vec::new();
            for root in created.iter().chain(roots) {
                let root = root
                    .canonicalize()
                    .with_context(|| format!("resolve project folder {}", root.display()))?;
                ensure!(root.is_dir(), "{} is not a folder", root.display());
                let root = root
                    .to_str()
                    .context("project path must be UTF-8")?
                    .to_owned();
                if !paths.contains(&root) {
                    paths.push(root);
                }
            }
            if let Some(bridge) = self.bridge.as_ref().filter(|b| !b.is_acp()) {
                let (root,reply)=pollster::block_on(create_server_row(bridge, name, &paths, appearance))?;
                registered = true;
                if let Some(id)=reply["project"]["id"].as_str(){self.record_project_change("create",id,&reply)?;}
                return Ok((root,reply["project"]["id"].as_str().map(str::to_owned)));
            }
            let threads: Vec<_> = threads
                .iter()
                .map(|(id, cwd)| {
                    let cwd = Path::new(cwd)
                        .canonicalize()
                        .ok()
                        .and_then(|path| path.to_str().map(str::to_owned))
                        .unwrap_or_else(|| cwd.clone());
                    (id, cwd)
                })
                .collect();
            self.update_global_state(|state| {
                for key in [
                    "local-projects",
                    "thread-project-assignments",
                    "project-appearances",
                ] {
                    if state[key].is_null() {
                        state[key] = json!({});
                    }
                    ensure!(state[key].is_object(), "{key} must be an object");
                }
                let owns = |project: &Value, path: &str| {
                    project["rootPaths"]
                        .as_array()
                        .is_some_and(|roots| roots.iter().any(|root| root.as_str() == Some(path)))
                };
                // `assignUnassignedThreadsBeforeProjectRootsChange`: a chat whose owner came
                // from its cwd keeps that owner once the new roots also match the cwd.
                for (id, cwd) in &threads {
                    let projectless = state["projectless-thread-ids"]
                        .as_array()
                        .is_some_and(|ids| ids.iter().any(|thread| thread == id.as_str()));
                    if projectless || !state["thread-project-assignments"][id.as_str()].is_null() {
                        continue;
                    }
                    let mut owners = state["local-projects"]
                        .as_object()
                        .into_iter()
                        .flat_map(|projects| projects.iter())
                        .filter(|(_, project)| owns(project, cwd));
                    let owner = match (owners.next(), owners.next()) {
                        (Some((owner, _)), None) => owner.clone(),
                        _ => continue,
                    };
                    state["thread-project-assignments"][id.as_str()] =
                        json!({"projectKind": "local", "projectId": owner});
                }
                let projects = state["local-projects"]
                    .as_object_mut()
                    .context("local-projects must be an object")?;
                let existing = projects.iter().find_map(|(id, project)| {
                    let stored = project["rootPaths"].as_array()?;
                    (stored.len() == paths.len() && paths.iter().all(|path| owns(project, path)))
                        .then(|| id.clone())
                });
                let id = match existing {
                    Some(id) => id,
                    None => {
                        let id = crate::uuid_v4();
                        let now = chrono::Utc::now().timestamp_millis();
                        let fallback = Path::new(&paths[0])
                            .file_name()
                            .and_then(|name| name.to_str())
                            .unwrap_or(&paths[0]);
                        projects.insert(
                            id.clone(),
                            json!({
                                "id": id,
                                "name": if name.is_empty() { fallback } else { name },
                                "rootPaths": paths, "createdAt": now, "updatedAt": now,
                            }),
                        );
                        id
                    }
                };
                if let Some(appearance) = appearance {
                    state["project-appearances"][id.as_str()] = appearance;
                }
                let mut order = vec![Value::from(id.clone())];
                order.extend(
                    state["project-order"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|other| other.as_str() != Some(&id))
                        .cloned(),
                );
                state["project-order"] = order.into();
                state["selected-project"] = json!({"type": "local", "projectId": id});
                Ok(true)
            })?;
            Ok((paths.swap_remove(0),None))
        })();
        if !registered && result.is_err()
            && let Some(folder) = &created
        {
            let _ = fs::remove_dir(folder);
        }
        result
    }

    fn set_project_pinned(&self, id: &str, pinned: bool) -> Result<()> {
        self.update_sidebar_state(true, |state| {
            let mut ids: Vec<Value> = state["pinned-project-ids"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            let present = ids.iter().any(|other| other == id);
            if present == pinned {
                return Ok(false);
            }
            if pinned {
                ids.push(id.into());
            } else {
                ids.retain(|other| other != id);
            }
            state["pinned-project-ids"] = ids.into();
            Ok(true)
        })
    }

    fn thread_emojis(&self) -> Result<Vec<(String, String)>> {
        let state = self.read_global_fields(&["sidebar-thread-metadata"], false, true)?;
        let Some(metadata) = state["sidebar-thread-metadata"].as_object() else {
            return Ok(Vec::new());
        };
        Ok(metadata
            .iter()
            .filter_map(|(id, entry)| Some((id.clone(), entry["emoji"].as_str()?.to_owned())))
            .collect())
    }

    fn set_thread_emoji(&self, thread: &str, emoji: Option<&str>) -> Result<()> {
        self.update_global_state(|state| {
            if !state["sidebar-thread-metadata"].is_object() {
                state["sidebar-thread-metadata"] = json!({});
            }
            let entry = &mut state["sidebar-thread-metadata"][thread];
            if entry["emoji"].as_str() == emoji {
                return Ok(false);
            }
            match emoji {
                Some(emoji) => entry["emoji"] = emoji.into(),
                None => {
                    if let Some(fields) = entry.as_object_mut() {
                        fields.remove("emoji");
                    }
                }
            }
            Ok(true)
        })
    }

    fn fetch(&self, request: &Request) -> Result<Value> {
        let Request::Fetch { method, url, body } = request else {
            bail!("authenticated remote HTTP is unsupported by LocalHost");
        };
        ensure!(method == "POST", "unsupported host method: {method}");
        let endpoint = url
            .strip_prefix("vscode://codex/")
            .context("unsupported host URL")?;
        let params: Value = if body.is_empty() {
            json!({})
        } else {
            serde_json::from_str(body)?
        };
        ensure!(params.is_object(), "host parameters must be an object");
        ensure!(
            automation_source::Source::from_params(&params)? == automation_source::Source::Local,
            "cloud automation storage is unavailable through LocalHost"
        );
        ensure!(
            params.get("hostId").is_none_or(|id| id == "local"),
            "remote host is unsupported by LocalHost"
        );
        let body = match endpoint {
            "codex-agents-md" => self.agents_md()?,
            "codex-agents-md-save" => self.save_agents_md(
                params["contents"]
                    .as_str()
                    .context("missing instructions contents")?,
            )?,
            "electron-onboarding-skip-workspace" => self.onboarding_workspace()?,
            "get-global-state" => {
                let key = params["key"].as_str().context("missing global state key")?;
                let value = self
                    .read_global_fields(&[key], false, true)?
                    .get_mut(key)
                    .map(Value::take)
                    .unwrap_or(Value::Null);
                Value::Object(serde_json::Map::from_iter([("value".into(), value)]))
            }
            "sidebar-customization-save" => {
                let mut layout = Value::Null;
                self.update_global_state(|state| {
                    layout = crate::destinations::edit_customization(
                        &mut state["electron-persisted-atom-state"],
                        &params,
                    )?;
                    Ok(true)
                })?;
                layout
            }
            "list-automations" => self.automations()?,
            "automation-create" => self.create_automation(&params)?,
            "automation-delete" => self.delete_automation(&params)?,
            "automation-update" => self.update_automation(&params)?,
            "automation-run-now" => self.automation_run_now(&params)?,
            "start-suggested-task" => self.start_suggested_task(&params)?,
            "apply-automation-proposal" => {
                let tools = self
                    .app_tools()?
                    .context("Native app tools are unavailable")?;
                let thread = params["threadId"].as_str().context("missing threadId")?;
                tools.register_thread(thread);
                let saved = tools.apply_proposal(&params["arguments"], thread)?;
                let item = self.automations()?["items"]
                    .as_array()
                    .and_then(|items| {
                        items
                            .iter()
                            .find(|item| item["id"] == saved["automationId"])
                    })
                    .cloned()
                    .context("The saved scheduled task could not be loaded")?;
                json!({"item": item})
            }
            "inbox-items" => self.inbox(&params)?,
            "inbox-automation-runs-mark-all-read" => {
                let id = params["automationId"]
                    .as_str()
                    .context("missing automationId")?;
                let changed = if let Some(db) = self.database(OpenFlags::SQLITE_OPEN_READ_WRITE)? {
                    db.execute(
                        "UPDATE automation_runs SET read_at = ?1 WHERE automation_id = ?2
                         AND read_at IS NULL AND status IN ('PENDING_REVIEW', 'ACCEPTED')
                         AND automation_id IN (SELECT id FROM automations WHERE account_id IS NULL
                         AND user_id IS NULL AND installation_id IS NULL)",
                        params![chrono::Utc::now().timestamp_millis(), id],
                    )?
                } else {
                    0
                };
                json!({"changed": changed})
            }
            "automation-run-archive" => {
                let automation = params["automationId"]
                    .as_str()
                    .context("missing automationId")?;
                let thread = params["threadId"].as_str().context("missing threadId")?;
                let db = self
                    .database(OpenFlags::SQLITE_OPEN_READ_WRITE)?
                    .context("missing run store")?;
                let changed = db.execute(
                    "UPDATE automation_runs SET status = 'ARCHIVED', updated_at = ?1
                     WHERE automation_id = ?2 AND thread_id = ?3
                     AND status IN ('PENDING_REVIEW', 'ACCEPTED')
                     AND automation_id IN (SELECT id FROM automations WHERE account_id IS NULL
                     AND user_id IS NULL AND installation_id IS NULL)",
                    params![chrono::Utc::now().timestamp_millis(), automation, thread],
                )?;
                ensure!(changed == 1, "Run is not an eligible local run");
                json!({})
            }
            "apply-patch" => git::apply_cloud_patch(&params)?,
            "local-environments" => environments::list(Path::new(
                params["workspaceRoot"]
                    .as_str()
                    .context("missing workspace root")?,
            ))?,
            "local-environment-config" => environments::read(Path::new(
                params["configPath"]
                    .as_str()
                    .context("missing environment path")?,
            ))?,
            "local-environment-actions" => environments::actions(
                self,
                Path::new(
                    params["workspaceRoot"]
                        .as_str()
                        .context("missing workspace root")?,
                ),
            )?,
            "local-environment-config-save" => environments::save(&params)?,
            "local-environment-select" => self.select_environment(
                params["workspaceRoot"]
                    .as_str()
                    .context("missing workspace root")?,
                params
                    .get("configPath")
                    .context("missing environment path")?,
            )?,
            "codex-worktrees" => self.worktrees()?,
            "thread-worktree-info" => git::thread_worktree_info(&params)?,
            "move-thread-to-local" | "move-thread-to-worktree" => {
                let mut params = params.clone();
                params["toLocal"] = json!(endpoint == "move-thread-to-local");
                git::move_thread(&params, &self.home.join("worktrees"))?
            }
            "rollback-thread-move" => git::rollback_move(&params)?,
            "restore-worktree" => git::restore_thread_worktree(&params)?,
            "worktree-delete" => {
                self.delete_worktree(params["worktree"].as_str().context("missing worktree")?)?
            }
            "git-pr-watch-update" => self.update_pr_watchers(&params)?,
            "git-root" | "git-changes" | "git-stage" | "git-unstage" | "git-revert"
            | "git-init-repo" | "git-commit-status" | "git-commit-diff" | "git-commit"
            | "git-push" | "git-checkout" | "git-cat-file" | "git-review-patch"
            | "git-file-url" | "git-blame-file" | "git-review-commits" => {
                git::fetch(endpoint, &params)?
            }
            "gh-cli-status"
            | "gh-current-user"
            | "glab-current-user"
            | "gh-pr-search"
            | "gh-pr-detail"
            | "gh-pr-patch"
            | "gh-pr-media"
            | "gh-pr-state"
            | "gh-create-pr"
            | "gh-thread-pr"
            | "gh-thread-compare"
            | "gh-pr-repair"
            | "pull-request-chat"
            | "pull-request-chat-link" => github_pull_requests::fetch(self, endpoint, &params)?,
            "create-worktree" => self.create_worktree(&params)?,
            "set-worktree-owner-thread" | "worktree-set-owner-thread" => {
                let worktree = params["worktree"].as_str().context("missing worktree")?;
                let thread = params["conversationId"]
                    .as_str()
                    .context("missing conversationId")?;
                git::set_owner_thread(Path::new(worktree), thread)
                    .context("Failed to set thread worktree owner")?;
                json!({"success": true})
            }
            "open-in" => self.open_in(&params)?,
            "add-context-file" => self.context_files.add(&params)?,
            "open-in-targets" => self.open_in_targets(&params)?,
            "discover-remote-ssh-connections" => {
                let home = self
                    .ssh_home
                    .as_deref()
                    .context("Home directory is unavailable")?;
                json!({"sshAliases": ssh_discovery::discover(home)?})
            }
            "read-file" => diff_files::text(&params)?,
            "read-file-binary" => diff_files::binary(&params)?,
            "read-git-file-binary" => diff_files::git_binary(&params)?,
            "write-file" => diff_files::write(&params)?,
            "recommended-skills" => skills::recommended(&self.home, &params),
            "install-recommended-skill" => skills::install(&self.home, &params),
            "custom-pets" => json!({ "pets": crate::pets::load(&self.home)? }),
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            "workspace-directory-entries" => directories::read(&params)?,
            "native-desktop-apps" => json!({"apps": native_apps::list(&params)?}),
            "native-desktop-app-by-bundle-id" => {
                json!({"app": native_apps::by_bundle_id(&params)?})
            }
            "paths-exist" => {
                let paths: Vec<String> =
                    serde_json::from_value(params.get("paths").cloned().unwrap_or(json!([])))?;
                let mut existing = Vec::new();
                for path in paths {
                    if Path::new(&path).try_exists()? {
                        existing.push(path);
                    }
                }
                json!({"existingPaths": existing})
            }
            _ => bail!("unsupported local host endpoint: {endpoint}"),
        };
        Ok(
            json!({"type": "fetch-response", "responseType": "success", "status": 200,
            "headers": {"content-type": "application/json"}, "bodyJsonString": body.to_string()}),
        )
    }
}

/// The sign-in the cloud transport attaches: the ChatGPT token and the workspace route.
#[derive(Clone)]
pub struct Credentials {
    pub token: String,
    /// `account/read.workspaceRouting.backendOrigin`; `None` keeps the configured base URL.
    pub backend_origin: Option<String>,
    /// `accountRoutingOverride` unless it is `NO_CONSTRAINT`.
    pub routing_override: Option<String>,
}

/// Loads the sign-in; `true` asks for a refreshed token. `None` means no ChatGPT sign-in.
pub type CredentialSource = Box<dyn Fn(bool) -> Result<Option<Credentials>> + Send + Sync>;

/// The token and workspace route that `codex app-server` holds, read like the original's
/// `getAuthToken` (`getAuthStatus` with `includeToken`) and `getBackendRequestAuth`
/// (`account/read`). API-key and signed-out accounts yield `None`.
pub fn app_server_credentials(bridge: Arc<Bridge>) -> CredentialSource {
    Box::new(move |refresh| {
        pollster::block_on(async {
            let params = json!({"includeToken": true, "refreshToken": refresh});
            let status: Value = bridge.request("getAuthStatus", params).await?;
            if !matches!(
                status["authMethod"].as_str(),
                Some("chatgpt" | "chatgptAuthTokens")
            ) {
                return Ok(None);
            }
            let Some(token) = status["authToken"].as_str() else {
                return Ok(None);
            };
            let account: Value = bridge
                .request("account/read", json!({"refreshToken": false}))
                .await?;
            let routing = &account["workspaceRouting"];
            Ok(Some(Credentials {
                token: token.to_owned(),
                backend_origin: routing["backendOrigin"].as_str().map(str::to_owned),
                routing_override: routing["accountRoutingOverride"]
                    .as_str()
                    .filter(|o| *o != "NO_CONSTRAINT")
                    .map(str::to_owned),
            }))
        })
    })
}

type Headers = Vec<(String, String)>;
/// An `httpFetch` failure the original reports as an error response: `(status, message)`.
type Refusal = (u16, String);

/// `LocalHost` plus the original's `httpFetch` service for the ChatGPT backend.
pub struct CloudHost {
    local: LocalHost,
    credentials: CredentialSource,
    cached: Mutex<Option<Credentials>>,
    base_url: String,
    // ponytail: in memory; the original persists it in global state across runs.
    integrity_state: Mutex<Option<String>>,
    // ponytail: a fresh `oai-did` per process; the original persists the device id.
    device_id: String,
    agent: ureq::Agent,
}

impl CloudHost {
    /// `base_url` is the ChatGPT backend root, like `https://chatgpt.com/backend-api`.
    pub fn new(
        local: LocalHost,
        credentials: CredentialSource,
        base_url: impl Into<String>,
    ) -> Self {
        // No overall deadline, like `fetchHttp`: a suggested-task conversation start streams
        // its answer, and the reply is only complete once the stream closes.
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(30)))
            .build()
            .into();
        Self {
            local,
            credentials,
            cached: Mutex::new(None),
            base_url: base_url.into(),
            integrity_state: Mutex::new(None),
            device_id: device_id(),
            agent,
        }
    }

    /// `$CODEX_API_BASE_URL`, else the production backend, like the original's `$t`.
    pub fn from_env(credentials: CredentialSource) -> Self {
        let base = std::env::var("CODEX_API_BASE_URL")
            .ok()
            .filter(|u| !u.trim().is_empty())
            .unwrap_or_else(|| "https://chatgpt.com/backend-api".into());
        Self::new(LocalHost::from_env(), credentials, base)
    }

    /// Lets the local endpoints that start app-server work (`automation-run-now`) run.
    pub fn with_bridge(mut self, bridge: Arc<Bridge>) -> Self {
        self.local = self.local.with_bridge(bridge);
        self
    }

    pub fn with_settings(mut self, settings: Option<crate::host_settings::Settings>) -> Self {
        self.local = self.local.with_settings(settings);
        self
    }

    /// Cached sign-in, reloaded on `refresh`. Failures carry the original's messages only.
    fn credentials(&self, refresh: bool) -> std::result::Result<Credentials, Refusal> {
        let mut cached = self.cached.lock().unwrap_or_else(PoisonError::into_inner);
        if !refresh && let Some(credentials) = cached.as_ref() {
            return Ok(credentials.clone());
        }
        let loaded = (self.credentials)(refresh).map_err(|_| {
            if refresh {
                (401, "Failed to refresh authentication token".to_owned())
            } else {
                (432, "Failed to retrieve authentication token".to_owned())
            }
        })?;
        cached.clone_from(&loaded);
        loaded.ok_or_else(|| (500, "No authenticated workspace is available".to_owned()))
    }

    /// The original's `fetchHttp`: wire problems become error responses, not `Err`.
    fn http(&self, request: &Value) -> Result<Value> {
        let url = request["url"].as_str().context("HTTP request has no url")?;
        let value = match self.send(url, request) {
            Ok(value) => value,
            Err((status, error)) => json!({
                "type": "fetch-response", "responseType": "error",
                "status": status, "error": error, "responseStatus": null
            }),
        };
        let mut result = json!({"fn": false, "calls": []});
        result["value"] = value;
        Ok(result)
    }

    /// The original's `performDesktopFetch` for one request, with its single 401 retry.
    fn send(&self, url: &str, request: &Value) -> std::result::Result<Value, Refusal> {
        self.send_response(url, request, None)
            .and_then(|response| wire(response, request["returnErrorResponse"] == true))
    }

    fn send_response(
        &self,
        url: &str,
        request: &Value,
        body_timeout: Option<Duration>,
    ) -> std::result::Result<ureq::http::Response<ureq::Body>, Refusal> {
        let method = request["method"]
            .as_str()
            .unwrap_or("GET")
            .to_ascii_uppercase();
        let body = request["body"].as_str().map(str::to_owned);
        let timeout = request["timeoutMs"].as_u64().map(Duration::from_millis);
        let binary_body = request["bodyBase64"]
            .as_str()
            .map(|body| {
                STANDARD
                    .decode(body)
                    .map_err(|error| (400, error.to_string()))
            })
            .transpose()?;
        let mut headers: Headers = request["headers"]
            .as_object()
            .map(|h| {
                h.iter()
                    .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                    .collect()
            })
            .unwrap_or_default();
        let resolved = if url.starts_with("http://") || url.starts_with("https://") {
            url.to_owned()
        } else {
            format!(
                "{}/{}",
                self.base_url.trim_end_matches('/'),
                url.trim_start_matches('/')
            )
        };
        let target = Url::parse(&resolved).map_err(|e| (400, format!("Invalid URL: {e}")))?;
        let attach_auth = take_flag(&mut headers, "X-OpenAI-Attach-Auth");
        let surface = take_flag(&mut headers, "X-OpenAI-Attach-Desktop-Surface");
        let device_check = take_flag(&mut headers, "X-OpenAI-Attach-DeviceCheck-Token");
        let integrity = take_flag(&mut headers, "X-OpenAI-Attach-Integrity-State");
        let expected_account = take_header(&mut headers, "X-OpenAI-Expected-Account-Id");
        take_header(&mut headers, "X-OpenAI-Account-Routing-Override");
        let allowed = auth_allowed(&target, &self.base_url);
        let attach_auth = (attach_auth || (allowed && infers_auth(target.path())))
            && !has_header(&headers, "Authorization");
        let refusals = [
            (
                attach_auth && !allowed,
                "Refusing to attach authentication to non-OpenAI URL",
            ),
            (
                surface && !allowed,
                "Refusing to attach desktop surface to non-OpenAI URL",
            ),
            (
                device_check,
                "DeviceCheck tokens are unavailable on this host",
            ),
            (
                integrity && !allowed,
                "Refusing to attach integrity state to non-OpenAI URL",
            ),
        ];
        if let Some((_, message)) = refusals.into_iter().find(|(refused, _)| *refused) {
            return Err((400, message.into()));
        }
        if let Some(body) = &body
            && !has_header(&headers, "Content-Type")
            && body.trim_start().starts_with(['{', '['])
            && serde_json::from_str::<Value>(body).is_ok()
        {
            set_header(&mut headers, "Content-Type", "application/json");
        }
        if surface {
            if !has_header(&headers, "originator") {
                set_header(&mut headers, "originator", "Codex Desktop");
            }
            if !has_header(&headers, "User-Agent") {
                set_header(&mut headers, "User-Agent", user_agent());
            }
        }
        let expected_identity = request.get("expectedIdentity").filter(|v| v.is_object());
        let mut retry = request["retry"] != "never";
        let mut credentials = attach_auth.then(|| self.credentials(false)).transpose()?;
        loop {
            let mut headers = headers.clone();
            let mut target = target.clone();
            if let Some(credentials) = &credentials {
                let claims = claims(&credentials.token);
                if let Some(expected) = &expected_account
                    && claims.account_id.as_deref() != Some(expected)
                {
                    return Err((
                        409,
                        "The authenticated account changed before the request could be sent."
                            .into(),
                    ));
                }
                if let Some(identity) = expected_identity
                    && (identity["accountId"].as_str() != claims.principal_account.as_deref()
                        || identity["userId"].as_str() != claims.user_id.as_deref())
                {
                    return Err((499, "Authenticated principal changed".into()));
                }
                set_header(
                    &mut headers,
                    "Authorization",
                    format!("Bearer {}", credentials.token),
                );
                if let Some(account) = &claims.account_id {
                    set_header(&mut headers, "ChatGPT-Account-Id", account);
                }
                if claims.fedramp {
                    set_header(&mut headers, "X-OpenAI-Fedramp", "true");
                } else {
                    take_header(&mut headers, "X-OpenAI-Fedramp");
                }
                if let Some(origin) = &credentials.backend_origin {
                    let query = target.query().map(|q| format!("?{q}")).unwrap_or_default();
                    target = Url::parse(&format!("{origin}{}{query}", target.path()))
                        .map_err(|e| (400, format!("Invalid workspace route: {e}")))?;
                }
                if let Some(route) = &credentials.routing_override {
                    set_header(&mut headers, "X-OpenAI-Account-Routing-Override", route);
                }
            }
            let state = integrity
                .then(|| {
                    self.integrity_state
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .clone()
                })
                .flatten();
            if let Some(state) = &state {
                set_header(&mut headers, "X-OAI-IS", state);
            }
            let mut builder = ureq::http::Request::builder()
                .method(method.as_str())
                .uri(target.as_str());
            for (name, value) in &headers {
                builder = builder.header(name.as_str(), value.as_str());
            }
            let bad = |e: ureq::http::Error| (400, e.to_string());
            let response = match (&binary_body, &body) {
                (Some(body), _) => self.run_request(
                    builder.body(body.clone()).map_err(bad)?,
                    body_timeout,
                    timeout,
                ),
                (None, Some(body)) => self.run_request(
                    builder.body(body.clone()).map_err(bad)?,
                    body_timeout,
                    timeout,
                ),
                (None, None) => {
                    self.run_request(builder.body(()).map_err(bad)?, body_timeout, timeout)
                }
            }
            .map_err(|e| (500, e.to_string()))?;
            if integrity {
                self.store_integrity_update(&response, state.as_deref());
            }
            if response.status() == 401 && credentials.is_some() && retry {
                retry = false;
                credentials = Some(self.credentials(true)?);
                continue;
            }
            return Ok(response);
        }
    }

    fn run_request<B: ureq::AsSendBody>(
        &self,
        request: ureq::http::Request<B>,
        body_timeout: Option<Duration>,
        timeout: Option<Duration>,
    ) -> std::result::Result<ureq::http::Response<ureq::Body>, ureq::Error> {
        use ureq::RequestExt as _;
        request
            .with_agent(&self.agent)
            .configure()
            .timeout_recv_body(body_timeout)
            .timeout_global(timeout)
            .build()
            .run()
    }

    /// Keeps `X-OAI-IS-Update` only when the state it answers is the one this host sent.
    fn store_integrity_update(
        &self,
        response: &ureq::http::Response<ureq::Body>,
        sent: Option<&str>,
    ) {
        let Some(next) = response
            .headers()
            .get("x-oai-is-update")
            .and_then(|v| v.to_str().ok())
            .filter(|s| valid_integrity_state(s))
        else {
            return;
        };
        let mut current = self
            .integrity_state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if current.as_deref().filter(|s| valid_integrity_state(s)) == sent {
            *current = Some(next.to_owned());
        }
    }
}

impl Host for CloudHost {
    fn local_preview(&self, params: &Value) -> Option<Result<(Vec<u8>, Option<String>)>> {
        self.local.local_preview(params)
    }

    fn take_app_tool_events(&self) -> Option<AppToolEvents> {
        self.local.take_app_tool_events()
    }

    fn app_tool_thread_config(
        &self,
        thread_id: &str,
        thread_source: Option<&str>,
    ) -> Result<Option<Value>> {
        self.local.app_tool_thread_config(thread_id, thread_source)
    }

    fn clear_inbox_unreads(&self) -> Result<()> {
        self.local.clear_inbox_unreads()
    }

    fn bind_context_files(&self) -> Option<async_channel::Receiver<PathBuf>> {
        self.local.bind_context_files()
    }

    fn prepare_projectless(&self, prompt: &str) -> Result<Workspace> {
        self.local.prepare_projectless(prompt)
    }

    fn record_projectless(&self, thread: &str, workspace: &Workspace) -> Result<()> {
        self.local.record_projectless(thread, workspace)
    }
    fn remote_connections(&self) -> Result<connections::SavedConnections> {
        self.local.remote_connections()
    }
    fn record_mobile_setup(&self) -> Result<()> {
        self.local.record_mobile_setup()
    }
    fn save_remote_connection(&self, draft: &SshDraft) -> Result<RemoteConnection> {
        self.local.save_remote_connection(draft)
    }
    fn delete_remote_connection(&self, host_id: &str) -> Result<()> {
        self.local.delete_remote_connection(host_id)
    }
    fn set_remote_auto_connect(&self, host_id: &str, enabled: bool) -> Result<()> {
        self.local.set_remote_auto_connect(host_id, enabled)
    }
    fn discover_remote_ssh(&self) -> Result<Vec<String>> {
        self.local.discover_remote_ssh()
    }
    fn computer_use_settings(&self) -> Result<&computer_use::ComputerUseSettings> {
        self.local.computer_use_settings()
    }

    fn computer_use_native(&self) -> Option<Arc<computer_use_native::NativeComputerUse>> {
        self.local.computer_use_native()
    }

    fn invalidate_identity(&self) {
        *self.cached.lock().unwrap_or_else(PoisonError::into_inner) = None;
        *self
            .integrity_state
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
    }

    fn projects(&self) -> Result<Vec<Project>> {
        self.local.projects()
    }

    fn sidebar_projects(&self) -> Result<SidebarProjects> {
        self.local.sidebar_projects()
    }

    fn arrange_project(&self, id: &str, pause: bool, target: Option<&str>) -> Result<()> {
        self.local.arrange_project(id, pause, target)
    }

    fn save_project_view(&self, id: &str, expanded: Option<bool>, order: Option<&[String]>) -> Result<()> {
        self.local.save_project_view(id,expanded,order)
    }

    fn move_chat_to_project(&self, thread: &str, id: &str) -> Result<()> {
        self.local.move_chat_to_project(thread, id)
    }

    fn record_project_change(&self,kind:&str,id:&str,data:&Value)->Result<()> {
        self.local.record_project_change(kind,id,data)
    }

    fn terminal_workspaces(&self, thread_id: &str, cwd: &str) -> Result<Vec<String>> {
        self.local.terminal_workspaces(thread_id, cwd)
    }

    fn review_repositories(&self, thread: &str, cwd: &str) -> Result<Vec<ReviewRepository>> {
        self.local.review_repositories(thread, cwd)
    }

    fn add_project(&self, root: &Path) -> Result<String> {
        self.local.add_project(root)
    }

    fn create_project(
        &self,
        name: &str,
        roots: &[PathBuf],
        appearance: Option<Value>,
        threads: &[(String, String)],
    ) -> Result<String> {
        self.local.create_project(name, roots, appearance, threads)
    }
    fn create_identified_project(&self,name:&str,roots:&[PathBuf],appearance:Option<Value>,threads:&[(String,String)]) -> Result<(String,Option<String>)> {
        self.local.create_identified_project(name,roots,appearance,threads)
    }

    fn set_project_pinned(&self, id: &str, pinned: bool) -> Result<()> {
        self.local.set_project_pinned(id, pinned)
    }

    fn thread_emojis(&self) -> Result<Vec<(String, String)>> {
        self.local.thread_emojis()
    }

    fn set_thread_emoji(&self, thread: &str, emoji: Option<&str>) -> Result<()> {
        self.local.set_thread_emoji(thread, emoji)
    }

    fn finish_automation_run(&self, thread_id: &str, turn: &Value) -> Result<Option<bool>> {
        self.local.finish_run(thread_id, turn)
    }

    fn mark_automation_run_read(&self, thread_id: &str) -> Result<bool> {
        self.local.mark_automation_run_read(thread_id)
    }

    fn archive_automation_run(&self, thread_id: &str) -> Result<bool> {
        self.local.archive_automation_run(thread_id)
    }

    fn fetch(&self, request: &Request) -> Result<Value> {
        match request {
            Request::Http(http) => self.http(http),
            Request::Fetch { method, url, body } if url.starts_with("vscode://codex/cloud-") => {
                ensure!(method == "POST", "unsupported host method: {method}");
                let params: Value = serde_json::from_str(body)?;
                ensure!(params.is_object(), "host parameters must be an object");
                let endpoint = url.strip_prefix("vscode://codex/cloud-").unwrap();
                let body = automation_source::fetch(self, endpoint, &params)?;
                Ok(json!({
                    "type": "fetch-response",
                    "responseType": "success",
                    "status": 200,
                    "headers": {"content-type": "application/json"},
                    "bodyJsonString": body.to_string()
                }))
            }
            Request::Fetch { method, url, .. } if url == CHANGELOG_FEED => {
                ensure!(method == "GET", "unsupported changelog method: {method}");
                // `credentials: omit`, and no redirect: the original rejects another origin.
                let mut response = self
                    .agent
                    .get(CHANGELOG_FEED)
                    .config()
                    .max_redirects(0)
                    .build()
                    .call()?;
                Ok(json!({
                    "type": "fetch-response",
                    "responseType": "success",
                    "status": response.status().as_u16(),
                    "headers": {"content-type": "application/json"},
                    "bodyJsonString": response.body_mut().read_to_string()?
                }))
            }
            Request::Fetch { .. } => self.local.fetch(request),
        }
    }

    fn stream(
        &self,
        request: &Request,
        cancelled: &std::sync::atomic::AtomicBool,
        on_event: &mut dyn FnMut(Option<&str>, Value) -> bool,
    ) -> Result<()> {
        let Request::Http(request) = request else {
            bail!("streams require HTTP transport");
        };
        let url = request["url"].as_str().context("HTTP request has no url")?;
        // A ChatGPT turn (`chatgptSse`) cannot be polled again: a second POST starts a new turn.
        let budget = if request["chatgptSse"].is_object() {
            600
        } else {
            30
        };
        let mut response = self
            // ponytail: renew streams after the budget; asynchronous I/O can replace this bounded blocking read.
            .send_response(url, request, Some(Duration::from_secs(budget)))
            .map_err(|(status, message)| {
                anyhow::anyhow!("stream HTTP status {status}: {message}")
            })?;
        ensure!(
            response.status().is_success(),
            "stream HTTP status {}",
            response.status()
        );
        match event_stream(
            std::io::BufReader::new(response.body_mut().as_reader()),
            cancelled,
            on_event,
        ) {
            Err(error)
                if error.chain().any(|cause| {
                    matches!(
                        cause.downcast_ref::<ureq::Error>(),
                        Some(ureq::Error::Timeout(ureq::Timeout::RecvBody))
                    )
                }) =>
            {
                Ok(())
            }
            result => result,
        }
    }

    fn supports_cloud_search(&self) -> bool {
        true
    }

    fn pending_worktree_archives(&self, thread_id: &str) -> Result<Vec<PendingArchive>> {
        let Some(identity) = self.identity() else {
            return Ok(Vec::new());
        };
        let owner = serde_json::to_string(&[identity.account_id, identity.user_id])?;
        self.local.queued_archives(&owner, thread_id)
    }

    fn identity(&self) -> Option<Identity> {
        let claims = claims(&self.credentials(false).ok()?.token);
        Some(Identity {
            account_id: claims.principal_account?,
            user_id: claims.user_id?,
            device_id: self.device_id.clone(),
        })
    }

    fn account_user_id(&self) -> Option<String> {
        claims(&self.credentials(false).ok()?.token).account_user_id
    }
}

fn event_stream(
    reader: impl std::io::BufRead,
    cancelled: &std::sync::atomic::AtomicBool,
    on_event: &mut dyn FnMut(Option<&str>, Value) -> bool,
) -> Result<()> {
    if cancelled.load(std::sync::atomic::Ordering::Acquire) {
        return Ok(());
    }
    let mut data = String::new();
    let mut name: Option<String> = None;
    for line in reader.lines() {
        if cancelled.load(std::sync::atomic::Ordering::Acquire) {
            return Ok(());
        }
        let line = line?;
        if line.is_empty() {
            if !data.is_empty() {
                if data.trim() == "[DONE]" {
                    return Ok(());
                }
                let event = serde_json::from_str(data.trim_end())?;
                if !on_event(name.as_deref(), event) {
                    return Ok(());
                }
                data.clear();
            }
            name = None;
        } else if let Some(value) = line.strip_prefix("data:") {
            data.push_str(value.strip_prefix(' ').unwrap_or(value));
            data.push('\n');
        } else if let Some(value) = line.strip_prefix("event:") {
            name = Some(value.trim().to_owned());
        }
    }
    if !data.is_empty() && data.trim() != "[DONE]" {
        on_event(name.as_deref(), serde_json::from_str(data.trim_end())?);
    }
    Ok(())
}

/// A random v4 UUID from the standard library's hasher keys.
pub(crate) fn device_id() -> String {
    use std::hash::{BuildHasher as _, RandomState};
    let a = (RandomState::new().hash_one(0u8) & !0xf000) | 0x4000;
    let b = (RandomState::new().hash_one(1u8) & !(0xc << 60)) | (0x8 << 60);
    format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        a >> 32,
        (a >> 16) & 0xffff,
        a & 0xffff,
        b >> 48,
        b & 0xffff_ffff_ffff
    )
}

/// The recorded wire shape: `__response` for deliverable responses, else the error object.
fn wire(
    mut response: ureq::http::Response<ureq::Body>,
    return_error_response: bool,
) -> std::result::Result<Value, Refusal> {
    let status = response.status().as_u16();
    let text = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_none_or(|t| {
            ["json", "text", "xml", "javascript"]
                .iter()
                .any(|k| t.contains(k))
        });
    let mut headers: Vec<(String, String)> = response
        .headers()
        .iter()
        .map(|(k, v)| {
            (
                k.to_string(),
                String::from_utf8_lossy(v.as_bytes()).into_owned(),
            )
        })
        .collect();
    headers.sort();
    let bytes = response
        .body_mut()
        .read_to_vec()
        .map_err(|e| (500, e.to_string()))?;
    if (200..300).contains(&status) || status == 304 || return_error_response {
        let mut wire = json!({"status": status, "statusText": "", "headers": headers});
        if text {
            wire["body"] = String::from_utf8(bytes)
                .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned())
                .into();
        } else {
            wire["base64"] = STANDARD.encode(&bytes).into();
        }
        let mut result = json!({"response": {}});
        result["response"]["__response"] = wire;
        return Ok(result);
    }
    let error = if bytes.is_empty() {
        format!("Request failed with status {status}")
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    };
    Ok(json!({
        "type": "fetch-response", "responseType": "error",
        "status": status, "error": error, "responseStatus": status
    }))
}

/// The token's `https://api.openai.com/auth` claims (`Kn` and `qn` in the original).
struct Claims {
    /// `chatgpt_account_id`: the `ChatGPT-Account-Id` header and expected-account check.
    account_id: Option<String>,
    /// `chatgpt_account_id`, else `account_id`: the authenticated principal.
    principal_account: Option<String>,
    /// `chatgpt_user_id`, else `user_id`.
    user_id: Option<String>,
    /// `chatgpt_account_user_id`, else `account_user_id`.
    account_user_id: Option<String>,
    fedramp: bool,
}

fn claims(token: &str) -> Claims {
    let json = token
        .split('.')
        .nth(1)
        .and_then(|payload| URL_SAFE_NO_PAD.decode(payload).ok())
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .unwrap_or_default();
    let auth = &json["https://api.openai.com/auth"];
    let text = |key: &str| auth[key].as_str().map(str::to_owned);
    Claims {
        account_id: text("chatgpt_account_id"),
        principal_account: text("chatgpt_account_id").or_else(|| text("account_id")),
        user_id: text("chatgpt_user_id").or_else(|| text("user_id")),
        account_user_id: text("chatgpt_account_user_id").or_else(|| text("account_user_id")),
        fedramp: auth["chatgpt_account_is_fedramp"] == true,
    }
}

/// `isDesktopAuthAllowedUrl`: OpenAI hosts, the configured backend, and local development.
fn auth_allowed(url: &Url, base_url: &str) -> bool {
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    let host = url.host_str().unwrap_or_default();
    if host == "localhost" && matches!(url.port(), None | Some(8000)) {
        return true;
    }
    if host == "status.openai.com" {
        return false;
    }
    host == "openai.com"
        || host.ends_with(".openai.com")
        || Url::parse(base_url).is_ok_and(|base| base.origin() == url.origin())
        || host == "chatgpt.com"
        || (host.ends_with(".chatgpt.com") && !host.starts_with("ab."))
}

/// `shouldInferCodexApiAuth`: Codex API paths are authenticated without the attach header.
fn infers_auth(path: &str) -> bool {
    let path = path.trim_end_matches('/');
    [
        "/wham",
        "/api/wham",
        "/backend-api/wham",
        "/backend-api/estuary/content",
    ]
    .iter()
    .any(|root| path == *root || path.starts_with(&format!("{root}/")))
}

fn valid_integrity_state(state: &str) -> bool {
    let parts: Vec<&str> = state.split('.').collect();
    state.len() <= 2048
        && parts.len() == 4
        && parts[0] == "ois1"
        && parts[1..].iter().all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        })
}

pub(crate) fn user_agent() -> String {
    let os = match std::env::consts::OS {
        "macos" => "Mac OS",
        "windows" => "Windows",
        "linux" => "Linux",
        other => other,
    };
    let version = env!("CARGO_PKG_VERSION");
    format!("Codex Desktop/{version} ({os}; {})", std::env::consts::ARCH)
}

fn has_header(headers: &[(String, String)], name: &str) -> bool {
    headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(name))
}

fn take_header(headers: &mut Headers, name: &str) -> Option<String> {
    let index = headers
        .iter()
        .position(|(k, _)| k.eq_ignore_ascii_case(name))?;
    Some(headers.remove(index).1)
}

/// The original's `pc`: present and not `0`/`false`.
fn take_flag(headers: &mut Headers, name: &str) -> bool {
    take_header(headers, name).is_some_and(|v| v != "0" && !v.eq_ignore_ascii_case("false"))
}

fn set_header(headers: &mut Headers, name: &str, value: impl Into<String>) {
    take_header(headers, name);
    headers.push((name.to_owned(), value.into()));
}

fn check_automation_id(id: &str) -> Result<()> {
    ensure!(
        !id.is_empty() && id != "." && id != ".." && !id.contains(['/', '\\', '\0']),
        "invalid automation id"
    );
    Ok(())
}

const AUTOMATION_EDIT_FIELDS: &[(&str, &str)] = &[
    ("name", "name"),
    ("prompt", "prompt"),
    ("rrule", "rrule"),
    ("kind", "kind"),
    ("targetThreadId", "target_thread_id"),
    ("cwds", "cwds"),
    ("model", "model"),
    ("reasoningEffort", "reasoning_effort"),
    ("notificationPolicy", "notification_policy"),
    ("autoArchive", "auto_archive"),
    ("executionEnvironment", "execution_environment"),
    (
        "localEnvironmentConfigPath",
        "local_environment_config_path",
    ),
];

fn validate_automation_edits(item: &Value, params: &Value) -> Result<()> {
    for (key, value) in params
        .as_object()
        .context("host parameters must be an object")?
    {
        if matches!(key.as_str(), "id" | "status" | "hostId") {
            continue;
        }
        if AUTOMATION_EDIT_FIELDS.iter().any(|(name, _)| *name == key) || key == "projectId" {
            continue;
        }
        ensure!(item[key] == *value, "automation update cannot change {key}");
    }
    Ok(())
}

fn patch_automation(raw: &mut toml::Table, params: &Value, previous: Option<&Value>) -> Result<()> {
    for &(field, stored) in AUTOMATION_EDIT_FIELDS {
        let Some(value) = params.get(field) else {
            continue;
        };
        if previous.is_some_and(|item| item[field] == *value) {
            continue;
        }
        if value.is_null() {
            raw.remove(stored);
            continue;
        }
        let value = if matches!(field, "name" | "prompt" | "rrule") {
            let text = value
                .as_str()
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .with_context(|| format!("missing automation {field}"))?;
            ensure!(
                field != "name" || text.chars().count() <= 250,
                "automation name is too long"
            );
            ensure!(
                field != "prompt" || text.chars().count() <= 100_000,
                "automation prompt is too long"
            );
            toml::Value::String(text.to_owned())
        } else {
            toml::Value::try_from(value)?
        };
        if field == "cwds" && raw.get(stored) != Some(&value) {
            let paths = value.as_array().context("invalid automation cwds")?;
            ensure!(
                !paths.is_empty()
                    && paths.iter().all(|path| path
                        .as_str()
                        .is_some_and(|path| Path::new(path).is_absolute())),
                "task requires an absolute local project path"
            );
        }
        raw.insert(stored.to_owned(), value);
    }
    patch_automation_project(raw, params, previous)?;
    reconcile_automation_kind(raw, previous)
}

fn patch_automation_project(
    raw: &mut toml::Table,
    params: &Value,
    previous: Option<&Value>,
) -> Result<()> {
    if let Some(project) = params.get("projectId")
        && (previous.is_none_or(|item| item["target"]["projectId"] != *project)
            || params.get("cwds").is_some())
    {
        let legacy = raw.get("target").is_none()
            && params.get("cwds").is_none()
            && project.as_str().is_some_and(|project| {
                raw.get("cwds")
                    .and_then(toml::Value::as_array)
                    .and_then(|paths| paths.first())
                    .and_then(toml::Value::as_str)
                    == Some(project)
            });
        if !legacy {
            let target = if project.is_null() {
                json!({"type": "projectless"})
            } else {
                let project = project
                    .as_str()
                    .filter(|id| !id.trim().is_empty())
                    .context("invalid automation projectId")?;
                json!({"type": "project", "project_id": project})
            };
            raw.insert("target".into(), toml::Value::try_from(target)?);
        }
    }
    Ok(())
}

fn reconcile_automation_kind(raw: &mut toml::Table, previous: Option<&Value>) -> Result<()> {
    let kind = raw
        .get("kind")
        .and_then(toml::Value::as_str)
        .unwrap_or("cron");
    ensure!(
        kind == "heartbeat" || raw.contains_key("cwds"),
        "task requires an absolute local project path"
    );
    if previous.is_none_or(|item| item["kind"].as_str() != Some(kind)) {
        if kind == "heartbeat" {
            for field in [
                "cwds",
                "target",
                "auto_archive",
                "execution_environment",
                "local_environment_config_path",
                "plugin_template_id",
                "model",
                "reasoning_effort",
            ] {
                raw.remove(field);
            }
        } else {
            raw.remove("target_thread_id");
        }
    }
    Ok(())
}

fn ensure_unowned_automation(db: &Connection, id: &str) -> Result<()> {
    let owned: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM automations WHERE id = ? AND (account_id IS NOT NULL OR user_id IS NOT NULL OR installation_id IS NOT NULL))",
        [id], |row| row.get(0),
    )?;
    ensure!(
        !owned,
        "cannot write an account-owned automation through LocalHost"
    );
    Ok(())
}

fn definition(id: &str, contents: &str) -> Result<Value> {
    check_automation_id(id)?;
    let raw: Value = toml::from_str(contents)?;
    ensure!(
        raw["id"] == id,
        "automation id does not match its directory"
    );
    ensure!(
        raw.get("version").is_none_or(|v| v == 1),
        "unsupported automation version"
    );
    for key in ["name", "prompt", "status"] {
        ensure!(raw[key].is_string(), "missing automation {key}");
    }
    ensure!(
        ["ACTIVE", "PAUSED", "DELETED"]
            .iter()
            .any(|s| raw["status"] == *s),
        "invalid automation status"
    );
    for key in ["created_at", "updated_at"] {
        ensure!(raw[key].is_i64(), "invalid automation {key}");
    }
    for key in [
        "rrule",
        "model",
        "local_environment_config_path",
        "plugin_template_id",
        "target_thread_id",
    ] {
        ensure!(
            raw.get(key).is_none_or(Value::is_string),
            "invalid automation {key}"
        );
    }
    for (key, allowed) in [
        (
            "reasoning_effort",
            &[
                "none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra",
            ][..],
        ),
        ("execution_environment", &["worktree", "local"][..]),
        ("notification_policy", &["failed_runs_only"][..]),
    ] {
        ensure!(
            raw.get(key)
                .is_none_or(|v| v.as_str().is_some_and(|s| allowed.contains(&s))),
            "invalid automation {key}"
        );
    }
    ensure!(
        raw.get("auto_archive").is_none_or(Value::is_boolean),
        "invalid auto_archive"
    );
    ensure!(
        raw.get("target")
            .is_none_or(|v| v.is_object() && v["type"].is_string()),
        "invalid automation target"
    );
    let trimmed = |key: &str| {
        raw[key]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let mut item = json!({"id": id, "name": raw["name"], "prompt": raw["prompt"], "status": raw["status"],
        "rrule": trimmed("rrule").unwrap_or_else(|| "FREQ=HOURLY;INTERVAL=24;BYMINUTE=0".into()),
        "model": trimmed("model"), "reasoningEffort": raw["reasoning_effort"],
        "createdAt": raw["created_at"], "updatedAt": raw["updated_at"],
        "nextRunAt": null, "nextRunNominalAt": null, "lastRunAt": null});
    if let Some(policy) = raw.get("notification_policy") {
        item["notificationPolicy"] = policy.clone();
    }
    if raw["kind"] == "heartbeat" {
        ensure!(
            trimmed("target_thread_id").is_some(),
            "heartbeat requires a target thread"
        );
        item["kind"] = json!("heartbeat");
        item["targetThreadId"] = raw["target_thread_id"].clone();
    } else {
        ensure!(
            raw.get("kind").is_none_or(|k| k == "cron"),
            "invalid automation kind"
        );
        let cwds: Vec<String> = serde_json::from_value(raw["cwds"].clone())?;
        item["kind"] = json!("cron");
        item["cwds"] = json!(cwds);
        item["pluginTemplateId"] = json!(trimmed("plugin_template_id"));
        item["autoArchive"] = raw.get("auto_archive").cloned().unwrap_or(json!(false));
        item["executionEnvironment"] =
            json!(raw["execution_environment"].as_str().unwrap_or("worktree"));
        item["localEnvironmentConfigPath"] = json!(trimmed("local_environment_config_path"));
        item["target"] = match raw["target"]["type"].as_str() {
            Some("project") => {
                ensure!(
                    raw["target"]["project_id"].is_string(),
                    "missing project id"
                );
                json!({"type": "project", "projectId": raw["target"]["project_id"]})
            }
            Some("projectless") => json!({"type": "projectless"}),
            None => Value::Null,
            _ => bail!("invalid automation target"),
        };
    }
    Ok(item)
}

#[cfg(test)]
mod cloud_stream_tests {
    use super::event_stream;
    use serde_json::{Value, json};

    #[test]
    fn events_join_data_lines_carry_names_and_stop_before_later_messages() {
        let input = b": keepalive\r\nevent: delta\r\ndata: {\"item_type\":\"log\",\r\ndata: \"line\":\"ready\"}\r\n\r\ndata: {\"line\":\"ignored\"}\n\n";
        let mut received = Vec::<(Option<String>, Value)>::new();
        event_stream(
            std::io::Cursor::new(input),
            &std::sync::atomic::AtomicBool::new(false),
            &mut |name, event| {
                received.push((name.map(str::to_owned), event));
                false
            },
        )
        .unwrap();
        assert_eq!(
            received,
            [(
                Some("delta".to_owned()),
                json!({"item_type":"log","line":"ready"})
            )]
        );
    }

    #[test]
    fn invalid_event_is_an_error_not_a_successful_empty_stream() {
        assert!(
            event_stream(
                std::io::Cursor::new(b"data: invalid\n\n"),
                &std::sync::atomic::AtomicBool::new(false),
                &mut |_, _| true
            )
            .is_err()
        );
    }

    #[test]
    fn cancelled_stream_does_not_deliver_buffered_events() {
        let cancelled = std::sync::atomic::AtomicBool::new(false);
        let mut received = Vec::new();
        event_stream(
            std::io::Cursor::new(b"data: 1\n\n: keepalive\n\ndata: 2\n\n"),
            &cancelled,
            &mut |_, event| {
                received.push(event);
                cancelled.store(true, std::sync::atomic::Ordering::Release);
                true
            },
        )
        .unwrap();
        assert_eq!(received, [json!(1)]);
    }
}

#[cfg(test)]
mod pending_archive_tests {
    use super::*;

    #[test]
    fn only_the_owners_live_attached_entries_of_the_thread_count() {
        let home = tempfile::tempdir().unwrap();
        let host = LocalHost::new(home.path());
        assert!(host.queued_archives("o", "t").unwrap().is_empty());
        let entry = |owner: &str, thread: &str, phase: &str, root: &str| {
            json!({"kind": "attached", "owner": owner, "hostId": "local", "threadId": thread,
                "phase": phase, "root": root})
        };
        let state = json!({"electron-managed-worktree-archives": [
            entry("o", "t", "archiving", "/w/live"),
            entry("o", "t", "removing", "/w/live2"),
            entry("o", "t", "detaching", "/w/detaching"),
            entry("o", "t", "failed", "/w/failed"),
            entry("o", "t", "completed", "/w/done"),
            entry("other", "t", "archiving", "/w/other-owner"),
            entry("o", "u", "archiving", "/w/other-thread"),
            {"kind": "thread", "owner": "o", "hostId": "local", "threadId": "t", "phase": "archiving", "root": "/w/thread-kind"},
        ]});
        fs::write(
            home.path().join(".codex-global-state.json"),
            state.to_string(),
        )
        .unwrap();
        let roots: Vec<_> = host
            .queued_archives("o", "t")
            .unwrap()
            .into_iter()
            .map(|a| a.root)
            .collect();
        assert_eq!(roots, ["/w/live", "/w/live2"]);
    }
}

#[cfg(test)]
mod app_server_project_tests {
    use super::*;

    /// A server that rejects every request until `initialize` + `initialized`, like app-server.
    fn strict_server(pages: Vec<Value>) -> Result<(Bridge, std::thread::JoinHandle<()>)> {
        use std::io::{BufRead, Write};
        let (input, mut response) = std::io::pipe()?;
        let (requests, output) = std::io::pipe()?;
        let (bridge, _) = Bridge::from_io(input, output, None);
        let server = std::thread::spawn(move || {
            let (mut ready, mut pages) = (false, pages.into_iter());
            for line in std::io::BufReader::new(requests).lines() {
                let request: Value = serde_json::from_str(&line.unwrap()).unwrap();
                let reply = match request["method"].as_str() {
                    Some("initialize") => json!({"id": request["id"], "result": {
                        "userAgent": "t", "codexHome": "/h", "platformOs": "macos"}}),
                    Some("initialized") => {
                        ready = true;
                        continue;
                    }
                    Some("project/list") if ready => {
                        json!({"id": request["id"], "result": pages.next().unwrap()})
                    }
                    _ => json!({"id": request["id"],
                        "error": {"code": -32600, "message": "Not initialized"}}),
                };
                writeln!(response, "{reply}").unwrap();
            }
        });
        Ok((bridge, server))
    }

    #[test]
    fn projects_read_before_connect_finishes_waits_for_initialize() -> Result<()> {
        let page = json!({"data": [{"id": "p", "name": "p", "roots": [{"path": "/r/p"}],
            "createdAt": 1, "updatedAt": 2}], "nextCursor": null});
        let (bridge, server) = strict_server(vec![page])?;
        let home = tempfile::tempdir()?;
        let projects =
            pollster::block_on(app_server_projects(&bridge, home.path(), json!({}), false))?;
        assert_eq!(projects.len(), 1);
        drop(bridge);
        server.join().unwrap();
        Ok(())
    }

    #[test]
    fn server_pages_preserve_order_and_remote_paths() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let fixture = directory.path().join("projects.jsonl");
        let mut records = String::new();
        for (dir, msg) in [
            (
                "send",
                json!({"id": 100, "method": "initialize", "params": {
                "clientInfo": {"name": "codex-gpui", "title": null, "version": env!("CARGO_PKG_VERSION")},
                "capabilities": {"experimentalApi": true, "requestAttestation": false, "requiredHumanApproval": true}}}),
            ),
            (
                "recv",
                json!({"id": 100, "result": {"userAgent": "t", "codexHome": "/h", "platformOs": "macos"}}),
            ),
        ] {
            records.push_str(&json!({"dir": dir, "msg": msg}).to_string());
            records.push('\n');
        }
        for (index, id) in ["second", "first"].iter().enumerate() {
            for (dir, msg) in [
                (
                    "send",
                    json!({"id": index, "method": "project/list", "params": {"cursor": if index == 0 { Value::Null } else { json!("next") }, "limit": 100}}),
                ),
                (
                    "recv",
                    json!({"id": index, "result": {"data": [{
                    "id": id, "name": id, "roots": [{"path": format!("/remote/{id}")}],
                    "createdAt": 1, "updatedAt": 2
                }], "nextCursor": if index == 0 { json!("next") } else { Value::Null }}}),
                ),
            ] {
                records.push_str(&json!({"dir": dir, "msg": msg}).to_string());
                records.push('\n');
            }
        }
        fs::write(&fixture, records)?;
        let (bridge, _) = Bridge::replay(&fixture)?;
        let projects = pollster::block_on(app_server_projects(
            &bridge,
            directory.path(),
            json!({}),
            false,
        ))?;
        assert_eq!(
            projects
                .iter()
                .map(|project| project.id.as_ref())
                .collect::<Vec<_>>(),
            ["second", "first"]
        );
        assert!(projects.iter().all(|project| !project.missing));
        Ok(())
    }

    /// The real macOS app-server over `ssh mac`, on an empty throwaway `CODEX_HOME`.
    #[test]
    #[ignore = "needs `ssh mac` and the bundled codex CLI"]
    fn live_app_server_rejects_early_project_list_and_fix_reads_it() -> Result<()> {
        let spawn = || {
            let mut cmd = std::process::Command::new("ssh");
            cmd.args([
                "mac",
                "mkdir -p /tmp/cgx-mac/home-n26 && CODEX_HOME=/tmp/cgx-mac/home-n26 \
                 /Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex app-server",
            ]);
            Bridge::spawn(cmd)
        };
        let (early, _events) = spawn()?;
        let error =
            pollster::block_on(early.request::<_, Value>("project/list", json!({"limit": 100})))
                .expect_err("the server must reject project/list before initialize");
        assert!(error.to_string().contains("Not initialized"), "{error:#}");
        let (bridge, _events) = spawn()?;
        let home = tempfile::tempdir()?;
        let projects =
            pollster::block_on(app_server_projects(&bridge, home.path(), json!({}), false))?;
        println!("projects: {}", projects.len());
        Ok(())
    }

    #[test]
    fn editing_appearance_preserves_other_metadata() -> Result<()> {
        let metadata = project_metadata(
            json!({"codex.chatGptBacking": "keep", "appearance.color": "old", "appearance.marker": "old"}),
            Some(json!({"color": "blue", "marker": {"icon": "folder"}})),
        )?;
        assert_eq!(metadata["codex.chatGptBacking"], "keep");
        assert_eq!(metadata["appearance.color"], "blue");
        assert_eq!(
            serde_json::from_str::<Value>(metadata["appearance.marker"].as_str().unwrap())?,
            json!({"icon": "folder"})
        );
        let cleared = project_metadata(metadata, None)?;
        assert_eq!(cleared["codex.chatGptBacking"], "keep");
        assert!(cleared.get("appearance.marker").is_none());
        Ok(())
    }
}
