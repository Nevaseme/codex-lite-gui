//! An opt-in projection for one phone, one Windows-approved folder, one selected read-only thread or a new chat.
//! No public listener, no arbitrary JSON-RPC, no raw access to the thread database.
use crate::{relay::Shared, shared};
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::IpAddr,
    path::Path,
    thread,
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use tiny_http::{Header, Request, Response, Server};
use uds_windows::UnixStream;

pub struct Access {
    key: String,
    until: Instant,
}
struct Site {
    host: String,
    user: String,
    ip: IpAddr,
    cwd: String,
    key: String,
    thread: Option<String>,
    watch_only: bool,
    turn: Option<String>,
    serial: u64,
}

pub fn enable(h: &Shared, v: &Value) -> Value {
    let field = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
    let (host, user, cwd) = (field("host"), field("user"), field("cwd"));
    let Ok(ip) = field("ip").parse::<IpAddr>() else {
        return json!({"error":"phone IP"});
    };
    if !host.ends_with(".ts.net")
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        || user.is_empty()
        || !Path::new(&cwd).is_absolute()
        || !Path::new(&cwd).is_dir()
    {
        return json!({"error":"Check host, user and folder"});
    }
    // A pre-existing chat is selected on the PC, never by a web request.
    // Validate against the engine, not a path provided by the phone.
    let watch = if let Some(selected) = v.get("watch") {
        let Some(id) = selected.as_str().filter(|id| valid_thread_id(id)) else {
            return json!({"error":"Invalid thread id"});
        };
        let result = Rpc::open().and_then(|mut rpc| {
            rpc.call("thread/read", json!({"threadId":id,"includeTurns":false}))
        });
        if !result.is_ok_and(|r| matches_folder(&r["thread"], id, &cwd)) {
            return json!({"error":"Thread and workspace do not match"});
        }
        Some(id.to_owned())
    } else {
        None
    };
    let Ok(random) = getrandom::u64() else {
        return json!({"error":"RNG unavailable"});
    };
    let mut bytes = [0u8; 32];
    if getrandom::fill(&mut bytes).is_err() {
        return json!({"error":"RNG unavailable"});
    }
    let key: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let Ok(server) = Server::http("127.0.0.1:0") else {
        return json!({"error":"Cannot start loopback server"});
    };
    let port = server.server_addr().to_ip().unwrap().port();
    let mut site = Site {
        host,
        user,
        ip,
        cwd,
        key: key.clone(),
        watch_only: watch.is_some(),
        thread: watch,
        turn: None,
        serial: random % 10000000,
    };
    let hub = h.clone();
    h.lock().unwrap().mobile = Some(Access {
        key: key.clone(),
        until: Instant::now() + Duration::from_secs(3600),
    });
    thread::spawn(move || {
        loop {
            let req = server.recv_timeout(Duration::from_millis(500));
            {
                let mut state = hub.lock().unwrap();
                let Some(access) = &state.mobile else { break };
                if access.key != site.key {
                    break;
                }
                if Instant::now() >= access.until {
                    state.mobile = None;
                    break;
                }
            }
            match req {
                Ok(Some(r)) => site.handle(r, &hub),
                Ok(None) => {}
                Err(_) => break,
            }
        }
    });
    json!({"key":key,"port":port,"expiresIn":3600})
}
fn header(r: &Request, name: &'static str) -> String {
    r.headers()
        .iter()
        .find(|v| v.field.equiv(name))
        .map(|v| v.value.as_str().to_owned())
        .unwrap_or_default()
}
fn reply(r: Request, code: u16, text: String, kind: &str) {
    let mut res = Response::from_string(text).with_status_code(code);
    for (k, v) in [
        ("Content-Type", kind),
        ("Cache-Control", "no-store"),
        ("X-Content-Type-Options", "nosniff"),
        ("Referrer-Policy", "no-referrer"),
        (
            "Content-Security-Policy",
            "default-src 'none'; script-src 'self'; connect-src 'self'; style-src 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
        ),
    ] {
        res.add_header(Header::from_bytes(k, v).unwrap());
    }
    let _ = r.respond(res);
}
impl Site {
    fn authorized(&self, host: &str, user: &str, ip: &str) -> bool {
        host == self.host && user == self.user && ip.parse::<IpAddr>() == Ok(self.ip)
    }
    fn handle(&mut self, mut r: Request, h: &Shared) {
        if !self.authorized(
            &header(&r, "Host"),
            &header(&r, "Tailscale-User-Login"),
            &header(&r, "X-Forwarded-For"),
        ) {
            return reply(r, 403, "Denied".into(), "text/plain");
        }
        if r.method().as_str() == "GET" {
            match r.url() {
                "/" => {
                    return reply(
                        r,
                        200,
                        include_str!("phone.html").into(),
                        "text/html; charset=utf-8",
                    );
                }
                "/phone.js" => {
                    return reply(
                        r,
                        200,
                        include_str!("phone.js").into(),
                        "text/javascript; charset=utf-8",
                    );
                }
                _ => {}
            }
        }
        if r.method().as_str() != "POST"
            || r.url() != "/action"
            || header(&r, "Origin") != format!("https://{}", self.host)
            || !bool::from(
                header(&r, "Authorization")
                    .as_bytes()
                    .ct_eq(format!("Bearer {}", self.key).as_bytes()),
            )
        {
            return reply(r, 403, "Denied".into(), "text/plain");
        }
        let mut body = Vec::new();
        if r.as_reader().take(32769).read_to_end(&mut body).is_err() || body.len() > 32768 {
            return reply(r, 413, "Too large".into(), "text/plain");
        }
        let data: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        let result = self
            .action(&data, h)
            .unwrap_or_else(|e| json!({"error":e.to_string()}));
        reply(r, 200, result.to_string(), "application/json")
    }
    fn action(&mut self, v: &Value, h: &Shared) -> io::Result<Value> {
        let bad = |msg: &str| io::Error::other(msg.to_owned());
        let action = v["action"].as_str().unwrap_or("");
        if self.watch_only && action != "status" {
            return Err(bad("この会話は閲覧専用です"));
        }
        if action != "status" {
            if v["serial"] != self.serial {
                return Err(bad("画面を更新してください"));
            }
            self.serial += 1;
        }
        if action == "status" && self.thread.is_none() {
            return Ok(json!({"serial":self.serial,"cwd":self.cwd}));
        }
        let mut rpc = Rpc::open()?;
        if action == "send" && self.thread.is_none() {
            let result = rpc.call(
                "thread/start",
                json!({"cwd":self.cwd,"sandbox":"read-only","approvalPolicy":"on-request"}),
            )?;
            self.thread = Some(
                result["thread"]["id"]
                    .as_str()
                    .ok_or_else(|| bad("No thread"))?
                    .to_owned(),
            );
        }
        let Some(id) = self.thread.clone() else {
            return Ok(json!({"serial":self.serial,"cwd":self.cwd}));
        };
        let mut hub = h.lock().unwrap();
        let active = hub.active.get(&id).cloned();
        let mut pending = vec![];
        for req in hub
            .waiting
            .values()
            .filter(|r| r["params"]["threadId"] == id)
        {
            if !self.watch_only
                && req["method"] == "item/commandExecution/requestApproval"
                && req["params"]["command"].is_string()
            {
                pending.push(json!({"id":req["id"],"params":req["params"]}));
            } else {
                pending.push(json!({"pc":true}))
            }
        }
        if action == "answer" {
            if v.get("id").is_none()
                || !pending.iter().any(|p| p.get("id") == v.get("id"))
                || !v["accept"].is_boolean()
            {
                return Err(bad("承認は無効です"));
            }
            let decision = if v["accept"] == true {
                "accept"
            } else {
                "decline"
            };
            // The same mutex arbitrates replies from the desktop and phone.
            if !hub.answer(json!({"id":v["id"],"result":{"decision":decision}})) {
                return Err(bad("回答を送信できません。状態を更新してください。"));
            }
            pending.retain(|req| req["id"] != v["id"]);
        }
        drop(hub);
        match action {
            "send" if active.is_none() && self.turn.is_none() => {
                let text = v["text"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .ok_or_else(|| bad("空の指示"))?;
                let res = rpc.call(
                    "turn/start",
                    json!({"threadId":id,"input":[{"type":"text","text":text}]}),
                )?;
                self.turn = res["turn"]["id"].as_str().map(str::to_owned);
            }
            "stop" if active.is_some() && active == self.turn && v["turn"] == json!(active) => {
                rpc.call("turn/interrupt", json!({"threadId":id,"turnId":active}))?;
            }
            "answer" | "status" => {}
            _ => return Err(bad("操作できません。状態を再確認してください")),
        }
        // Poll only the newest turns, never the entire rollout on each refresh.
        let r = rpc.call(
            "thread/turns/list",
            json!({"threadId":id,"sortDirection":"desc","limit":6,"itemsView":"full"}),
        )?;
        let mut messages = vec![];
        for turn in r["data"].as_array().into_iter().flatten().take(6) {
            if self.turn.is_some()
                && turn["id"] == json!(self.turn)
                && matches!(
                    turn["status"].as_str(),
                    Some("completed" | "interrupted" | "failed")
                )
            {
                self.turn = None;
            }
            let mut texts = vec![];
            for item in turn["items"].as_array().into_iter().flatten() {
                match item["type"].as_str() {
                    Some("agentMessage") => texts.push(json!({"role":"Codex","text":item["text"]})),
                    Some("userMessage") => {
                        texts.push(json!({"role":"あなた","text":item["content"][0]["text"]}))
                    }
                    _ => {}
                }
            }
            messages.push(texts);
        }
        if self.watch_only {
            self.turn = r["data"][0]
                .get("id")
                .and_then(Value::as_str)
                .filter(|_| r["data"][0]["status"] == "inProgress")
                .map(str::to_string);
        }
        // An interrupt or completion can arrive while the history call runs.
        if let Some(latest) = h.lock().unwrap().active.get(&id) {
            self.turn = Some(latest.clone())
        }
        messages.reverse();
        Ok(
            json!({"cwd":self.cwd,"serial":self.serial,"watchOnly":self.watch_only,"thread":id,"messages":messages,"pending":pending,"turn":self.turn}),
        )
    }
}

pub(crate) fn valid_thread_id(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

fn matches_folder(thread: &Value, id: &str, cwd: &str) -> bool {
    if thread["id"] != id {
        return false;
    }
    let Some(dir) = thread["cwd"]
        .as_str()
        .map(Path::new)
        .filter(|dir| dir.is_absolute())
    else {
        return false;
    };
    matches!((dir.canonicalize(), Path::new(cwd).canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// Deliberately omit device names, installation identifiers and pairing secrets.
pub fn remote_status() -> io::Result<Value> {
    let mut rpc = Rpc::open()?;
    let reply = rpc.call("remoteControl/status/read", json!({}))?;
    let status = reply["status"]
        .as_str()
        .filter(|s| matches!(*s, "disabled" | "connecting" | "connected" | "errored"))
        .ok_or_else(|| io::Error::other("Unexpected remote-control status"))?;
    Ok(json!({"remoteControl":status,"environmentAvailable":reply["environmentId"].is_string()}))
}

pub(crate) struct Rpc {
    conn: BufReader<UnixStream>,
    next: u64,
}
impl Rpc {
    pub(crate) fn open() -> io::Result<Self> {
        Self::connect(&shared::socket()?, Duration::from_secs(10))
    }
    pub(crate) fn connect(path: &Path, timeout: Duration) -> io::Result<Self> {
        let s = UnixStream::connect(path)?;
        s.set_read_timeout(Some(timeout))?;
        s.set_write_timeout(Some(timeout))?;
        let mut rpc = Self {
            conn: BufReader::new(s),
            next: 0,
        };
        rpc.call("initialize", json!({}))?;
        writeln!(rpc.conn.get_mut(), "{}", json!({"method":"initialized"}))?;
        Ok(rpc)
    }
    pub(crate) fn call(&mut self, method: &str, params: Value) -> io::Result<Value> {
        self.next += 1;
        writeln!(
            self.conn.get_mut(),
            "{}",
            json!({"id":self.next,"method":method,"params":params})
        )?;
        loop {
            let mut line = String::new();
            self.conn.read_line(&mut line)?;
            let mut v: Value = serde_json::from_str(&line)?;
            if v.get("method").is_some() || v["id"] != self.next {
                continue;
            }
            return v.get_mut("result").map(Value::take).ok_or_else(|| {
                io::Error::other(
                    v["error"]["message"]
                        .as_str()
                        .unwrap_or("RPC failed")
                        .to_owned(),
                )
            });
        }
    }
}
#[test]
fn loopback_view_requires_the_device_and_a_live_key() {
    use crate::relay::Hub;
    use std::net::TcpStream;
    use std::sync::{Arc, Mutex, mpsc};
    let (tx, _rx) = mpsc::sync_channel(8);
    let hub = Arc::new(Mutex::new(Hub::new(tx)));
    let enabled = enable(
        &hub,
        &json!({
            "host":"pc.example.ts.net","user":"alice","ip":"100.64.0.1",
            "cwd":std::env::current_dir().unwrap()
        }),
    );
    let port = enabled["port"].as_u64().unwrap() as u16;
    let key = enabled["key"].as_str().unwrap();
    let query = |ip: &str, origin: &str, key: &str| {
        let mut socket = TcpStream::connect(("127.0.0.1", port)).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let data = r#"{"action":"status"}"#;
        write!(socket,"POST /action HTTP/1.1\r\nHost: pc.example.ts.net\r\nTailscale-User-Login: alice\r\nX-Forwarded-For: {ip}\r\nOrigin: {origin}\r\nAuthorization: Bearer {key}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{data}",data.len()).unwrap();
        let mut response = String::new();
        socket.read_to_string(&mut response).unwrap();
        response
    };
    let origin = "https://pc.example.ts.net";
    let ip = "100.64.0.1";
    let yes = query(ip, origin, key);
    assert!(yes.starts_with("HTTP/1.1 200") && yes.contains("serial") && !yes.contains(key));
    for no in [
        query("100.64.0.2", origin, key),
        query(ip, "https://other.example.ts.net", key),
        query(ip, origin, "wrong"),
    ] {
        assert!(no.starts_with("HTTP/1.1 403"));
        assert!(!no.contains("cwd"));
    }
    hub.lock().unwrap().mobile = None;
    for _ in 0..30 {
        if TcpStream::connect(("127.0.0.1", port)).is_err() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("The stopped phone listener remained open");
}

#[test]
fn reject_other_devices() {
    let site = Site {
        host: "pc.example.ts.net".into(),
        ip: "100.64.0.1".parse().unwrap(),
        user: "alice".into(),
        cwd: String::new(),
        key: String::new(),
        serial: 1,
        watch_only: false,
        thread: None,
        turn: None,
    };
    assert!(site.authorized("pc.example.ts.net", "alice", "100.64.0.1"));
    assert!(!site.authorized("pc.example.ts.net", "alice", "100.64.0.2"));
    assert!(!site.authorized("pc.example.ts.net", "bob", "100.64.0.1"));
    assert!(!site.authorized("127.0.0.1", "alice", "100.64.0.1"));
}

#[test]
fn phone_watch_is_folder_bound_and_never_mutates() {
    use std::sync::{Arc, Mutex, mpsc};
    let (tx, rx) = mpsc::sync_channel(1);
    let hub = Arc::new(Mutex::new(crate::relay::Hub::new(tx)));
    let dir = std::env::current_dir().unwrap();
    let id = "12345678-1234-1234-1234-123456789abc";
    let thread = json!({"id":id, "cwd":dir});
    assert!(valid_thread_id(id));
    assert!(!valid_thread_id(".."));
    assert!(matches_folder(&thread, id, dir.to_str().unwrap()));
    assert!(!matches_folder(&thread, "other", dir.to_str().unwrap()));
    assert!(!matches_folder(
        &thread,
        id,
        dir.parent().unwrap().to_str().unwrap()
    ));
    let mut site = Site {
        host: String::new(),
        user: String::new(),
        ip: "127.0.0.1".parse().unwrap(),
        key: String::new(),
        cwd: dir.to_string_lossy().into_owned(),
        thread: Some(id.into()),
        turn: None,
        serial: 1,
        watch_only: true,
    };
    for action in ["send", "answer", "stop", "attach"] {
        assert!(
            site.action(&json!({"action":action,"serial":1,"accept":true}), &hub)
                .is_err()
        );
    }
    assert_eq!(site.serial, 1);
    assert!(rx.try_recv().is_err());
}
