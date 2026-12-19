//! Optional live check. Uses a new test thread and two very short real model turns.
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
        let result = self.rpc(
            "turn/start",
            json!({"threadId":id,"input":[{"type":"text","text":text}]}),
        );
        let turn = result["turn"]["id"].as_str().unwrap().to_owned();
        loop {
            let v = self.read();
            assert!(
                v.get("id").is_none(),
                "A human decision was requested; aborting the test"
            );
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
        turn
    }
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
}
