//! A small per-conversation MCP catalog. Listing it never starts the requested
//! plugins. A load uses the existing CLI's plugin resolver in a disposable,
//! model-free scope. No arbitrary command, config, server or thread from the model.
use crate::{mobile::Rpc, plugin_modes, plugins::FIREBASE};
use serde_json::{Value, json};
use std::{
    env,
    io::{self, BufRead, Write},
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const SERVER: &str = "mcp_servers.lite_plugins";

fn eligible(params: &Value, id: &str) -> bool {
    let cfg = &params["config"];
    plugin_modes::valid_id(id)
        && !params["litePlugins"]
            .as_array()
            .is_some_and(|items| items.iter().any(|v| v == id))
        && !(id == FIREBASE && params["liteFirebase"] == true)
        && !(id == FIREBASE
            && (!cfg["mcp_servers.firebase"].is_null()
                || !cfg["mcp_servers"]["firebase"].is_null()))
        && !params["disabledPluginIds"]
            .as_array()
            .is_some_and(|items| items.iter().any(|v| v == id))
        && !cfg.as_object().is_some_and(|map| {
            map.keys().any(|k| {
                k == "plugins"
                    || k == &format!("plugins.{id}")
                    || k.starts_with(&format!("plugins.{id}."))
            })
        })
}

pub(crate) fn register(params: &mut Value, mut ids: Vec<&str>, dedicated: bool) {
    let cfg = &params["config"];
    if !params["threadSource"].is_null()
        || (!cfg.is_null() && !cfg.is_object())
        || !cfg[SERVER].is_null()
        || !cfg["mcp_servers"]["lite_plugins"].is_null()
        || cfg["features.plugins"] == false
        || cfg["features"]["plugins"] == false
        || cfg.as_object().is_some_and(|obj| {
            obj.keys()
                .any(|key| key.starts_with("mcp_servers.lite_plugins."))
        })
    {
        return;
    }
    ids.retain(|id| eligible(params, id));
    if ids.is_empty() {
        return;
    }
    let (Ok(exe), Ok(socket), Ok(nonce)) = (
        env::current_exe(),
        crate::shared::socket(),
        getrandom::u64(),
    ) else {
        return;
    };
    // Keep separate catalogs even on CLIs sharing identical stdio connections.
    let mut entry = json!({"command":exe,"args":["--plugin-tools"],
        "env":{"LITE_PLUGIN_IDS":ids.join(","),"LITE_PLUGIN_SOCKET":socket,
            "LITE_PLUGIN_SCOPED":nonce.to_string(),"LITE_PLUGIN_FIREBASE":if dedicated{"1"}else{"0"}},
        "enabled":true,"startup_timeout_sec":12,"tool_timeout_sec":155,
        "tools":{"call_plugin":{"approval_mode":"prompt"}}});
    if let Some(cwd) = params["cwd"]
        .as_str()
        .filter(|p| Path::new(p).is_absolute())
    {
        entry["cwd"] = json!(cwd);
    }
    params["config"][SERVER] = entry;
}

fn catalog(ids: &[&str]) -> Value {
    let plugin = json!({"type":"string","enum":ids});
    let names = ids
        .iter()
        .map(|id| id.split('@').next().unwrap_or(id))
        .collect::<Vec<_>>()
        .join(", ");
    json!({"tools":[
        {"name":"load_plugin","description":format!("Use when the task needs an on-demand plugin ({names}), even without an @mention. Load its tools and skills. Optionally filter schemas by tool name."),
         "inputSchema":{"type":"object","properties":{"plugin":plugin,"filter":{"type":"string"}},"required":["plugin"],"additionalProperties":false}},
        {"name":"call_plugin","description":"Run one previously discovered plugin tool using its exact server, tool and arguments. Never retry a failed action automatically.",
         "inputSchema":{"type":"object","properties":{"plugin":plugin,"server":{"type":"string"},"tool":{"type":"string"},"arguments":{"type":"object"}},"required":["plugin","server","tool","arguments"],"additionalProperties":false}}
    ]})
}

fn text_result(text: &str, failed: bool) -> Value {
    json!({"isError":failed,"content":[{"type":"text","text":text}]})
}

type Result<T> = std::result::Result<T, &'static str>;
struct Scope {
    socket: PathBuf,
    plugin: String,
    thread: String,
    tools: Vec<Value>,
    skills: Vec<Value>,
}

fn rpc(socket: &Path) -> Result<Rpc> {
    Rpc::connect(socket, Duration::from_secs(110)).map_err(|_| "Lite session unavailable.")
}

impl Drop for Scope {
    fn drop(&mut self) {
        if let Ok(mut rpc) = Rpc::connect(&self.socket, Duration::from_secs(3)) {
            let _ = rpc.call("thread/unsubscribe", json!({"threadId":self.thread}));
        }
    }
}

fn resolved_tools(status: &Value, plugin: &str, dedicated: bool) -> Vec<Value> {
    let mut tools = Vec::new();
    for item in status["data"].as_array().into_iter().flatten() {
        let Some(name) = item["name"].as_str() else {
            continue;
        };
        if name == "lite_plugins" || name == "codex_lite" || !item["environmentId"].is_null() {
            continue;
        }
        // Only the verified Firebase adapter is deliberately registered as a
        // standalone server. Other tools must be attributed to the exact plugin.
        if item["pluginId"] != plugin
            && !(dedicated
                && plugin == FIREBASE
                && name == "firebase"
                && item["pluginId"].is_null())
        {
            continue;
        }
        for (tool, def) in item["tools"].as_object().into_iter().flatten() {
            if def["name"] != *tool || !def["inputSchema"].is_object() {
                continue;
            }
            let description: String = def["description"]
                .as_str()
                .unwrap_or_default()
                .chars()
                .take(240)
                .collect();
            tools.push(json!({"server":name,"tool":tool,"description":description,"inputSchema":def["inputSchema"]}));
        }
    }
    tools
}

fn inventory(installed: &Value, plugin: &str) -> Result<(Value, Value)> {
    // Lite already owns the 60 s reuse interval. An additional CLI delay
    // after unsubscribe would double it and retain switched-away plugins.
    // Only the disposable scope gets this override, never the user's chat.
    let mut config = json!({"thread_unload_delay_secs":0});
    let mut info = None;
    for market in installed["marketplaces"].as_array().into_iter().flatten() {
        for p in market["plugins"].as_array().into_iter().flatten() {
            let Some(id) = p["id"].as_str().filter(|id| plugin_modes::valid_id(id)) else {
                continue;
            };
            if id != plugin {
                if p["enabled"] == true {
                    config[format!("plugins.{id}.enabled")] = json!(false)
                }
                continue;
            }
            if p["installed"] != true
                || !p["disabledReason"].is_null()
                || p["availability"]
                    .as_str()
                    .is_some_and(|v| !matches!(v, "AVAILABLE" | "ENABLED"))
            {
                return Err("This plugin is unavailable or restricted.");
            }
            let name = id.split_once('@').unwrap().0;
            info = Some(if let Some(path) = market["path"].as_str() {
                json!({"marketplacePath":path,"pluginName":name})
            } else {
                json!({"remoteMarketplaceName":market["name"],"pluginName":p["remotePluginId"].as_str().unwrap_or(name)})
            });
        }
    }
    Ok((
        config,
        info.ok_or("Plugin is not installed for this profile.")?,
    ))
}

impl Scope {
    fn start(socket: &Path, plugin: &str, dedicated: bool) -> Result<Self> {
        let cwd = env::current_dir().map_err(|_| "Missing workspace.")?;
        let mut client = rpc(socket)?;
        let installed = client
            .call("plugin/installed", json!({"cwds":[cwd]}))
            .map_err(|_| "Cannot read installed plugins.")?;
        let (mut config, detail) = inventory(&installed, plugin)?;
        let direct = plugin == FIREBASE && dedicated;
        let current = client
            .call("config/read", json!({}))
            .map_err(|_| "Cannot check server configuration.")?;
        if current["config"]["features"]["plugins"] == false {
            return Err("Plugins are disabled in this profile.");
        }
        for name in current["config"]["mcp_servers"]
            .as_object()
            .into_iter()
            .flat_map(|v| v.keys())
        {
            if !(direct && name == "firebase")
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
            {
                config[format!("mcp_servers.{name}.enabled")] = json!(false);
            }
        }
        let started = client
            .call(
                "thread/start",
                json!({"ephemeral":true,"cwd":cwd,"litePluginProbe":true,
            "config":config,"litePlugins":[plugin]}),
            )
            .map_err(|_| "Plugin initialization failed. No action sent.")?;
        let id = started["thread"]["id"]
            .as_str()
            .ok_or("No temporary plugin session.")?
            .to_owned();
        let mut scope = Self {
            socket: socket.to_owned(),
            plugin: plugin.to_owned(),
            thread: id,
            tools: vec![],
            skills: vec![],
        };
        let mut query = json!({"threadId":scope.thread,"detail":"toolsAndAuthOnly","limit":120});
        if direct {
            query["serverName"] = json!("firebase");
        }
        let status = client
            .call("mcpServerStatus/list", query)
            .map_err(|_| "Plugin inventory unavailable. No action sent.")?;
        if !status["nextCursor"].is_null() {
            return Err("Incomplete plugin inventory. Use an explicit @mention instead.");
        }
        scope.tools = resolved_tools(&status, plugin, dedicated);
        if scope.tools.is_empty()
            && !direct
            && let Ok(reply) = client.call("plugin/read", detail)
        {
            let data = &reply["plugin"];
            if data["summary"]["id"] == plugin {
                for skill in data["skills"].as_array().into_iter().flatten().take(48) {
                    if skill["enabled"] == true && skill["name"].is_string() {
                        scope.skills.push(json!({"skill":skill["name"],"path":skill["path"],"description":skill["shortDescription"]}));
                    }
                }
            }
        }
        if scope.tools.is_empty() && scope.skills.is_empty() {
            return Err(
                "No usable tools or skills. Check sign-in or try @name in a new conversation.",
            );
        }
        Ok(scope)
    }
    fn describe(&self, filter: &str) -> Value {
        let query = filter.to_ascii_lowercase();
        let mut list = Vec::new();
        let mut size = 0;
        let mut omitted = 0;
        for item in &self.tools {
            if !item["tool"]
                .as_str()
                .unwrap_or_default()
                .to_ascii_lowercase()
                .contains(&query)
            {
                continue;
            }
            size += item.to_string().len();
            if size > 24 * 1024 {
                omitted += 1;
                list.push(json!({"server":item["server"],"tool":item["tool"]}));
            } else {
                list.push(item.clone());
            }
        }
        let mut desc = json!({"plugin":self.plugin,"tools":list,"skills":self.skills});
        if omitted != 0 {
            desc["hint"] = json!("Use load_plugin with a tool name filter for omitted schemas.")
        }
        text_result(&desc.to_string(), false)
    }
    fn allowed(&self, args: &Value) -> bool {
        args["plugin"] == self.plugin
            && args["arguments"].is_object()
            && self
                .tools
                .iter()
                .any(|t| t["server"] == args["server"] && t["tool"] == args["tool"])
    }
    fn invoke(&self, args: &Value) -> Result<Value> {
        if !self.allowed(args) {
            return Err("Tool not in this plugin's inventory. Use load_plugin.");
        }
        let mut client = rpc(&self.socket)?;
        client
            .call(
                "mcpServer/tool/call",
                json!({"threadId":self.thread,"server":args["server"],"tool":args["tool"],
            "arguments":args["arguments"]}),
            )
            .map_err(|_| "Action outcome unknown. Check state before retrying.")
    }
}

fn call(
    ids: &[&str],
    socket: &Path,
    dedicated: bool,
    scope: &mut Option<Scope>,
    params: &Value,
) -> Result<Value> {
    let args = &params["arguments"];
    let name = args["plugin"]
        .as_str()
        .filter(|p| ids.contains(p))
        .ok_or("Plugin not available on demand.")?;
    match params["name"].as_str() {
        Some("load_plugin") => {
            if scope.as_ref().is_none_or(|s| s.plugin != name) {
                *scope = None;
                *scope = Some(Scope::start(socket, name, dedicated)?);
            }
            Ok(scope
                .as_ref()
                .unwrap()
                .describe(args["filter"].as_str().unwrap_or_default()))
        }
        Some("call_plugin") => {
            let active = scope
                .as_ref()
                .ok_or("Use load_plugin first. The previous inventory may have expired.")?;
            let result = active.invoke(args);
            if result.is_err() {
                *scope = None;
            }
            result
        }
        _ => Err("Unknown plugin operation."),
    }
}

pub(crate) fn serve() -> io::Result<()> {
    let socket = env::var_os("LITE_PLUGIN_SOCKET")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| io::Error::other("No session socket"))?;
    let list = env::var("LITE_PLUGIN_IDS").unwrap_or_default();
    let ids: Vec<_> = list
        .split(',')
        .filter(|id| plugin_modes::valid_id(id))
        .collect();
    if ids.is_empty() {
        return Err(io::Error::other("Empty plugin catalog"));
    }
    let dedicated = env::var("LITE_PLUGIN_FIREBASE").as_deref() == Ok("1");
    let (tx, rx) = mpsc::sync_channel(2);
    thread::spawn(move || {
        for line in io::stdin()
            .lock()
            .lines()
            .map_while(std::result::Result::ok)
        {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut out = io::BufWriter::new(io::stdout().lock());
    let mut active = None;
    let mut idle_since = Instant::now();
    loop {
        // Health checks and repeated tools/list calls must not keep an
        // otherwise unused plugin alive. Only tool activity renews the lease.
        let line = if active.is_some() {
            let left = Duration::from_secs(60).saturating_sub(idle_since.elapsed());
            if left.is_zero() {
                active = None;
                continue;
            }
            match rx.recv_timeout(left) {
                Ok(line) => line,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    active = None;
                    continue;
                }
                Err(_) => break,
            }
        } else if let Ok(line) = rx.recv() {
            line
        } else {
            break;
        };
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(id) = v.get("id") else { continue };
        let mut resp = json!({"jsonrpc":"2.0","id":id});
        match v["method"].as_str() {
            Some("initialize") => {
                resp["result"] = json!({"protocolVersion":v["params"]["protocolVersion"],
                "serverInfo":{"name":"lite_plugins","version":env!("CARGO_PKG_VERSION")},"capabilities":{"tools":{}}})
            }
            Some("ping") => resp["result"] = json!({}),
            Some("tools/list") => resp["result"] = catalog(&ids),
            Some("tools/call") => {
                resp["result"] = call(&ids, &socket, dedicated, &mut active, &v["params"])
                    .unwrap_or_else(|msg| text_result(msg, true));
                idle_since = Instant::now();
            }
            _ => resp["error"] = json!({"code":-32601,"message":"Unknown method"}),
        }
        crate::write_frame(&mut out, &resp)?;
        out.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn auto_mode_only_for_an_unrequested_local_plugin() {
        let id = "one@catalog";
        let mut p = json!({"litePlugins":["two@catalog"]});
        register(&mut p, vec![id, "two@catalog", "wrong.name@x"], false);
        assert_eq!(p["config"][SERVER]["env"]["LITE_PLUGIN_IDS"], id);
        assert_eq!(
            p["config"][SERVER]["tools"]["call_plugin"]["approval_mode"],
            "prompt"
        );
        for mut p in [
            json!({"litePlugins":[id]}),
            json!({"disabledPluginIds":[id]}),
            json!({"threadSource":"automation"}),
            json!({"config":{"features.plugins":false}}),
            json!({"config":{"plugins.one@catalog.enabled":false}}),
            json!({"config":{"mcp_servers.lite_plugins":{"enabled":false}}}),
            json!({"config":{"mcp_servers":{"lite_plugins":{"command":"custom"}}}}),
            json!({"config":{"mcp_servers.lite_plugins.enabled":false}}),
        ] {
            let old = p.clone();
            register(&mut p, vec![id], false);
            assert_eq!(old, p);
        }
    }

    #[test]
    fn no_user_chosen_path_or_server_in_catalog() {
        let ids = ["firebase@openai-curated-remote", "a@market"];
        let items = catalog(&ids);
        assert_eq!(items["tools"].as_array().unwrap().len(), 2);
        for item in items["tools"].as_array().unwrap() {
            assert_eq!(
                item["inputSchema"]["properties"]["plugin"]["enum"],
                json!(ids)
            );
            assert_eq!(item["inputSchema"]["additionalProperties"], false);
            for key in ["command", "cwd", "threadId", "config"] {
                assert!(item["inputSchema"]["properties"].get(key).is_none());
            }
        }
        let mut session = None;
        for input in [
            json!({"name":"load_plugin","arguments":{"plugin":"off@remote"}}),
            json!({"name":"call_plugin","arguments":{"plugin":"a@market","tool":"unknown"}}),
            json!({"name":"thread/start","arguments":{"plugin":"a@market"}}),
        ] {
            assert!(call(&ids, Path::new("unused"), false, &mut session, &input).is_err());
            assert!(session.is_none());
        }
    }

    #[test]
    fn exact_installed_identity_and_policy_required() {
        let id = "one@market";
        let installed = json!({"marketplaces":[{"name":"market","plugins":[{"id":id,"installed":true,"enabled":false},
            {"id":"two@market","installed":true,"enabled":true}]}]});
        let (cfg, detail) = inventory(&installed, id).unwrap();
        assert_eq!(
            cfg,
            json!({"plugins.two@market.enabled":false, "thread_unload_delay_secs":0})
        );
        assert_eq!(detail["pluginName"], "one");
        assert!(inventory(&installed, "one@other").is_err());
        for (key, value) in [
            ("installed", json!(false)),
            ("disabledReason", json!("restricted")),
            ("availability", json!("BLOCKED")),
        ] {
            let mut denied = installed.clone();
            denied["marketplaces"][0]["plugins"][0][key] = value;
            assert!(inventory(&denied, id).is_err());
        }
    }

    #[test]
    fn only_tools_attributed_to_the_selected_plugin_can_run() {
        let tool = json!({"check":{"name":"check","inputSchema":{"type":"object"}}});
        let status = json!({"data":[
            {"name":"one","pluginId":"one@local","tools":tool},
            {"name":"other","pluginId":"one@elsewhere","tools":tool},
            {"name":"firebase","pluginId":null,"tools":tool},
            {"name":"wrong","pluginId":"one@local","environmentId":"alternate","tools":tool},
            {"name":"lite_plugins","pluginId":"one@local","tools":tool},
            {"name":"standalone","tools":tool}
        ]});
        let tools = resolved_tools(&status, "one@local", false);
        assert_eq!(tools.len(), 1);
        assert!(resolved_tools(&status, FIREBASE, false).is_empty());
        assert_eq!(resolved_tools(&status, FIREBASE, true).len(), 1);
        let scope = Scope {
            socket: PathBuf::default(),
            plugin: "one@local".into(),
            thread: "test".into(),
            tools,
            skills: vec![],
        };
        let request = json!({"server":"one","plugin":"one@local","tool":"check","arguments":{}});
        assert!(scope.allowed(&request));
        for field in ["server", "plugin", "tool", "arguments"] {
            let mut bad = request.clone();
            bad[field] = json!("other");
            assert!(!scope.allowed(&bad));
        }
        assert!(!scope.describe("unrelated").to_string().contains("check"));
    }
}
