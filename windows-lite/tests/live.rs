//! The caller selects a test CODEX_HOME. Never take over an existing session.
#[path = "../shared.rs"]
mod shared;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    thread,
    time::Duration,
};
use uds_windows::UnixStream;
fn call(s: &mut BufReader<UnixStream>, id: i32, m: &str, p: Value) -> Value {
    writeln!(s.get_mut(), "{}", json!({"id":id,"method":m,"params":p})).unwrap();
    loop {
        let mut line = String::new();
        assert_ne!(s.read_line(&mut line).unwrap(), 0);
        let mut msg: Value = serde_json::from_str(&line).unwrap();
        if msg["id"] == id && msg.get("method").is_none() {
            if let Some(e) = msg.get("error") {
                println!("{}: RPC error {}", m, e["code"]);
                return Value::Null;
            }
            return msg["result"].take();
        }
    }
}

#[test]
#[ignore = "uses local Codex CLI and the CODEX_HOME selected for this run"]
fn live() {
    let home = std::env::var_os("CODEX_HOME").expect("set CODEX_HOME explicitly");
    let path = shared::socket().unwrap();
    assert!(
        UnixStream::connect(&path).is_err(),
        "A session already owns this profile"
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_codex-session"))
        .arg("--serve")
        .stderr(Stdio::inherit())
        .creation_flags(0x08000000)
        .spawn()
        .unwrap();
    let check = std::panic::catch_unwind(|| {
        for _ in 0..120 {
            if shared::control(json!({"lite":"status"})).is_ok_and(|v| v["ready"] == true) {
                break;
            }
            thread::sleep(Duration::from_millis(250));
        }
        for round in 0..2 {
            let mut stream = BufReader::new(UnixStream::connect(&path).unwrap());
            stream
                .get_ref()
                .set_read_timeout(Some(Duration::from_secs(90)))
                .unwrap();
            let init = call(&mut stream, 1, "initialize", json!({}));
            assert!(init["userAgent"].is_string() && init["platformOs"].is_string());
            writeln!(stream.get_mut(), "{}", json!({"method":"initialized"})).unwrap();
            let data = call(&mut stream, 2, "thread/list", json!({"limit":10}));
            let threads = data["data"].as_array().unwrap();
            println!("Round {}: {} history entries", round + 1, threads.len());
            if round == 0 {
                let workspace = std::env::current_dir().unwrap();
                let skills = call(&mut stream, 3, "skills/list", json!({"cwds":[workspace]}));
                println!(
                    "Skills: {:?}",
                    skills["data"][0]["skills"].as_array().map(Vec::len)
                );
                let models = call(&mut stream, 4, "model/list", json!({}));
                println!("Models: {:?}", models["data"].as_array().map(Vec::len));
                if std::env::var_os("CODEX_LITE_SOL_PREFLIGHT").is_some() {
                    const MODEL: &str = "gpt-6.2-sol";
                    assert!(models["data"].as_array().unwrap().iter().any(|m| {
                        m["model"] == MODEL && m["supportedReasoningEfforts"]
                            .as_array().is_some_and(|levels| levels.iter()
                                .any(|item| item["reasoningEffort"] == "medium"))
                    }), "Requested Sol/medium combination not offered");
                    let start = call(
                        &mut stream, 41, "thread/start",
                        json!({"model":MODEL,"ephemeral":true,"sandbox":"read-only",
                           "approvalPolicy":"never","cwd":workspace,
                           "config":{"model_reasoning_effort":"medium"}}),
                    );
                    assert!(start["thread"]["id"].is_string(), "Preflight failed");
                    assert_eq!(start["model"], MODEL);
                    assert_eq!(start["reasoningEffort"], "medium");
                    println!("Sol/medium acknowledged for ephemeral session. No turn sent.");
                    let _ = call(&mut stream, 42, "thread/unsubscribe",
                        json!({"threadId":start["thread"]["id"]}));
                }
                let installed = call(
                    &mut stream,
                    31,
                    "plugin/installed",
                    json!({"cwds":[workspace]}),
                );
                println!(
                    "Plugin marketplaces loaded: {:?}, errors: {:?}",
                    installed["marketplaces"].as_array().map(Vec::len),
                    installed["marketplaceLoadErrors"].as_array().map(Vec::len)
                );
                let reloaded = call(
                    &mut stream,
                    32,
                    "skills/list",
                    json!({"cwds":[workspace],"forceReload":true}),
                );
                let entries = &reloaded["data"][0];
                let mut scopes = std::collections::BTreeMap::new();
                for skill in entries["skills"].as_array().into_iter().flatten() {
                    *scopes
                        .entry(skill["scope"].as_str().unwrap_or("?"))
                        .or_insert(0usize) += 1;
                }
                println!(
                    "Skills after forceReload: {scopes:?}, errors: {:?}",
                    entries["errors"].as_array().map(Vec::len)
                );
                let probe = std::env::var_os("CODEX_LITE_PROBE_TOOLS").is_some();
                let test_id = if probe {
                    let start = call(
                        &mut stream,
                        11,
                        "thread/start",
                        json!({"ephemeral":true,"sandbox":"read-only","cwd":workspace,"approvalPolicy":"never"}),
                    );
                    assert!(start["thread"]["id"].is_string());
                    start["thread"]["id"].clone()
                } else {
                    Value::Null
                };
                let servers = call(
                    &mut stream,
                    5,
                    "mcpServerStatus/list",
                    json!({"threadId":test_id}),
                );
                for search in ["kiro", "context7", "windows"] {
                    let names: Vec<_> = servers["data"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|v| v["name"].as_str())
                        .filter(|name| name.to_lowercase().contains(search))
                        .collect();
                    println!("{search} MCP: {}", names.len());
                    for server in servers["data"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|v| v["name"].as_str().is_some_and(|n| names.contains(&n)))
                    {
                        let keys: Vec<_> = server["tools"]
                            .as_object()
                            .into_iter()
                            .flat_map(|t| t.keys())
                            .filter(|key| {
                                search != "windows"
                                    || key.contains("status")
                                    || key.contains("version")
                                    || key.contains("health")
                            })
                            .take(30)
                            .collect();
                        println!("Available methods: {:?}", keys);
                        if probe {
                            for (name, args) in [
                                (
                                    "resolve-library-id",
                                    json!({"libraryName":"Rust","query":"Rust standard library"}),
                                ),
                                ("kiro_status", json!({})),
                                ("cua_health_report", json!({})),
                                ("version", json!({})),
                            ] {
                                if !server["tools"][name].is_object() {
                                    continue;
                                }
                                let r = call(
                                    &mut stream,
                                    12,
                                    "mcpServer/tool/call",
                                    json!({"threadId":test_id,"server":server["name"],"tool":name,"arguments":args}),
                                );
                                println!(
                                    "Read-only call {name}: {}",
                                    r["content"].is_array() && r["isError"] != true
                                );
                            }
                        }
                    }
                }
                let remote = call(&mut stream, 6, "remoteControl/status/read", json!({}));
                println!("Remote: {}", remote["status"]);
                if let Some(thread) = threads.first() {
                    let read = call(
                        &mut stream,
                        7,
                        "thread/read",
                        json!({"threadId":thread["id"],"includeTurns":false}),
                    );
                    assert_eq!(read["thread"]["id"], thread["id"]);
                    println!("Read verified (no resume, no turn).");
                } else if std::path::Path::new(&home)
                    .join("codex-lite-test")
                    .is_file()
                {
                    let start = call(
                        &mut stream,
                        8,
                        "thread/start",
                        json!({"sandbox":"read-only","approvalPolicy":"never"}),
                    );
                    assert!(start["thread"]["id"].is_string());
                    println!("Empty test thread created in isolated home.");
                }
            }
            let status = shared::control(json!({"lite":"status"})).unwrap();
            assert_eq!(status["pid"], child.id());
        }
    });
    let _ = shared::control(json!({"lite":"quit"}));
    for _ in 0..30 {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(100))
    }
    if child.try_wait().unwrap().is_none() {
        let _ = child.kill();
        panic!("backend did not stop")
    }
    check.unwrap();
}
