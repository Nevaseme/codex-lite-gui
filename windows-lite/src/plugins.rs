//! Per-process policy for the bundled Windows client. Never write to CODEX_HOME.
use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

const FIREBASE: &str = "firebase@openai-curated-remote";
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

pub(crate) fn apply(cmd: &mut Command) -> Option<Value> {
    if env::var_os("CODEX_LITE_ORIGINAL_MCP").is_some() {
        return None;
    }
    cmd.arg("-c")
        .arg("plugins.build-ios-apps@openai-curated-remote.enabled=false");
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
    // Keep plugin skills discoverable. A dormant explicit entry takes precedence
    // over the plugin command even during connection setup and global listing.
    cmd.arg("-c").arg(r#"mcp_servers.firebase={command="npx",args=["-y","firebase-tools@latest","mcp","--dir","."],env={IS_FIREBASE_MCP="true"},enabled=false}"#);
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

pub(crate) fn configure(params: &mut Value, server: Option<&Value>) {
    // Do not trust any command supplied as part of the signal.
    let marker = params
        .as_object_mut()
        .and_then(|m| m.remove("liteFirebase"));
    let Some(server) = server else { return };
    if marker != Some(Value::Bool(true)) || !params["threadSource"].is_null() {
        return;
    }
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
        configure(&mut params, Some(&original()));
        assert!(params.get("liteFirebase").is_none());
        assert_eq!(old, params["config"]);
    }
}
