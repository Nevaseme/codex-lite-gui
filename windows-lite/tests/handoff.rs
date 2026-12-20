//! Optional live checks. Run individually, never concurrently on one CODEX_HOME.
#[path = "../src/lifecycle.rs"]
mod lifecycle;
#[path = "../shared.rs"]
mod shared;
use serde_json::{Value, json};
use std::{
    env,
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};
use uds_windows::UnixStream;
struct Engine {
    process: Child,
    _bundled_job: Option<std::os::windows::io::OwnedHandle>,
    out: Box<dyn Write>,
    inbox: Receiver<Value>,
    seq: u64,
    local: bool,
}
impl Drop for Engine {
    fn drop(&mut self) {
        if self.local {
            let _ = shared::control(json!({"lite":"quit"}));
            for _ in 0..30 {
                if self.process.try_wait().unwrap().is_some() {
                    return;
                }
                thread::sleep(Duration::from_millis(100))
            }
        }
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}
impl Engine {
    fn open(local: bool) -> Self {
        let path = shared::socket().unwrap();
        if local {
            assert!(
                UnixStream::connect(&path).is_err(),
                "Existing app session, aborting test"
            )
        }
        let exe = if local {
            env!("CARGO_BIN_EXE_codex-session").to_owned()
        } else {
            env::var("CODEX_BUNDLED_BIN").unwrap()
        };
        let mut child = Command::new(exe)
            .arg(if local { "--serve" } else { "app-server" })
            .creation_flags(0x08000000)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        // The external test engine does not run under Lite's job. Ensure
        // npm launchers cannot outlive this fixture and hold its pipes open.
        let bundled_job = (!local).then(|| {
            lifecycle::job(&child).unwrap_or_else(|error| {
                let _ = child.kill();
                let _ = child.wait();
                panic!("test process isolation failed: {error}");
            })
        });
        let (output, input): (Box<dyn Write>, Box<dyn std::io::Read + Send>) = if local {
            for _ in 0..80 {
                if shared::control(json!({"lite":"status"})).is_ok_and(|s| s["pid"] == child.id()) {
                    break;
                }
                thread::sleep(Duration::from_millis(125));
            }
            let conn = UnixStream::connect(path).unwrap();
            (Box::new(conn.try_clone().unwrap()), Box::new(conn))
        } else {
            (
                Box::new(child.stdin.take().unwrap()),
                Box::new(child.stdout.take().unwrap()),
            )
        };
        let (tx, rx) = mpsc::sync_channel(24);
        thread::spawn(move || {
            for line in BufReader::new(input).lines().map_while(Result::ok) {
                if let Ok(v) = serde_json::from_str(&line) {
                    if tx.send(v).is_err() {
                        break;
                    }
                }
            }
        });
        let mut e = Self {
            process: child,
            _bundled_job: bundled_job,
            out: output,
            inbox: rx,
            seq: 0,
            local,
        };
        e.rpc("initialize",json!({"clientInfo":{"name":"lite_handoff_test","version":"1"},"capabilities":{"experimentalApi":true}}));
        e.write(json!({"method":"initialized"}));
        e
    }
    fn write(&mut self, v: Value) {
        writeln!(self.out, "{v}").unwrap();
        self.out.flush().unwrap();
    }
    fn read(&self) -> Value {
        self.inbox
            .recv_timeout(Duration::from_secs(95))
            .expect("Timed out waiting for the test server")
    }
    fn rpc(&mut self, method: &str, params: Value) -> Value {
        self.seq += 1;
        self.write(json!({"method":method,"id":self.seq,"params":params}));
        loop {
            let mut v = self.read();
            if v.get("method").is_none() && v["id"] == self.seq {
                assert!(
                    v.get("error").is_none(),
                    "{method}: {} {}",
                    v["error"]["code"],
                    v["error"]["message"]
                        .as_str()
                        .unwrap_or("")
                        .chars()
                        .take(140)
                        .collect::<String>()
                );
                return v["result"].take();
            }
        }
    }
    fn turn(&mut self, id: &str, text: &str) -> String {
        self.turn_input(id, json!([{"type":"text","text":text}])).0
    }
    fn turn_input(&mut self, id: &str, input: Value) -> (String, String) {
        let result = self.rpc("turn/start", json!({"threadId":id,"input":input}));
        let turn = result["turn"]["id"].as_str().unwrap().to_owned();
        let mut reply = String::new();
        loop {
            let v = self.read();
            assert!(
                v.get("id").is_none(),
                "A human decision was requested; aborting the test"
            );
            if v["method"] == "item/completed"
                && v["params"]["turnId"] == turn
                && v["params"]["item"]["type"] == "agentMessage"
            {
                reply = v["params"]["item"]["text"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
            }
            if v["method"] == "turn/completed" && v["params"]["turn"]["id"] == turn {
                let status = &v["params"]["turn"]["status"];
                assert_eq!(
                    status,
                    "completed",
                    "Turn ended: {status}, {}",
                    v["params"]["turn"]["error"]["message"]
                        .as_str()
                        .unwrap_or_default()
                        .chars()
                        .take(160)
                        .collect::<String>()
                );
                break;
            }
        }
        thread::sleep(Duration::from_secs(1));
        (turn, reply)
    }
}

#[test]
#[ignore = "uses a temporary skill and one ephemeral read-only model turn"]
fn skill_smoke() {
    let folder = std::path::PathBuf::from(
        env::var_os("CODEX_LITE_EMPTY_DIR").expect("dedicated empty test directory"),
    );
    assert!(folder.is_absolute() && folder.read_dir().unwrap().next().is_none());
    let dir = folder.join(".agents/skills/lite-smoke");
    std::fs::create_dir_all(&dir).unwrap();
    let skill = dir.join("SKILL.md");
    let marker = format!("PASS{:016X}", getrandom::u64().unwrap());
    std::fs::File::create_new(&skill).unwrap().write_all(
        format!("---\nname: lite-smoke\ndescription: Return the unique marker for this offline skill selection check.\n---\nReply with only `{marker}`. Do not call tools or read any other file.\n").as_bytes()
    ).unwrap();
    let mut lite = Engine::open(true);
    let account = lite.rpc("account/read", json!({"refreshToken":false}));
    assert_eq!(
        account["account"]["type"], "chatgpt",
        "This test requires a ChatGPT account"
    );
    let catalog = lite.rpc("skills/list", json!({"cwds":[folder]}));
    let entry = catalog["data"][0]["skills"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| {
            v["name"] == "lite-smoke"
                && v["path"].as_str().is_some_and(|p| {
                    std::fs::canonicalize(p).ok() == std::fs::canonicalize(&skill).ok()
                })
        })
        .expect("fixture skill not discovered");
    let start = lite.rpc(
        "thread/start",
        json!({"cwd":folder,"ephemeral":true,"sandbox":"read-only","approvalPolicy":"never"}),
    );
    let (_,reply) = lite.turn_input(start["thread"]["id"].as_str().unwrap(),json!([
        {"type":"text","text":"Run $lite-smoke. Reply with just the exact marker specified by the skill. Do not call tools."},
        {"type":"skill","name":"lite-smoke","path":entry["path"]}
    ]));
    assert!(
        reply.trim() == marker,
        "Expected the marker that is only in SKILL.md"
    );
    println!("Verified skill discovery and execution in an ephemeral thread.");
}
#[test]
#[ignore = "creates a new persistent test conversation and uses two model turns"]
fn handoff() {
    let folder = std::fs::canonicalize(
        env::var_os("CODEX_LITE_EMPTY_DIR").expect("dedicated empty test directory"),
    )
    .unwrap();
    assert!(folder.read_dir().unwrap().next().is_none());
    let mut first = Engine::open(false);
    let start = first.rpc(
        "thread/start",
        json!({"cwd":folder,"sandbox":"read-only","approvalPolicy":"never"}),
    );
    let id = start["thread"]["id"].as_str().unwrap();
    let a = first.turn(
        id,
        "Codex Lite GUI compatibility test. Without using any tools, reply only TEST_A.",
    );
    println!("Bundled server completed turn A.");
    drop(first);
    let mut lite = Engine::open(true);
    let result = lite.rpc(
        "thread/resume",
        json!({"threadId":id,"excludeTurns":true,"sandbox":"read-only","approvalPolicy":"never"}),
    );
    assert_eq!(result["thread"]["id"], id);
    let latest = lite.rpc(
        "thread/turns/list",
        json!({"threadId":id,"limit":6,"sortDirection":"desc","itemsView":"full"}),
    );
    assert_eq!(latest["data"][0]["id"], a);
    println!("Lite resumed the same thread.");
    let b = lite.turn(id, "Without using any tools, reply only TEST_B.");
    println!("Lite completed turn B.");
    drop(lite);
    let mut last = Engine::open(false);
    let result = last.rpc("thread/resume", json!({"threadId":id,"excludeTurns":true}));
    assert_eq!(result["thread"]["id"], id);
    let latest = last.rpc(
        "thread/turns/list",
        json!({"threadId":id,"limit":6,"sortDirection":"desc","itemsView":"full"}),
    );
    let turns = latest["data"].as_array().unwrap();
    assert_eq!(turns.len(), 2);
    assert_eq!(turns[0]["id"], b);
    assert_eq!(turns[1]["id"], a);
    println!("Verified two unique turns in the original order, same thread.");
    // This is the disposable conversation created above. Do not leave it in
    // the user's sidebar after a successful round-trip.
    drop(last);
    let mut cleanup = Engine::open(true);
    cleanup.rpc("thread/archive", json!({"threadId":id}));
    println!("Archived compatibility test conversation.");
}

#[test]
#[ignore = "reads one explicit test thread via loopback only, without starting a turn"]
fn watch_existing_thread() {
    use std::io::Read;
    use std::net::TcpStream;
    let id =
        env::var("CODEX_LITE_WATCH_TEST").expect("set the ID of a dedicated test conversation");
    let mut engine = Engine::open(true);
    let record = engine.rpc("thread/read", json!({"threadId":id, "includeTurns":false}));
    assert_eq!(record["thread"]["id"], id);
    let cwd = record["thread"]["cwd"].as_str().unwrap();
    assert!(
        std::path::Path::new(cwd).is_dir(),
        "The test workspace must still exist"
    );
    let enabled = shared::control(json!({"lite":"mobile","host":"pc.example.ts.net",
        "user":"alice","ip":"100.64.0.1","cwd":cwd,"watch":id}))
    .unwrap();
    let port = enabled["port"].as_u64().expect("open loopback") as u16;
    let key = enabled["key"].as_str().unwrap();
    let query = |data: Value| {
        let mut socket = TcpStream::connect(("127.0.0.1", port)).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(12)))
            .unwrap();
        let data = data.to_string();
        write!(socket,"POST /action HTTP/1.1\r\nHost: pc.example.ts.net\r\nTailscale-User-Login: alice\r\nX-Forwarded-For: 100.64.0.1\r\nOrigin: https://pc.example.ts.net\r\nAuthorization: Bearer {key}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{data}",data.len()).unwrap();
        let mut response = String::new();
        socket.read_to_string(&mut response).unwrap();
        assert!(response.starts_with("HTTP/1.1 200") && !response.contains(key));
        serde_json::from_str::<Value>(response.split_once("\r\n\r\n").unwrap().1).unwrap()
    };
    let state = query(json!({"action":"status"}));
    assert_eq!(state["watchOnly"], true);
    assert_eq!(state["thread"], id);
    let messages = state["messages"].as_array().unwrap();
    assert!(!messages.is_empty() && messages.len() <= 6);
    let refused = query(json!({"action":"answer","serial":state["serial"]}));
    assert_eq!(refused["error"], "この会話は閲覧専用です");
    let _ = shared::control(json!({"lite":"mobile-off"})).unwrap();
    assert_eq!(
        shared::control(json!({"lite":"status"})).unwrap()["mobile"],
        false
    );
    println!(
        "Verified read-only loopback watch, {} turns, then revoked access.",
        messages.len()
    );
}
