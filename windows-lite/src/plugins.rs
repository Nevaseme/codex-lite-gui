//! Per-process policy for the bundled Windows client. Never write to CODEX_HOME.
use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

pub(crate) const FIREBASE: &str = "firebase@openai-curated-remote";
const SERVER: &str = "mcp_servers.firebase";
const VERSION: &str = "16.0.1";

fn eligible(text: &str) -> bool {
    let Ok(cfg) = text.trim_start_matches('\u{feff}').parse::<toml::Table>() else {
        return false;
    };
    !cfg.contains_key("profile")
        && !cfg.contains_key("profiles")
        && cfg
            .get("mcp_servers")
            .and_then(|v| v.get("firebase"))
            .is_none()
        && cfg
            .get("features")
            .and_then(|v| v.get("plugins"))
            .and_then(|v| v.as_bool())
            != Some(false)
        && cfg
            .get("plugins")
            .and_then(|v| v.get(FIREBASE))
            .is_none_or(|v| {
                v.as_table().is_some_and(|t| {
                    t.len() == 1 && t.get("enabled").and_then(|v| v.as_bool()) == Some(true)
                })
            })
}

fn original() -> Value {
    json!({"command":"npx","args":["-y","firebase-tools@latest","mcp","--dir","."],
        "env":{"IS_FIREBASE_MCP":"true"}})
}

// Use only the dedicated installation, never a package or executable in the
// workspace or an arbitrary npm cache. Fall back to the installed manifest.
fn dedicated(local: &Path) -> Option<Value> {
    let root = local.join("CodexLite/firebase").join(VERSION);
    let pkg = root.join("node_modules/firebase-tools");
    let metadata: Value = serde_json::from_slice(&fs::read(pkg.join("package.json")).ok()?).ok()?;
    let entry = pkg.join("lib/bin/firebase.js");
    if metadata["name"] != "firebase-tools"
        || metadata["version"] != VERSION
        || metadata["bin"]["firebase"] != "./lib/bin/firebase.js"
        || !entry.is_file()
        || !entry
            .canonicalize()
            .ok()?
            .starts_with(root.canonicalize().ok()?)
    {
        return None;
    }
    // Resolve the user's selected runtime without asking a project-local
    // package.json to choose a Node binary or starting a Volta shim.
    let volta = local.join("Volta/tools");
    let platform: Value =
        serde_json::from_slice(&fs::read(volta.join("user/platform.json")).ok()?).ok()?;
    let version = platform["node"]["runtime"].as_str()?;
    if !supported_runtime(version) {
        return None;
    }
    let node = volta.join("image/node").join(version).join("node.exe");
    if !node.is_file() {
        return None;
    }
    Some(json!({"command":node,"args":[entry,"mcp","--dir","."],
        "env":{"IS_FIREBASE_MCP":"true"}}))
}

fn supported_runtime(version: &str) -> bool {
    let mut parts = version.split('.').map(|v| v.parse::<u32>());
    matches!(
        (parts.next(), parts.next(), parts.next(), parts.next()),
        (Some(Ok(22 | 24 | 26)), Some(Ok(_)), Some(Ok(_)), None)
    )
}

#[derive(Default)]
pub(crate) struct Policy {
    demand: std::collections::BTreeSet<String>,
    pub(crate) firebase: Option<Value>,
}

// Directory recommendations for *uninstalled* tools can deserialize the entire
// remote catalog on every turn. Keep installed plug-ins, apps, skills, explicit
// searches, and our demand loader independent of this optional feature.
fn apply_suggestions(cmd: &mut Command, prefs: &Value) {
    if let Some(on) = prefs["lite-tool-suggest"].as_bool() {
        cmd.arg("-c").arg(format!("features.tool_suggest={on}"));
    }
}

pub(crate) fn apply(cmd: &mut Command) -> Policy {
    if env::var_os("CODEX_LITE_ORIGINAL_MCP").is_some() {
        return Policy::default();
    }
    let prefs = env::var_os("APPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .and_then(|dir| fs::read(dir.join("codex-gpui/host-settings.json")).ok())
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .unwrap_or_default();
    apply_suggestions(cmd, &prefs);
    let modes = &prefs[crate::plugin_modes::KEY];
    let server = matches!(modes[FIREBASE].as_str(), Some("demand" | "always"))
        .then(firebase_server)
        .flatten();
    Policy::launch(cmd, modes, server)
}

impl Policy {
    fn launch(cmd: &mut Command, modes: &Value, server: Option<Value>) -> Self {
        let mut policy = Self::default();
        for (id, mode) in crate::plugin_modes::entries(modes) {
            if id == FIREBASE
                && mode != "off"
                && let Some(value) = &server
            {
                // Preserve discovery of Firebase skills. The dedicated launcher
                // is optional and only used for an explicitly opted-in profile.
                cmd.arg("-c").arg(format!(
                    "mcp_servers.firebase={{command={},args={},env={{IS_FIREBASE_MCP=\"true\"}},enabled={},startup_timeout_sec=45}}",
                    value["command"], value["args"], mode == "always"
                ));
                if mode == "demand" {
                    policy.firebase = Some(value.clone());
                }
                cmd.arg("-c").arg(format!("plugins.{id}.enabled=true"));
                continue;
            }
            cmd.arg("-c")
                .arg(format!("plugins.{id}.enabled={}", mode == "always"));
            if mode == "demand" {
                policy.demand.insert(id.to_owned());
            }
        }
        policy
    }

    pub(crate) fn prepare(&self, params: &mut Value) {
        if let Some(map) = params.as_object_mut() {
            let internal = map.remove("litePluginProbe") == Some(Value::Bool(true));
            if !internal && (!self.demand.is_empty() || self.firebase.is_some()) {
                let mut names: Vec<_> = self.demand.iter().map(String::as_str).collect();
                if self.firebase.is_some() {
                    names.push(FIREBASE);
                }
                crate::plugin_tools::register(params, names, self.firebase.is_some());
            }
        }
        self.configure(params);
    }

    pub(crate) fn configure(&self, params: &mut Value) {
        let Some(map) = params.as_object_mut() else {
            return;
        };
        let requested = map.remove("litePlugins").unwrap_or_default();
        let legacy = map.remove("liteFirebase");
        if !params["threadSource"].is_null() {
            return;
        }
        if !params["config"].is_null() && !params["config"].is_object() {
            return;
        }
        let mut firebase = legacy == Some(Value::Bool(true));
        for id in requested
            .as_array()
            .into_iter()
            .flatten()
            .take(32)
            .filter_map(Value::as_str)
        {
            if id == FIREBASE {
                firebase = true;
            }
            if !self.demand.contains(id) {
                continue;
            }
            let prefix = format!("plugins.{id}.");
            if params["config"].as_object().is_some_and(|cfg| {
                cfg.keys().any(|k| {
                    k == "plugins" || k.starts_with(&prefix) || k == prefix.trim_end_matches('.')
                })
            }) {
                continue;
            }
            params["config"][format!("{prefix}enabled")] = json!(true);
        }
        if firebase && let Some(server) = self.firebase.as_ref() {
            configure_firebase(params, server);
        }
    }
}

fn firebase_server() -> Option<Value> {
    if env::var_os("CODEX_PROFILE").is_some() {
        return None;
    }
    let home = env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join(".codex")))?;
    if !eligible(&fs::read_to_string(home.join("config.toml")).ok()?) {
        return None;
    }
    let cache = home.join("plugins/cache/openai-curated-remote/firebase");
    if !cache.join(".codex-remote-plugin-install.json").is_file() {
        return None;
    }
    let manifest: Value =
        serde_json::from_slice(&fs::read(cache.join("1.2.0/.mcp.json")).ok()?).ok()?;
    if manifest["mcpServers"]["firebase"] != original() {
        return None;
    }
    let mut value = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .as_deref()
        .and_then(dedicated)
        .unwrap_or_else(original);
    value["enabled"] = json!(true);
    value["startup_timeout_sec"] = json!(45);
    Some(value)
}

fn configure_firebase(params: &mut Value, server: &Value) {
    let cfg = &params["config"];
    if !cfg.is_null()
        && cfg.as_object().is_none_or(|m| {
            m.keys().any(|k| {
                k == SERVER
                    || k.starts_with("mcp_servers.firebase.")
                    || k == "mcp_servers"
                    || k == "plugins"
                    || k.starts_with("plugins.firebase@")
            })
        })
    {
        return;
    }
    params["config"][SERVER] = server.clone();
}

#[test]
fn suggestions_are_independent_and_require_an_explicit_boolean() {
    for (setting, expected) in [
        (Value::Null, vec![]),
        (json!("false"), vec![]),
        (json!(false), vec!["-c", "features.tool_suggest=false"]),
        (json!(true), vec!["-c", "features.tool_suggest=true"]),
    ] {
        let mut cmd = Command::new("codex");
        apply_suggestions(&mut cmd, &json!({"lite-tool-suggest":setting}));
        assert_eq!(cmd.get_args().collect::<Vec<_>>(), expected);
    }
}

#[test]
fn only_supported_version_directories() {
    assert!(supported_runtime("24.14.1"));
    for version in [
        "../../node",
        "24.0.1/../evil",
        "22",
        "20.7.7",
        "24.0.0-test",
    ] {
        assert!(!supported_runtime(version));
    }
}

#[test]
fn leave_profiles_and_explicit_overrides_alone() {
    assert!(eligible("[mcp_servers.kiro]\ncommand='node'"));
    for config in [
        "profile='other'",
        "[profiles.default]",
        "[features]\nplugins=false",
        "[mcp_servers.firebase]\ncommand='custom'",
        "[plugins.'firebase@openai-curated-remote']\nenabled=false",
        "[plugins.'firebase@openai-curated-remote']\nenabled=true\nother=true",
        "bad config",
    ] {
        assert!(!eligible(config), "{config}");
    }
}

#[test]
fn preserve_existing_request_overrides_even_with_a_marker() {
    for mut params in [
        json!({"liteFirebase":"true"}),
        json!({"liteFirebase":true,"config":{"mcp_servers.firebase.enabled":false}}),
        json!({"liteFirebase":true,"config":{"mcp_servers":{"firebase":{}}}}),
        json!({"liteFirebase":true,"config":{"plugins.firebase@openai-curated-remote.enabled":false}}),
        json!({"liteFirebase":true,"threadSource":"automation"}),
    ] {
        let old = params["config"].clone();
        Policy {
            firebase: Some(original()),
            ..Default::default()
        }
        .configure(&mut params);
        assert!(params.get("liteFirebase").is_none());
        assert_eq!(old, params["config"]);
    }
}

#[test]
fn no_preferences_leave_every_plugin_untouched() {
    for modes in [
        Value::Null,
        json!({}),
        json!({"p@x.bad":"off","bad@x":"other"}),
    ] {
        let mut cmd = Command::new("codex");
        let p = Policy::launch(&mut cmd, &modes, None);
        assert_eq!(cmd.get_args().count(), 0);
        assert!(p.demand.is_empty() && p.firebase.is_none());
    }
}

#[test]
fn per_plugin_modes_only_activate_explicit_demand_entries() {
    let modes =
        json!({"a@local":"always", "b@local":"off", "c@local":"demand", "c@other":"demand"});
    let mut cmd = Command::new("codex");
    let policy = Policy::launch(&mut cmd, &modes, None);
    let args = cmd.get_args().collect::<Vec<_>>();
    for expected in [
        "plugins.a@local.enabled=true",
        "plugins.b@local.enabled=false",
        "plugins.c@local.enabled=false",
        "plugins.c@other.enabled=false",
    ] {
        assert!(args.iter().any(|a| *a == expected));
    }
    let mut params = json!({"litePlugins":["a@local","c@other","b@local","unknown@x","c@local.enabled=false",{}]});
    policy.configure(&mut params);
    assert_eq!(params, json!({"config":{"plugins.c@other.enabled":true}}));
    for mut params in [
        json!({"threadSource":"automation"}),
        json!({"config":{"plugins.c@local.enabled":false}}),
        json!({"config":{"plugins":{}}}),
        json!({"config":"invalid"}),
    ] {
        let old = params.clone();
        params["litePlugins"] = json!(["c@local"]);
        policy.configure(&mut params);
        assert_eq!(params, old);
    }
}

#[test]
fn firebase_server_is_scoped_even_with_a_dedicated_launcher() {
    for mode in ["off", "always", "demand"] {
        let mut cmd = Command::new("codex");
        let policy = Policy::launch(&mut cmd, &json!({(FIREBASE):mode}), Some(original()));
        let mut params = json!({"litePlugins":[FIREBASE]});
        policy.configure(&mut params);
        assert!(params.get("litePlugins").is_none());
        assert_eq!(params["config"][SERVER].is_object(), mode == "demand");
        assert_eq!(cmd.get_args().count(), if mode == "off" { 2 } else { 4 });
    }
}
