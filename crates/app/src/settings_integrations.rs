use crate::{
    Root, Route,
    host::{self, Host, Request},
};
use anyhow::{Context as _, Result, ensure};
use bridge::{Bridge, Event};
#[cfg(windows)]
use gpui::BorrowAppContext as _;
use gpui::{AppContext as _, Context};
use serde_json::{Value, json};
use std::{collections::HashSet, sync::Arc};
use ui::{
    screens::{
        computer_use::Load,
        settings::integrations::{Action, State},
    },
    toast::Toast,
};

const MCP_OAUTH_COMPLETED: &str = "mcpServer/oauthLogin/completed";

impl Root {
    pub(crate) fn load_settings_integrations(&mut self, cx: &mut Context<Self>) {
        if self.settings_integrations.read(cx).dispatch.is_none() {
            let root = cx.weak_entity();
            self.settings_integrations.update(cx, |state, cx| {
                *state = State {
                    configuration: Arc::new(json!({"config":self.config})),
                    plugin_creator: ui::screens::settings::integrations::plugin_creator_path(
                        &self.skills,
                    ),
                    dispatch: Some(Arc::new(move |action, cx| {
                        root.update(cx, |root, cx| root.settings_integration_action(action, cx))
                            .ok();
                    })),
                    ..Default::default()
                };
                cx.notify();
            });
        }
        self.settings_integration_action(Action::Refresh, cx);
    }

    #[cfg(windows)]
    fn load_lite_plugin_modes(&mut self, cx: &mut Context<Self>) {
        let local = self.host_id == "local" && !self.bridge.is_acp();
        let modes = local.then(|| {
            let value = cx.try_global::<crate::host_settings::Settings>()
                .and_then(|s| s.read_all().get(crate::windows_lite::plugin_modes::KEY).cloned())
                .filter(Value::is_object)
                .unwrap_or_else(|| json!({}));
            Arc::new(value)
        });
        self.settings_integrations.update(cx, |state, cx| {
            state.lite_plugin_modes = modes;
            cx.notify();
        });
    }

    #[cfg(windows)]
    fn save_lite_plugin_mode(&mut self, id: &str, mode: &str, cx: &mut Context<Self>) -> Result<()> {
        use crate::windows_lite::plugin_modes;
        ensure!(self.host_id == "local" && !self.bridge.is_acp(), "Local plugins only");
        ensure!(plugin_modes::valid_id(id) && plugin_modes::valid_mode(mode), "Invalid plugin mode or ID");
        let mut settings = cx.try_global::<crate::host_settings::Settings>()
            .cloned().context("Lite settings unavailable")?;
        settings.update(plugin_modes::KEY, |old| {
            let mut modes = old.cloned().unwrap_or_else(|| json!({}));
            ensure!(modes.is_object(), "Invalid Lite plugin settings");
            modes[id] = json!(mode);
            Ok(modes)
        })?;
        self.load_lite_plugin_modes(cx);
        Ok(())
    }

    pub(crate) fn invalidate_settings_integrations(&mut self, cx: &mut Context<Self>) {
        self.security_access_task = None;
        self.settings_integration_task = None;
        self.settings_integrations.update(cx, |state, cx| {
            *state = State {
                dispatch: state.dispatch.take(),
                ..Default::default()
            };
            cx.notify();
        });
    }

    pub(crate) fn open_plugin_creator(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.settings_integrations.read(cx).plugin_creator.clone() else {
            self.toast(
                Toast::danger("The plugin-creator skill is not available"),
                cx,
            );
            return;
        };
        let key = "has-opened-skill-creator-prefill-v1";
        let Some(settings) = cx.try_global::<crate::host_settings::Settings>() else {
            self.toast(Toast::danger("Host settings are unavailable"), cx);
            return;
        };
        let seen = settings
            .read_all()
            .get(key)
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !seen
            && let Err(error) = cx
                .global_mut::<crate::host_settings::Settings>()
                .write(key, json!(true))
        {
            self.toast(Toast::danger(error.to_string()), cx);
            return;
        }
        let starter = if seen { "" } else { "help me create a plugin" };
        self.plugin_prefill(&format!("[$plugin-creator]({path}) {starter}"), window, cx);
    }

    fn settings_integration_action(&mut self, action: Action, cx: &mut Context<Self>) {
        #[cfg(windows)]
        {
            // An account update clears the manager state before refreshing it.
            // Restore the local policy before any plugin rows can reappear.
            if matches!(&action, Action::Refresh) {
                self.load_lite_plugin_modes(cx);
            }
            let local = self.host_id == "local" && !self.bridge.is_acp();
            let change = match &action {
                Action::SetLitePluginMode { id, mode } => Some((id.as_str(), *mode)),
                // A stale two-state control must never edit the shared config.
                Action::SetPluginEnabled { plugin, enabled } if local => Some((
                    plugin["id"].as_str().unwrap_or_default(),
                    if *enabled { "always" } else { "off" },
                )),
                _ => None,
            };
            if let Some((id, mode)) = change {
                if let Err(error) = self.save_lite_plugin_mode(id, mode, cx) {
                    let message = if ui::ja::enabled() {
                        format!("プラグイン設定を保存できませんでした。{error}")
                    } else {
                        format!("Could not save plugin preferences. {error}")
                    };
                    self.toast(Toast::danger(message), cx);
                }
                return;
            }
        }
        if let Action::OpenHookConfig(path) = &action {
            // shortcut: a remote host's file cannot open in a local editor; name it until
            // remote editing exists.
            if self.host_id == "local" {
                cx.open_with_system(std::path::Path::new(path));
            } else {
                let host = self.host_id.clone();
                self.toast(Toast::danger(format!("{path} is on {host}")), cx);
            }
            return;
        }
        if self
            .settings_integrations
            .update(cx, |state, _| defer_if_busy(state, &action))
        {
            return;
        }
        let oauth = match &action {
            Action::Authenticate { name, .. } => Some(name.clone()),
            _ => None,
        };
        if let Some(name) = &oauth {
            if let Some(Some(url)) = self.settings_integrations.read(cx).oauth.get(name) {
                cx.open_url(url);
                return;
            }
            if self.settings_integrations.read(cx).oauth.contains_key(name) {
                return;
            }
        }
        self.settings_integrations.update(cx, |state, cx| {
            state.pending = true;
            state.form_error = None;
            state.operation_error = None;
            if let Some(name) = &oauth {
                state.oauth.insert(name.clone(), None);
            }
            cx.notify();
        });
        let bridge = self.bridge.clone();
        let host = self.host.clone();
        let roots = self.settings_integrations.read(cx).roots.clone();
        let configuration = self.settings_integrations.read(cx).configuration.clone();
        let cached_plugins = match &self.settings_integrations.read(cx).plugins {
            Load::Ready(value) => value.clone(),
            _ => Arc::new(Value::Null),
        };
        let cached_gates = self.settings_integrations.read(cx).gates_loaded.then(|| {
            let state = self.settings_integrations.read(cx);
            (state.evaluations.clone(), state.hidden_plugins.clone())
        });
        let operation = action.clone();
        let generation = self.settings_integrations.read(cx).identity_generation;
        // The local startup-mode buttons write only Lite preferences. They can
        // work before MCP discovery, app pages, icons and skills have finished.
        let (preview_tx, preview_rx) = async_channel::bounded(1);
        let preview = (cfg!(windows) && self.host_id == "local" && !bridge.is_acp()
            && matches!(&action, Action::Refresh) && cached_plugins.is_null())
            .then_some(preview_tx);
        let read = cx.background_spawn(async move {
            let result = execute(&bridge, host.as_ref(), &operation, &roots, &configuration).await;
            let snapshot = if oauth.is_none() {
                Some(load(&bridge, host.as_ref(), &cached_plugins, cached_gates, preview).await)
            } else {
                None
            };
            (result, snapshot)
        });
        self.settings_integration_task = Some(cx.spawn(async move |this, cx| {
            if let Ok(preview) = preview_rx.recv().await {
                let _ = this.update(cx, |this, cx| {
                    this.settings_integrations.update(cx, |state, cx| {
                        if state.identity_generation == generation && state.pending {
                            state.hidden_plugins = preview.hidden_plugins;
                            state.plugins = preview.plugins;
                            cx.notify();
                        }
                    });
                });
            }
            let (result, snapshot) = read.await;
            this.update(cx, |this, cx| {
                if this.settings_integrations.read(cx).identity_generation != generation {
                    return;
                }
                this.finish_settings_integration(action, result, snapshot, cx);
            })
            .ok();
        }));
    }

    fn finish_settings_integration(
        &mut self,
        action: Action,
        result: Result<Option<String>>,
        snapshot: Option<Snapshot>,
        cx: &mut Context<Self>,
    ) {
        let refresh_skills = result.is_ok() && matches!(action, Action::SetSkillEnabled { .. });
        let removed_name =
            match &action {
                Action::RemoveServer(key) => {
                    self.settings_integrations.read(cx).configuration["config"]["mcp_servers"][key]
                        ["name"]
                        .as_str()
                        .map(str::to_owned)
                }
                _ => None,
            };
        if let Some(snapshot) = snapshot {
            if let Ok(configuration) = &snapshot.configuration {
                self.config = configuration["config"].clone();
            }
            // Reuse installed plugins and paged apps. No extra catalog RPCs for Computer Use.
            #[cfg(windows)]
            if cx.has_global::<crate::ComputerUseState>() {
                let office = match (&snapshot.plugins, &snapshot.apps) {
                    (Ok(plugins), Ok(apps)) => crate::computer_use_office::controls(
                        &plugins["marketplaces"],
                        apps["data"].as_array().map_or(&[][..], Vec::as_slice),
                    ),
                    _ => Vec::new(),
                };
                cx.update_global::<crate::ComputerUseState, _>(|state, _| state.office = office);
                self.windows_settings(cx);
            }
            self.settings_integrations
                .update(cx, |state, _| snapshot.apply(state));
        }
        let (notice, refresh_requested) = self.settings_integrations.update(cx, |state, cx| {
            let refresh_requested = finish_operation(state);
            let notice = match result {
                Ok(url) => {
                    integration_succeeded(state, &action, url, cx);
                    state.suppressed_servers.extend(removed_name);
                    None
                }
                Err(error) => integration_failed(state, &action, error).map(Toast::danger),
            };
            cx.notify();
            (notice, refresh_requested)
        });
        let notice = match &action {
            Action::UpgradeMarketplace(name) if notice.is_none() => {
                Some(Toast::success(format!("{name} marketplace upgraded")))
            }
            _ => notice,
        };
        if let Some(notice) = notice {
            self.toast(notice, cx);
        }
        if refresh_skills {
            self.refresh_skills(cx);
        }
        if matches!(action, Action::ReloadHooks)
            && matches!(&self.settings_integrations.read(cx).hooks, Load::Ready(_))
        {
            self.toast(Toast::info("Refreshed hooks"), cx);
        }
        if refresh_requested {
            self.settings_integration_action(Action::Refresh, cx);
        }
    }

    pub(crate) fn settings_integration_event(&mut self, event: &Event, cx: &mut Context<Self>) {
        let Event::Notification { method, .. } = event else {
            return;
        };
        if matches!(
            method.as_str(),
            "skills/changed" | "codex/event/skills_update_available"
        ) {
            if self.settings_integrations.read(cx).dispatch.is_some()
                && matches!(
                    self.state.route,
                    Route::Settings | Route::SettingsSubtree(_)
                )
            {
                self.settings_integration_action(Action::Refresh, cx);
            }
            return;
        }
        if method == "account/updated" {
            self.security_access_task = None;
            let active = self.settings_integrations.read(cx).dispatch.is_some();
            self.host.invalidate_identity();
            self.settings_integrations.update(cx, |state, cx| {
                invalidate_identity(state);
                cx.notify();
            });
            if active {
                self.settings_integration_action(Action::Refresh, cx);
            }
            return;
        }
        if method != MCP_OAUTH_COMPLETED {
            return;
        }
        let completed = self.settings_integrations.update(cx, |state, cx| {
            cx.notify();
            complete_oauth(state, event)
        });
        let Some(completed) = completed else {
            return;
        };
        if let Some(error) = completed.error {
            self.toast(
                Toast::danger(format!(
                    "Could not authenticate {}: {error}",
                    completed.name
                )),
                cx,
            );
        } else if completed.refresh_now {
            self.settings_integration_action(Action::Refresh, cx);
        }
    }
}

struct OAuthCompletion<'a> {
    name: &'a str,
    error: Option<&'a str>,
    refresh_now: bool,
}

fn complete_oauth<'a>(state: &mut State, event: &'a Event) -> Option<OAuthCompletion<'a>> {
    let Event::Notification { method, params } = event else {
        return None;
    };
    if method != MCP_OAUTH_COMPLETED {
        return None;
    }
    let name = params["name"].as_str()?;
    state.oauth.remove(name);
    let success = params["success"] == true;
    if success && state.pending {
        state.refresh_requested = true;
    }
    Some(OAuthCompletion {
        name,
        error: (!success).then(|| params["error"].as_str().unwrap_or("Authentication failed")),
        refresh_now: success && !state.pending,
    })
}

fn finish_operation(state: &mut State) -> bool {
    state.pending = false;
    std::mem::take(&mut state.refresh_requested)
}

fn invalidate_identity(state: &mut State) {
    let generation = state.identity_generation.wrapping_add(1);
    let dispatch = state.dispatch.clone();
    *state = State {
        identity_generation: generation,
        dispatch,
        ..Default::default()
    };
}

fn defer_if_busy(state: &mut State, action: &Action) -> bool {
    if !state.pending {
        return false;
    }
    state.refresh_requested |= matches!(action, Action::Refresh);
    true
}

fn integration_succeeded(
    state: &mut State,
    action: &Action,
    url: Option<String>,
    cx: &mut gpui::App,
) {
    if matches!(action, Action::SaveServer { .. } | Action::RemoveServer(_)) {
        state.form_saved += 1;
    }
    match action {
        Action::SetServerEnabled { .. } | Action::SaveServer { .. } | Action::RemoveServer(_) => {
            state.reload_required = true;
        }
        Action::ReloadServers => {
            state.reload_required = false;
            state.suppressed_servers.clear();
        }
        Action::AddMarketplace(_) => state.marketplace_added += 1,
        Action::RemoveMarketplace(name) => state.removal_completed = Some(name.clone()),
        Action::RemovePlugin(plugin) => {
            state.removal_completed = plugin["id"].as_str().map(|id| format!("plugin:{id}"));
        }
        _ => {}
    }
    if let Action::RemoveServer(key) = action {
        state.suppressed_servers.insert(key.clone());
    }
    if let Action::Authenticate { name, .. } = action
        && let Some(url) = url
        && state.oauth.contains_key(name)
    {
        state.oauth.insert(name.clone(), Some(url.clone()));
        cx.open_url(&url);
    }
}

fn integration_failed(state: &mut State, action: &Action, error: anyhow::Error) -> Option<String> {
    if let Action::Authenticate { name, .. } = action {
        state.oauth.remove(name);
    }
    if matches!(action, Action::SaveServer { .. } | Action::RemoveServer(_)) {
        state.form_error = Some(error.to_string());
        return Some(
            if matches!(action, Action::SaveServer { .. }) {
                "Could not save MCP server"
            } else {
                "Could not uninstall MCP server"
            }
            .to_owned(),
        );
    } else if let Action::UpgradeMarketplace(_) = action {
        return Some(format!("Failed to upgrade marketplace: {error}"));
    } else if matches!(
        action,
        Action::TrustHooks(_)
            | Action::SetHookEnabled { .. }
            | Action::RemoveMarketplace(_)
            | Action::AddMarketplace(_)
            | Action::RemovePlugin(_)
    ) {
        state.operation_error = Some(error.to_string());
    } else {
        return Some(error.to_string());
    }
    None
}

struct Snapshot {
    configuration: Result<Value>,
    servers: Result<Value>,
    plugins: Result<Value>,
    marketplaces: Result<Value>,
    hooks: Result<Value>,
    apps: Result<Value>,
    skills: Result<Value>,
    roots: Vec<String>,
    evaluations: Arc<Value>,
    hidden_plugins: Arc<HashSet<String>>,
}

impl Snapshot {
    fn apply(self, state: &mut State) {
        state.config_error = self.configuration.as_ref().err().map(ToString::to_string);
        if let Ok(configuration) = self.configuration {
            state.configuration = Arc::new(configuration);
        }
        state.servers = loaded(self.servers);
        state.plugins = loaded(self.plugins);
        state.marketplaces = loaded(self.marketplaces);
        state.hooks = loaded(self.hooks);
        state.apps = loaded(self.apps);
        if let Ok(skills) = &self.skills
            && !skills.is_null()
        {
            state.plugin_creator = ui::screens::settings::integrations::plugin_creator_path(skills);
        }
        state.skills = loaded(self.skills);
        state.roots = Arc::new(self.roots);
        state.evaluations = self.evaluations;
        state.hidden_plugins = self.hidden_plugins;
        state.gates_loaded = true;
    }
}

fn loaded(result: Result<Value>) -> Load<Arc<Value>> {
    match result {
        Ok(value) => Load::Ready(Arc::new(value)),
        Err(error) => Load::Failed(error.to_string()),
    }
}

struct PluginPreview {
    plugins: Load<Arc<Value>>,
    hidden_plugins: Arc<HashSet<String>>,
}

// This is a settings-only copy. MCP controls use server status and file
// handlers consume tools with file entrypoints. Tool schemas belong to the CLI.
fn compact_server_statuses(value: &mut Value) {
    for row in value.get_mut("data").and_then(Value::as_array_mut).into_iter().flatten() {
        if let Some(tools) = row.get_mut("tools").and_then(Value::as_object_mut) {
            tools.retain(|_, tool| {
                if !tool["_meta"]["openai/ui"]["entrypoints"].as_array()
                    .is_some_and(|list| list.iter().any(|item| item["type"] == "file")) {
                    return false;
                }
                if let Some(fields) = tool.as_object_mut() {
                    fields.retain(|key, _| matches!(key.as_str(), "name" | "title" | "annotations" | "_meta"));
                }
                true
            });
        }
    }
}

async fn load(
    bridge: &Bridge,
    host: &dyn Host,
    cached_plugins: &Value,
    cached_gates: Option<(Arc<Value>, Arc<HashSet<String>>)>,
    preview: Option<async_channel::Sender<PluginPreview>>,
) -> Snapshot {
    let (evaluations, hidden_plugins) = cached_gates.unwrap_or_else(|| {
        let evaluations = Arc::new(read_bootstrap(host).unwrap_or_default());
        let hidden_plugins =
            evaluations["dynamic_configs"]["1349514884"]["value"]["hidden_plugin_ids"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect::<HashSet<_>>();
        (evaluations, Arc::new(hidden_plugins))
    });
    let project_roots = host.sidebar_projects().map(|(projects, _, _)| {
        projects
            .into_iter()
            .filter_map(|project| project.root.map(|root| root.to_string()))
            .collect::<Vec<_>>()
    });
    let roots = project_roots.as_ref().cloned().unwrap_or_default();
    let configuration = bridge
        .request("config/read", json!({"includeLayers":true}))
        .await;
    let mut plugins: Result<Value> = bridge
        .request("plugin/installed", json!({"cwds":roots}))
        .await;
    if let Some(tx) = preview {
        let list = match &plugins {
            Ok(value) => Load::Ready(Arc::new(value.clone())),
            Err(error) => Load::Failed(error.to_string()),
        };
        let _ = tx.try_send(PluginPreview { plugins: list, hidden_plugins: hidden_plugins.clone() });
    }
    let mut servers = paged(
        bridge,
        "mcpServerStatus/list",
        json!({"detail":"toolsAndAuthOnly"}),
    )
    .await;
    if let Ok(statuses) = &mut servers {
        compact_server_statuses(statuses);
    }
    if let Ok(value) = &mut plugins {
        for marketplace in value["marketplaces"].as_array_mut().into_iter().flatten() {
            for plugin in marketplace["plugins"]
                .as_array_mut()
                .into_iter()
                .flatten()
                .filter(|plugin| {
                    ui::screens::settings::integrations::visible_plugin(plugin, &hidden_plugins)
                })
            {
                let cached = cached_plugins["marketplaces"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .flat_map(|marketplace| marketplace["plugins"].as_array().into_iter().flatten())
                    .find(|old| {
                        old["id"] == plugin["id"] && old["interface"] == plugin["interface"]
                    });
                if let Some(cached) = cached {
                    if plugin["installedAt"].is_null() && cached["installedAt"].is_string() {
                        plugin["installedAt"] = cached["installedAt"].clone();
                    }
                    if let Some(data) = cached["iconDataUrl"].as_str() {
                        plugin["iconDataUrl"] = data.into();
                        continue;
                    }
                }
                let url = plugin["interface"]["logoUrlDark"]
                    .as_str()
                    .or_else(|| plugin["interface"]["logoUrl"].as_str());
                if let Some(url) = url
                    && let Ok(data) = load_icon(host, url)
                {
                    plugin["iconDataUrl"] = data.into();
                }
            }
        }
        let needs_dates = value["marketplaces"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|marketplace| marketplace["plugins"].as_array().into_iter().flatten())
            .any(|plugin| {
                plugin["remotePluginId"].is_string()
                    && plugin["installedAt"].is_null()
                    && ui::screens::settings::integrations::visible_plugin(plugin, &hidden_plugins)
            });
        if needs_dates {
            let request = plugin_request(
                host,
                "/ps/plugins/installed?limit=1000&includeExtensions=true".into(),
                "GET",
            );
            if let Ok(remote) = host
                .fetch(&request)
                .and_then(|reply| host::json_body(&reply))
            {
                for marketplace in value["marketplaces"].as_array_mut().into_iter().flatten() {
                    for plugin in marketplace["plugins"].as_array_mut().into_iter().flatten() {
                        if let Some(metadata) = remote["plugins"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .find(|entry| entry["id"] == plugin["remotePluginId"])
                            && metadata["installed_at"].is_string()
                        {
                            plugin["installedAt"] = metadata["installed_at"].clone();
                        }
                    }
                }
            }
        }
    }
    let marketplaces = bridge
        .request(
            "plugin/list",
            json!({"cwds":roots,"marketplaceKinds":["local"]}),
        )
        .await;
    let hooks = match project_roots {
        Ok(_) if roots.is_empty() => Ok(Value::Null),
        Ok(_) => bridge.request("hooks/list", json!({"cwds":roots})).await,
        Err(error) => Err(error),
    };
    let apps = paged(bridge, "app/list", json!({"forceRefetch":false})).await;
    let skills = if roots.is_empty() {
        Ok(Value::Null)
    } else {
        bridge
            .request("skills/list", json!({"cwds":roots,"forceReload":true}))
            .await
    };
    Snapshot {
        configuration,
        servers,
        plugins,
        marketplaces,
        hooks,
        apps,
        skills,
        roots,
        evaluations,
        hidden_plugins,
    }
}

async fn paged(bridge: &Bridge, method: &str, mut params: Value) -> Result<Value> {
    let mut data = Vec::new();
    let mut seen = HashSet::new();
    params["limit"] = 100.into();
    params["cursor"] = Value::Null;
    loop {
        let mut page: Value = bridge.request(method, &params).await?;
        data.append(page["data"].as_array_mut().context("Invalid paginated response")?);
        let Some(next) = page["nextCursor"].as_str() else {
            break;
        };
        ensure!(
            seen.insert(next.to_owned()),
            "Response pagination did not advance"
        );
        params["cursor"] = next.into();
    }
    Ok(Value::Object([("data".into(), Value::Array(data))].into_iter().collect()))
}

fn load_icon(host: &dyn Host, url: &str) -> Result<String> {
    let response = host.fetch(&Request::Http(
        json!({"url":url,"method":"GET","headers":{},"retry":"never"}),
    ))?;
    let response = response.get("value").unwrap_or(&response);
    let wire = &response["response"]["__response"];
    let status = wire["status"].as_u64().context("Invalid icon response")?;
    ensure!((200..300).contains(&status), "Plugin icon request failed");
    let mime = wire["headers"]
        .as_array()
        .into_iter()
        .flatten()
        .find_map(|header| {
            (header[0].as_str()?.eq_ignore_ascii_case("content-type"))
                .then(|| header[1].as_str())
                .flatten()
        })
        .unwrap_or("image/png");
    ensure!(mime.starts_with("image/"), "Plugin icon is not an image");
    let bytes = wire["base64"]
        .as_str()
        .context("Plugin icon response is not binary")?;
    Ok(format!("data:{mime};base64,{bytes}"))
}

async fn execute(
    bridge: &Bridge,
    host: &dyn Host,
    action: &Action,
    roots: &[String],
    configuration: &Value,
) -> Result<Option<String>> {
    match action {
        Action::Refresh | Action::ReloadHooks | Action::OpenHookConfig(_) => {}
        Action::ReloadServers => {
            bridge
                .request::<_, Value>("config/mcpServer/reload", json!({}))
                .await?;
        }
        Action::SetServerEnabled { .. }
        | Action::SaveServer { .. }
        | Action::RemoveServer(_)
        | Action::Authenticate { .. } => {
            return execute_server_action(bridge, action, configuration).await;
        }
        Action::SetHookEnabled { key, enabled } => {
            write(
                bridge,
                None,
                vec![edit(
                    format!("hooks.state.{}.enabled", quote(key)?),
                    json!(enabled),
                    "upsert",
                )],
            )
            .await?;
        }
        Action::TrustHooks(hooks) => trust_hooks(bridge, hooks, roots).await?,
        #[cfg(windows)]
        Action::SetLitePluginMode { .. } => anyhow::bail!("Local mode must not change shared settings"),
        Action::SetPluginEnabled { plugin, enabled } => {
            set_plugin_enabled(bridge, host, plugin, *enabled).await?;
        }
        Action::RemovePlugin(plugin) => uninstall_plugin(bridge, plugin).await?,
        Action::RemoveMarketplace(name) => remove_marketplace(bridge, name, roots).await?,
        Action::AddMarketplace(params) => {
            ensure!(
                params["source"]
                    .as_str()
                    .is_some_and(|source| !source.trim().is_empty()),
                "Enter a marketplace source"
            );
            bridge
                .request::<_, Value>("marketplace/add", params)
                .await?;
        }
        Action::UpgradeMarketplace(name) => {
            bridge
                .request::<_, Value>("marketplace/upgrade", json!({"marketplaceName":name}))
                .await?;
        }
        Action::SetAppEnabled { id, enabled } => {
            write(
                bridge,
                None,
                vec![edit(
                    format!("apps.{}.enabled", quote(id)?),
                    json!(enabled),
                    "upsert",
                )],
            )
            .await?;
        }
        Action::SetSkillEnabled { path, enabled } => {
            bridge
                .request::<_, Value>(
                    "skills/config/write",
                    json!({"path":path,"enabled":enabled}),
                )
                .await?;
        }
    }
    Ok(None)
}

async fn execute_server_action(
    bridge: &Bridge,
    action: &Action,
    configuration: &Value,
) -> Result<Option<String>> {
    let server_key = match action {
        Action::SetServerEnabled { key, .. }
        | Action::SaveServer { key, .. }
        | Action::RemoveServer(key) => Some(key),
        _ => None,
    };
    if let Some(key) = server_key {
        ensure!(
            !ui::screens::settings::integrations::server_read_only(configuration, key),
            "Project MCP servers are read-only"
        );
    }
    match action {
        Action::SetServerEnabled { key, enabled } => {
            write(
                bridge,
                None,
                vec![edit(
                    format!("mcp_servers.{}.enabled", quote(key)?),
                    json!(enabled),
                    "upsert",
                )],
            )
            .await?;
        }
        Action::SaveServer {
            key,
            config,
            expected_version,
        } => {
            ensure!(
                !expected_version.is_empty(),
                "Configuration version is unavailable"
            );
            ensure!(config.is_object(), "Invalid MCP configuration");
            let field = if config.get("url").is_some() {
                "url"
            } else {
                "command"
            };
            ensure!(
                config[field]
                    .as_str()
                    .is_some_and(|value| !value.trim().is_empty()),
                "MCP {field} is required"
            );
            write(
                bridge,
                Some(expected_version),
                vec![edit(
                    format!("mcp_servers.{}", quote(key)?),
                    config.clone(),
                    "replace",
                )],
            )
            .await?;
        }
        Action::RemoveServer(key) => {
            write(
                bridge,
                None,
                vec![edit(
                    format!("mcp_servers.{}", quote(key)?),
                    Value::Null,
                    "replace",
                )],
            )
            .await?;
        }
        Action::Authenticate { name, registration } => {
            let mut params = json!({"name":name});
            if *registration != "auto" {
                params["clientRegistration"] = (*registration).into();
            }
            let result: Value = bridge.request("mcpServer/oauth/login", params).await?;
            return Ok(Some(authorization_url(&result)?.into()));
        }
        _ => return Err(anyhow::anyhow!("Unsupported MCP server action")),
    }
    Ok(None)
}

/// `trust_hooks`'s error when another config layer keeps a trusted hook untrusted.
pub(crate) const HOOKS_OVERRIDDEN: &str = "Another config layer overrides these hook settings and must be changed before approval can take effect";

/// The config edits that trust `hooks` (key, `currentHash`). A plugin hook's `currentHash` is
/// `<hook hash>/<plugin content hash>`: the core reads the two halves from `trusted_hash` and
/// `trusted_content_hash`, so the whole string in `trusted_hash` never matches.
fn trust_edits(hooks: &[(String, String)]) -> Result<Vec<Value>> {
    let mut edits = Vec::new();
    for (key, hash) in hooks {
        let state = format!("hooks.state.{}", quote(key)?);
        let (hook, content) = match hash.split_once('/') {
            Some((hook, content)) => (hook, Some(content)),
            None => (hash.as_str(), None),
        };
        edits.push(edit(format!("{state}.trusted_hash"), json!(hook), "upsert"));
        if let Some(content) = content {
            edits.push(edit(
                format!("{state}.trusted_content_hash"),
                json!(content),
                "upsert",
            ));
        }
    }
    Ok(edits)
}

pub(crate) async fn trust_hooks(
    bridge: &Bridge,
    hooks: &[(String, String)],
    roots: &[String],
) -> Result<()> {
    ensure!(!hooks.is_empty(), "No hooks selected for trust");
    write(bridge, None, trust_edits(hooks)?).await?;
    let loaded: Value = bridge.request("hooks/list", json!({"cwds":roots})).await?;
    for (key, hash) in hooks {
        let trusted = loaded["data"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|entry| entry["hooks"].as_array().into_iter().flatten())
            .any(|hook| {
                hook["key"] == *key
                    && hook["currentHash"] == *hash
                    && hook["trustStatus"] == "trusted"
            });
        ensure!(trusted, HOOKS_OVERRIDDEN);
    }
    Ok(())
}

async fn set_plugin_enabled(
    bridge: &Bridge,
    host: &dyn Host,
    plugin: &Value,
    enabled: bool,
) -> Result<()> {
    if plugin["source"]["type"] == "remote" {
        let id = plugin["remotePluginId"]
            .as_str()
            .context("Remote plugin has no identifier")?;
        let id = url::form_urlencoded::byte_serialize(id.as_bytes()).collect::<String>();
        let endpoint = if enabled { "enable" } else { "disable" };
        host::json_body(&host.fetch(&plugin_request(
            host,
            format!("/ps/plugins/{id}/{endpoint}"),
            "POST",
        ))?)?;
    } else {
        let id = plugin["id"].as_str().context("Plugin has no identifier")?;
        write(
            bridge,
            None,
            vec![edit(
                format!("plugins.{}.enabled", quote(id)?),
                json!(enabled),
                "upsert",
            )],
        )
        .await?;
    }
    bridge
        .request::<_, Value>("config/mcpServer/reload", json!({}))
        .await?;
    Ok(())
}

fn plugin_request(host: &dyn Host, url: String, method: &str) -> Request {
    let mut request = json!({"url":url,"method":method,"body":(method == "POST").then_some("{}"),"headers":{
        "Content-Type":"application/json","X-OpenAI-Attach-Auth":"1",
        "X-OpenAI-Attach-Desktop-Surface":"1","X-OpenAI-Attach-Integrity-State":"1"
    },"returnErrorResponse":true});
    if let Some(identity) = host.identity() {
        request["expectedIdentity"] =
            json!({"accountId":identity.account_id,"userId":identity.user_id});
    }
    Request::Http(request)
}

pub(crate) fn read_bootstrap(host: &dyn Host) -> Result<Value> {
    let session = host::device_id();
    let stable = host
        .identity()
        .map_or_else(|| session.clone(), |identity| identity.device_id);
    let request = Request::Http(json!({
        "url":"/wham/statsig/bootstrap", "method":"POST",
        "body":json!({
            "app_session_id":session, "stable_id":stable, "app_version":env!("CARGO_PKG_VERSION"),
            "brand_name":"chatgpt", "build_flavor":"prod", "locale":"en-US",
            "system_name":if cfg!(target_os="macos") { "macOS" } else { std::env::consts::OS },
            "system_version":"", "window_type":"electron"
        }).to_string(),
        "headers":{"OAI-Language":"en","X-OpenAI-Attach-Auth":"1","X-OpenAI-Attach-Integrity-State":"1","originator":"Codex Desktop"},
        "retry":false, "returnErrorResponse":true
    }));
    let response = host::json_body(&host.fetch(&request)?)?;
    let payload: Value = serde_json::from_str(
        response["statsigPayload"]
            .as_str()
            .context("Missing Statsig payload")?,
    )?;
    Ok(payload)
}

async fn remove_marketplace(bridge: &Bridge, name: &str, roots: &[String]) -> Result<()> {
    ensure!(
        !ui::screens::settings::integrations::builtin_marketplace(name),
        "Built-in marketplaces cannot be removed"
    );
    let config: Value = bridge
        .request("config/read", json!({"includeLayers":false}))
        .await?;
    ensure!(
        config["config"]["marketplaces"].get(name).is_some(),
        "Only configured marketplaces can be removed"
    );
    let installed: Value = bridge
        .request("plugin/installed", json!({"cwds":roots}))
        .await?;
    let mut seen = HashSet::new();
    for marketplace in installed["marketplaces"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|marketplace| marketplace["name"] == name)
    {
        for plugin in marketplace["plugins"].as_array().into_iter().flatten() {
            let id = plugin["id"]
                .as_str()
                .context("Installed plugin has no identifier")?;
            if seen.insert(id) {
                uninstall_plugin(bridge, plugin).await?;
            }
        }
    }
    bridge
        .request::<_, Value>("marketplace/remove", json!({"marketplaceName":name}))
        .await?;
    Ok(())
}

async fn uninstall_plugin(bridge: &Bridge, plugin: &Value) -> Result<()> {
    let id = plugin["id"].as_str().context("Plugin has no identifier")?;
    ensure!(
        id != "code-review@openai-bundled",
        "The Code Review plugin cannot be uninstalled"
    );
    bridge
        .request::<_, Value>("plugin/uninstall", json!({"pluginId":id}))
        .await?;
    Ok(())
}

fn quote(key: &str) -> Result<String> {
    ensure!(!key.is_empty(), "Configuration key is empty");
    Ok(serde_json::to_string(key)?)
}

fn edit(key: String, value: Value, strategy: &str) -> Value {
    json!({"keyPath":key,"value":value,"mergeStrategy":strategy})
}

async fn write(bridge: &Bridge, expected_version: Option<&str>, edits: Vec<Value>) -> Result<()> {
    let response: Value = bridge
        .request(
            "config/batchWrite",
            json!({"edits":edits,"filePath":null,"expectedVersion":expected_version,"reloadUserConfig":true}),
        )
        .await?;
    ensure!(
        response["status"] != "okOverridden",
        "Another config layer overrides these settings"
    );
    Ok(())
}

pub(crate) fn authorization_url(response: &Value) -> Result<&str> {
    let url = response["authorizationUrl"]
        .as_str()
        .context("MCP OAuth login returned an empty authorization URL")?;
    let parsed =
        url::Url::parse(url).context("MCP OAuth login returned an invalid authorization URL")?;
    ensure!(
        matches!(parsed.scheme(), "https" | "http") && parsed.host_str().is_some(),
        "MCP OAuth login returned an invalid authorization URL"
    );
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panic_hook() {
        #[cfg(target_os = "macos")]
        std::panic::set_hook(Box::new(|info| {
            eprintln!("{info}");
            std::process::exit(101);
        }));
    }

    #[test]
    fn settings_keep_file_handlers_without_retaining_tool_schemas() {
        let mut data = json!({"data":[{"name":"demo","authStatus":"notLoggedIn","tools":{
            "read":{"inputSchema":{"description":"x".repeat(4096)}},
            "viewer":{"title":"PDF", "inputSchema":{"description":"x".repeat(4096)},
                      "_meta":{"ui":{"resourceUri":"ui://demo/pdf"},"openai/ui":{
                        "entrypoints":[{"type":"file","extensions":["pdf"]}]}}}
        }}]});
        compact_server_statuses(&mut data);
        let server=&data["data"][0];
        assert_eq!(server["authStatus"],"notLoggedIn");
        assert_eq!(server["tools"]["viewer"]["_meta"]["ui"]["resourceUri"],"ui://demo/pdf");
        assert_eq!(server["tools"]["viewer"]["title"],"PDF");
        assert!(data.to_string().len() < 1024, "unused MCP schema data kept in settings");
    }

    #[test]
    fn plugin_hook_trust_writes_both_halves_of_the_composite_hash() -> Result<()> {
        let hooks = [
            (
                "a@p:h.json:stop:0:0".to_owned(),
                "sha256:aa/sha256:cc".to_owned(),
            ),
            ("/u/hooks.json:stop:0:0".to_owned(), "sha256:bb".to_owned()),
        ];
        let edits = trust_edits(&hooks)?;
        let pairs: Vec<_> = edits
            .iter()
            .map(|e| (e["keyPath"].as_str().unwrap(), e["value"].as_str().unwrap()))
            .collect();
        assert_eq!(
            pairs,
            [
                (
                    r#"hooks.state."a@p:h.json:stop:0:0".trusted_hash"#,
                    "sha256:aa"
                ),
                (
                    r#"hooks.state."a@p:h.json:stop:0:0".trusted_content_hash"#,
                    "sha256:cc"
                ),
                (
                    r#"hooks.state."/u/hooks.json:stop:0:0".trusted_hash"#,
                    "sha256:bb"
                ),
            ]
        );
        Ok(())
    }

    #[test]
    fn oauth_completion_during_a_refresh_runs_a_fresh_read_afterward() {
        panic_hook();
        let mut state = State {
            pending: true,
            ..Default::default()
        };
        state.oauth.insert(
            "service".into(),
            Some("https://service.example/authorize".into()),
        );
        let event = Event::Notification {
            method: "mcpServer/oauthLogin/completed".into(),
            params: json!({"name":"service","success":true}),
        };
        let completed = complete_oauth(&mut state, &event).unwrap();
        assert!(!completed.refresh_now);
        assert!(!state.oauth.contains_key("service"));
        assert!(finish_operation(&mut state));
        assert!(!state.pending);
        assert!(!finish_operation(&mut state));
    }

    #[test]
    fn failed_oauth_completion_keeps_other_servers_pending() {
        panic_hook();
        let mut state = State::default();
        state.oauth.insert("service".into(), None);
        state.oauth.insert("other".into(), None);
        let event = Event::Notification {
            method: "mcpServer/oauthLogin/completed".into(),
            params: json!({"name":"service","success":false,"error":"Cancelled"}),
        };
        let completed = complete_oauth(&mut state, &event).unwrap();
        assert_eq!(completed.error, Some("Cancelled"));
        assert!(!completed.refresh_now);
        assert_eq!(
            state.oauth.keys().map(String::as_str).collect::<Vec<_>>(),
            ["other"]
        );
    }

    #[test]
    fn account_changes_discard_old_gate_and_login_state() {
        panic_hook();
        let mut state = State {
            pending: true,
            gates_loaded: true,
            evaluations: Arc::new(json!({"old":"account"})),
            ..Default::default()
        };
        state
            .oauth
            .insert("service".into(), Some("https://old.example".into()));
        let previous = state.identity_generation;
        invalidate_identity(&mut state);
        assert_ne!(state.identity_generation, previous);
        assert!(!state.gates_loaded);
        assert!(state.evaluations.is_null());
        assert!(state.oauth.is_empty());
    }

    #[test]
    fn oauth_cannot_open_an_executable_or_local_file_url() {
        #[cfg(target_os = "macos")]
        std::panic::set_hook(Box::new(|info| {
            eprintln!("{info}");
            std::process::exit(101);
        }));
        for url in ["javascript:alert(1)", "file:///etc/passwd", "", "not a url"] {
            assert!(authorization_url(&json!({"authorizationUrl":url})).is_err());
        }
        assert_eq!(
            authorization_url(&json!({"authorizationUrl":"https://service.example/authorize"}))
                .unwrap(),
            "https://service.example/authorize"
        );
    }

    #[test]
    fn login_completion_queues_one_refresh_while_an_operation_runs() {
        let mut state = State {
            pending: true,
            ..Default::default()
        };
        assert!(defer_if_busy(&mut state, &Action::Refresh));
        assert!(defer_if_busy(&mut state, &Action::Refresh));
        assert!(state.refresh_requested);
        state.pending = false;
        assert!(std::mem::take(&mut state.refresh_requested));
        assert!(!defer_if_busy(&mut state, &Action::Refresh));
        assert!(!state.refresh_requested);
    }

    #[test]
    fn old_server_forms_do_not_overwrite_newer_settings() -> Result<()> {
        const SERVER: &str = r#"
import json, sys
config = {"command":"server", "tool_timeout_sec":90}
for line in sys.stdin:
    request = json.loads(line)
    params = request.get("params", {})
    if request["method"] == "config/batchWrite":
        if params.get("expectedVersion") != "current":
            print(json.dumps({"id":request["id"],"error":{"code":-32001,"message":"Configuration version mismatch"}}), flush=True)
            continue
        config = params["edits"][0]["value"]
        result = {"status":"ok"}
    elif request["method"] == "config/read":
        result = {"config":{"mcp_servers":{"service":config}}}
    else:
        continue
    print(json.dumps({"id":request["id"],"result":result}), flush=True)
"#;
        let mut command = std::process::Command::new(if cfg!(windows) { "python.exe" } else { "python3" });
        command.args(["-u", "-c", SERVER]);
        let (bridge, _) = Bridge::spawn(command)?;
        let stale = Action::SaveServer {
            key: "service".into(),
            config: json!({"command":"updated", "tool_timeout_sec":30}),
            expected_version: "old".into(),
        };
        let result = pollster::block_on(execute_server_action(&bridge, &stale, &json!({})));
        let error = result.expect_err("a stale form must not replace newer settings");
        assert!(error.to_string().contains("Configuration version mismatch"));
        let mut state = State::default();
        assert_eq!(
            integration_failed(&mut state, &stale, error).as_deref(),
            Some("Could not save MCP server")
        );
        assert_eq!(state.form_saved, 0);
        assert!(
            state
                .form_error
                .as_deref()
                .is_some_and(|message| message.contains("Configuration version mismatch"))
        );
        let current: Value = pollster::block_on(bridge.request("config/read", json!({})))?;
        assert_eq!(
            current["config"]["mcp_servers"]["service"]["tool_timeout_sec"],
            90
        );
        let fresh = Action::SaveServer {
            key: "service".into(),
            config: json!({"command":"updated", "tool_timeout_sec":90}),
            expected_version: "current".into(),
        };
        pollster::block_on(execute_server_action(&bridge, &fresh, &current))?;
        let current: Value = pollster::block_on(bridge.request("config/read", json!({})))?;
        assert_eq!(
            current["config"]["mcp_servers"]["service"],
            json!({"command":"updated","tool_timeout_sec":90})
        );
        Ok(())
    }

    #[test]
    fn closing_another_window_keeps_the_first_manager_connected() -> Result<()> {
        let home = tempfile::tempdir()?;
        let fixture =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/readback.jsonl");
        let mut cx = gpui::HeadlessAppContext::with_platform(
            textsys::text_system(),
            Arc::new(theme::Assets),
            || Ok(None),
        );
        cx.update(|cx| {
            theme::load_fonts(cx);
            cx.set_global(theme::Theme::dark());
            cx.set_global(crate::host_settings::Settings::default());
            crate::init(cx);
        });
        let open = |cx: &mut gpui::HeadlessAppContext| -> Result<_> {
            let (bridge, events) = Bridge::replay(&fixture)?;
            let window =
                cx.open_window(gpui::size(gpui::px(1280.), gpui::px(832.)), |window, cx| {
                    cx.new(|cx| {
                        Root::new(
                            crate::State::default(),
                            bridge,
                            events,
                            home.path().display().to_string(),
                            window,
                            cx,
                        )
                    })
                })?;
            let root = cx.read_window(&window, |root, _| root)?;
            cx.update(|cx| {
                root.update(cx, |root, cx| {
                    root.set_host(Arc::new(host::LocalHost::new(home.path())), cx);
                    root.load_settings_integrations(cx);
                })
            });
            Ok((window, root))
        };
        let (_first_window, first) = open(&mut cx)?;
        let (second_window, second) = open(&mut cx)?;
        let first_state = cx.update(|cx| first.read(cx).settings_integrations.clone());
        let second_state = cx.update(|cx| second.read(cx).settings_integrations.clone());
        cx.update_window(second_window.into(), |_, window, _| window.remove_window())?;
        drop(second);
        cx.update(|cx| {
            first_state.update(cx, |state, _| {
                state.pending = true;
                state.refresh_requested = false;
            });
            second_state.update(cx, |state, _| state.refresh_requested = false);
            let dispatch = first_state
                .read(cx)
                .dispatch
                .clone()
                .expect("first manager dispatch");
            dispatch(Action::Refresh, cx);
            assert!(first_state.read(cx).refresh_requested);
            assert!(!second_state.read(cx).refresh_requested);
        });
        Ok(())
    }
}
