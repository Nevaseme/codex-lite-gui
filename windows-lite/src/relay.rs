//! One state machine owns the JSON-RPC id space and pending human decisions.
//! A reattached client gets a fresh snapshot, never a replay of an old turn/start.
use crate::mobile::Access;
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, mpsc::SyncSender},
};
pub type Shared = Arc<Mutex<Hub>>;
// Bound both the number and the combined size of queued frames per connection.
// One exceptional reply (e.g. a 34 MB plug-in catalog) may be in transit
// alongside the ordinary budget. A slow client never stalls other clients.
use std::sync::atomic::{AtomicUsize, Ordering};
const QUEUE_BYTES: usize = 8 * 1024 * 1024;
type Out = SyncSender<Packet>;
pub struct Packet {
    data: Arc<String>,
    queued: Arc<AtomicUsize>,
}
impl std::ops::Deref for Packet {
    type Target = str;
    fn deref(&self) -> &str {
        self.data.as_str()
    }
}
impl Drop for Packet {
    fn drop(&mut self) {
        self.queued.fetch_sub(self.data.len(), Ordering::Relaxed);
    }
}

#[derive(Deserialize)]
struct Envelope<'a> {
    #[serde(borrow)]
    method: Option<&'a str>,
    #[serde(borrow)]
    id: Option<&'a RawValue>,
    #[serde(borrow)]
    result: Option<&'a RawValue>,
}

// Lifecycle events can include every item and tool result of a long turn.
// Keep only routing metadata while forwarding the original frame to the viewers.
#[derive(Deserialize)]
struct TurnRef {
    id: String,
    #[serde(default)]
    status: Option<String>,
}
#[derive(Deserialize)]
struct TurnParams {
    #[serde(default, rename = "threadId")]
    thread: String,
    turn: TurnRef,
}
#[derive(Deserialize)]
struct TurnEvent {
    params: TurnParams,
}

struct Peer {
    tx: Out,
    queued: Arc<AtomicUsize>,
    oversized: Arc<AtomicUsize>,
    init: Value,
    live: bool,
}
impl Peer {
    fn queue(&self, data: Arc<String>) -> bool {
        let large = data.len() > QUEUE_BYTES;
        let budget = if large { &self.oversized } else { &self.queued };
        // Hub serializes producers. Packet::drop returns the reservation even
        // on a failed try_send, a disconnected receiver or an I/O failure.
        let used = budget.load(Ordering::Relaxed);
        if used != 0 && (large || used.saturating_add(data.len()) > QUEUE_BYTES) {
            eprintln!("client output queue full: {used} + {} bytes", data.len());
            return false;
        }
        if large && std::env::var_os("CODEX_LITE_TRACE_METHODS").is_some() {
            eprintln!("oversized response: {} bytes", data.len());
        }
        budget.fetch_add(data.len(), Ordering::Relaxed);
        self.tx
            .try_send(Packet {
                data,
                queued: budget.clone(),
            })
            .is_ok()
    }
}
struct Call {
    trace: Option<(Box<str>, std::time::Instant)>,
    peer: usize,
    id: Value,
    starting_thread: Option<String>,
    opening_tools: Option<Box<str>>,
}
pub struct Hub {
    pub(crate) tray: crate::tray::Presence,
    pub(crate) plugins: crate::plugins::Policy,
    pub(crate) tools: crate::chat_tools::Catalog,
    pub(crate) idle: crate::idle::Idle,
    input: SyncSender<Value>,
    peers: HashMap<usize, Peer>,
    calls: HashMap<u64, Call>,
    seq: u64,
    refreshed_skills: bool,
    warming: Option<(u64, usize, Value)>,
    init: Option<Value>,
    pub ending: bool,
    pub active: HashMap<String, String>,
    pub waiting: HashMap<String, Value>,
    pub mobile: Option<Access>,
}
fn frame(v: &Value) -> Arc<String> {
    Arc::new(format!("{v}\n"))
}
fn send(p: &Peer, v: &Value) -> bool {
    p.queue(frame(v))
}
impl Hub {
    pub fn new(input: SyncSender<Value>) -> Self {
        Self {
            tray: Default::default(),
            plugins: Default::default(),
            tools: Default::default(),
            idle: Default::default(),
            input,
            peers: HashMap::new(),
            calls: HashMap::new(),
            seq: 0,
            refreshed_skills: false,
            warming: None,
            init: None,
            ending: false,
            active: HashMap::new(),
            waiting: HashMap::new(),
            mobile: None,
        }
    }
    pub fn attach(&mut self, peer: usize, tx: Out, init: Value) {
        let p = Peer {
            tx,
            queued: Arc::default(),
            oversized: Arc::default(),
            init,
            live: false,
        };
        if let Some(reply) = &self.init {
            let mut r = reply.clone();
            r["id"] = p.init.clone();
            send(&p, &r);
        }
        self.peers.insert(peer, p);
    }
    pub fn disconnect(&mut self, id: usize) {
        self.tools.detach(id);
        self.peers.remove(&id);
        self.calls.retain(|_, call| {
            call.peer != id || call.starting_thread.is_some() || call.opening_tools.is_some()
        });
        if self.warming.as_ref().is_some_and(|(_, p, _)| *p == id) {
            self.warming = None;
            self.refreshed_skills = false;
        }
    }
    fn finish_warmup(&mut self, id: u64) -> bool {
        if !self.warming.as_ref().is_some_and(|(key, _, _)| *key == id) {
            return false;
        }
        let (_, peer, request) = self.warming.take().unwrap();
        if !self.request(peer, request) {
            self.disconnect(peer);
        }
        true
    }
    fn broadcast(&mut self, v: &Value) {
        if !self.peers.values().any(|p| p.live) {
            return;
        }
        let data = frame(v);
        self.peers.retain(|_, p| !p.live || p.queue(data.clone()));
    }
    fn track_turn(&mut self, started: bool, thread: &str, turn: Option<&str>) {
        if started {
            self.idle.started(thread);
            if let Some(turn) = turn {
                for call in self.calls.values_mut() {
                    if call.starting_thread.as_deref() == Some(thread) {
                        call.starting_thread = None;
                    }
                }
                self.active.insert(thread.into(), turn.into());
            }
        } else if let Some(id) = turn {
            self.waiting.retain(|_, req| {
                req["params"]["threadId"] != thread || req["params"]["turnId"] != id
            });
            if self.active.get(thread).map(String::as_str) == Some(id) {
                self.active.remove(thread);
                self.tools.finish(thread, false);
                self.idle.completed(thread);
            }
        }
    }
    pub fn line(&mut self, line: impl Into<String>) {
        let mut line = line.into();
        // Avoid materializing a second tree of strings for large history, skills
        // and tool inventories. Forward the original JSON, rewriting only its ID.
        if let Ok(envelope) = serde_json::from_str::<Envelope>(&line) {
            if envelope.method.is_none()
                && let (Some(id_token), Some(raw)) = (envelope.id, envelope.result)
                && let Ok(id) = id_token.get().parse::<u64>()
                && id != 0
            {
                if self.finish_warmup(id) {
                    return;
                }
                if let Some(call) = self.calls.remove(&id) {
                    if let Some((method, start)) = call.trace {
                        eprintln!("response {method} {} bytes {} us", line.len(), start.elapsed().as_micros());
                    }
                    // A window can disappear after the reply but before turn/started.
                    // Never allow an idle quit during this gap, even with no UI.
                    if let Some(thread) = call.starting_thread
                        && let Ok(result) = serde_json::from_str::<TurnParams>(raw.get())
                        && result.turn.status.as_deref() == Some("inProgress")
                    {
                        self.active.entry(thread).or_insert(result.turn.id);
                    }
                    let Some(peer) = self.peers.get(&call.peer) else {
                        return;
                    };
                    // The borrowed RawValue points into this exact String. Replace
                    // the outer ID only, keeping the large result buffer in place.
                    let token = id_token.get();
                    let start = token.as_ptr() as usize - line.as_ptr() as usize;
                    let span = start..start + token.len();
                    let new_id = call.id.to_string();
                    line.reserve_exact((new_id.len() + 1).saturating_sub(span.len()));
                    line.replace_range(span, &new_id);
                    line.push('\n');
                    if !peer.queue(Arc::new(line)) {
                        self.peers.remove(&call.peer);
                    }
                }
                return;
            }
            if envelope.id.is_none()
                && !matches!(
                    envelope.method,
                    Some("serverRequest/resolved" | "thread/closed")
                )
            {
                if let Some(method @ ("turn/started" | "turn/completed")) = envelope.method {
                    match serde_json::from_str::<TurnEvent>(&line) {
                        Ok(event) => self.track_turn(
                            method == "turn/started",
                            &event.params.thread,
                            Some(&event.params.turn.id),
                        ),
                        Err(_) => {
                            // Preserve the tolerant handling of unfamiliar protocol variants.
                            if let Ok(v) = serde_json::from_str(&line) {
                                self.incoming(v);
                            }
                            return;
                        }
                    }
                }
                if self.peers.values().any(|p| p.live) {
                    line.push('\n');
                    let data = Arc::new(line);
                    self.peers.retain(|_, p| !p.live || p.queue(data.clone()));
                }
                return;
            }
        }
        if let Ok(v) = serde_json::from_str(&line) {
            self.incoming(v)
        }
    }
    pub fn deliver(&self, id: usize, v: &Value) -> bool {
        self.peers.get(&id).is_some_and(|p| p.live && send(p, v))
    }
    fn safe_to_release(&self, limit: usize) -> bool {
        // Only an identified, unrelated turn may continue during the check.
        // Pending tools, approvals, in-flight RPCs and remote viewers still
        // block every release. Shutdown retains the stricter busy() check.
        !self.ending
            && !self.tools.busy()
            && self.waiting.is_empty()
            && self.active.keys().all(|id| crate::mobile::valid_thread_id(id))
            && self.mobile.is_none()
            && self.peers.len() <= limit
            && self.calls.is_empty()
    }
    pub fn manual_release(&mut self, peer: usize, v: &Value) -> Option<crate::idle::Check> {
        if self.safe_to_release(1)
            && let Some(id) = v["params"]["threadId"].as_str()
            && !self.active.contains_key(id)
            && let Some(c) = self
                .idle
                .begin(id.to_owned(), Some((peer, v["id"].clone())))
        {
            return Some(c);
        }
        self.deliver(peer, &json!({"id":v["id"],"result":{"released":false}}));
        None
    }
    pub fn due_release(&mut self) -> Option<crate::idle::Check> {
        if !self.safe_to_release(1) {
            return None;
        }
        self.idle.due_unless(|id| self.active.contains_key(id))
    }
    pub fn finish_release(&mut self, c: crate::idle::Check, ok: bool) {
        let released = self.idle.finish(&c, ok);
        if released {
            self.broadcast(&json!({"method":"lite/threadReleased","params":{"threadId":c.thread}}));
        }
        if let Some((peer, id)) = c.manual {
            self.deliver(peer, &json!({"id":id,"result":{"released":released}}));
        }
    }
    pub fn busy(&self) -> bool {
        self.tools.busy()
            || !self.waiting.is_empty()
            || !self.active.is_empty()
            || self.calls.values().any(|c| c.starting_thread.is_some())
    }
    pub fn may_sleep(&self,clients:usize)->bool{
        !self.busy() && self.safe_to_release(clients) && self.peers.len()==clients
            && self.warming.is_none() && self.idle.drained()
    }
    pub fn control(&mut self, action: &str, arg: &Value) -> Value {
        match action {
            "quit" if !self.busy() || arg["force"] == true => {
                self.ending = true;
                self.idle.wake();
                json!({"ok":true})
            }
            "status" | "quit" => {
                json!({"pid":std::process::id(),"busy":self.busy(),"ready":self.init.as_ref().is_some_and(|r|r.get("result").is_some()),"clients":self.peers.len(),"running":self.active.len(),"pending":self.waiting.len(),"mobile":self.mobile.is_some(),"tray":self.tray.visible(),"ok":action=="status"})
            }
            _ => json!({"ok":false}),
        }
    }
    pub fn answer(&mut self, v: Value) -> bool {
        let key = v["id"].to_string();
        if !self.waiting.contains_key(&key) {
            return false;
        }
        if self.input.try_send(v).is_err() {
            return false;
        }
        self.waiting.remove(&key);
        true
    }
    pub fn request(&mut self, peer: usize, mut v: Value) -> bool {
        if self.ending {
            return false;
        }
        let Some(p) = self.peers.get_mut(&peer) else {
            return false;
        };
        if v["method"] == "initialized" {
            if p.live || self.init.is_none() {
                return false;
            }
            p.live = true;
            for req in self.waiting.values() {
                if !send(p, req) {
                    return false;
                }
            }
            return true;
        }
        if !p.live {
            return false;
        }
        if v.get("method").is_none() && self.tools.answer(peer, &mut v) {
            return true;
        }
        if v["method"] == "lite/draftActivity" {
            if let Some(id) = v["params"]["threadId"].as_str()
                && !self.active.contains_key(id)
            {
                self.idle.editing(id);
            }
            return true;
        }
        if matches!(v["method"].as_str(), Some("thread/start" | "thread/resume"))
            && v["params"].is_object()
        {
            self.plugins.prepare(&mut v["params"]);
        }
        let mut opening_tools = None;
        if v["method"] == "thread/resume" && v["params"].get("liteToolCatalog").is_some() {
            let new = v["params"]["threadId"]
                .as_str()
                .is_some_and(|id| !self.tools.contains(id));
            if self.tools.configure(peer, &mut v["params"]).is_err() {
                return self.deliver(peer,&json!({"id":v["id"],"error":{"code":-32603,"message":"Cannot initialize local tools"}}));
            }
            if new
                && let Some(id) = v["params"]["threadId"].as_str()
                && self.tools.contains(id)
            {
                opening_tools = Some(Box::from(id));
            }
        }
        if v["method"] == "lite/checkedUnsubscribe" {
            let Some(tid) = v["params"]["threadId"].as_str() else {
                return false;
            };
            let ticket = v["params"]["ticket"].as_u64().unwrap_or_default();
            if !self.safe_to_release(2)
                || self.active.contains_key(tid)
                || !self.idle.current(tid, ticket)
            {
                return self.deliver(peer, &json!({"id":v["id"],"result":{"status":"skipped"}}));
            }
            v["method"] = json!("thread/unsubscribe");
            v["params"].as_object_mut().unwrap().remove("ticket");
        } else if let (Some(method), Some(tid)) =
            (v["method"].as_str(), v["params"]["threadId"].as_str())
        {
            self.idle.observe(method, tid);
        }
        // The CLI may initially list only built-in skills. Resolve installed
        // plug-ins before the first refresh, once per backend, including cold starts.
        if v["method"] == "skills/list" && !self.refreshed_skills && v["params"].is_object() {
            v["params"]["forceReload"] = Value::Bool(true);
            self.refreshed_skills = true;
            if self.warming.is_none() && v["params"]["cwds"].is_array() {
                self.seq += 1;
                let prime = json!({"id":self.seq,"method":"plugin/installed",
                    "params":{"cwds":v["params"]["cwds"]}});
                if self.input.try_send(prime).is_ok() {
                    self.warming = Some((self.seq, peer, v));
                    return true;
                }
            }
        }
        if v.get("method").is_none() {
            let key = v["id"].to_string();
            if !self.waiting.contains_key(&key) {
                return true;
            }
            return self.answer(v);
        }
        if v.get("id").is_some() {
            self.seq += 1;
            let id = std::mem::replace(&mut v["id"], json!(self.seq));
            let starting_thread = (v["method"] == "turn/start").then(|| {
                v["params"]["threadId"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            });
            self.calls.insert(
                self.seq,
                Call {
                    trace: trace_call(&v),
                    peer,
                    id,
                    starting_thread,
                    opening_tools,
                },
            );
        }
        let ticket = v["id"].as_u64();
        if self.input.try_send(v).is_err() {
            if let Some(id) = ticket
                && let Some(c) = self.calls.remove(&id)
                && let Some(tid) = c.opening_tools
            {
                self.tools.finish(&tid, true);
            }
            return false;
        }
        true
    }
    pub fn incoming(&mut self, mut v: Value) {
        if v.get("method").is_none() {
            if let Some(id) = v["id"].as_u64() {
                if id == 0 {
                    if v.get("result").is_some() {
                        let _ = self.input.try_send(json!({"method":"initialized"}));
                    }
                    self.init = Some(v.clone());
                    self.peers.retain(|_, p| {
                        v["id"] = p.init.clone();
                        send(p, &v)
                    });
                } else if self.finish_warmup(id) {
                    // Older servers may reject plugin/installed. Still list skills.
                } else if let Some(call) = self.calls.remove(&id) {
                    // A rejected turn/start has no turn/completed notification.
                    // Restore only a previously idle local subscription. If
                    // another send is in flight, its response owns the outcome.
                    if v.get("error").is_some()
                        && let Some(tid) = call.starting_thread.as_deref()
                        && !self.active.contains_key(tid)
                        && !self.calls.values().any(|other| other.starting_thread.as_deref() == Some(tid))
                    {
                        self.idle.rejected(tid);
                    }
                    // Failed handoff (e.g. another writer) has no thread/closed event.
                    if v.get("error").is_some()
                        && let Some(tid) = call.opening_tools
                    {
                        self.tools.finish(&tid, true);
                    }
                    let Some(p) = self.peers.get(&call.peer) else {
                        return;
                    };
                    v["id"] = call.id;
                    if !send(p, &v) {
                        self.peers.remove(&call.peer);
                    }
                }
            }
            return;
        }
        let params = &v["params"];
        let thread = params["threadId"].as_str().unwrap_or("");
        if v.get("id").is_some() {
            self.waiting.insert(v["id"].to_string(), v.clone());
        } else {
            match v["method"].as_str().unwrap_or_default() {
                "turn/started" | "turn/completed" => {
                    self.track_turn(
                        v["method"] == "turn/started",
                        thread,
                        params["turn"]["id"].as_str(),
                    );
                }
                "serverRequest/resolved" => {
                    self.waiting.remove(&params["requestId"].to_string());
                }
                "thread/closed" => {
                    self.idle.closed(thread);
                    self.tools.finish(thread, true);
                    self.active.remove(thread);
                    self.waiting
                        .retain(|_, req| req["params"]["threadId"] != thread);
                    self.calls
                        .retain(|_, call| call.starting_thread.as_deref() != Some(thread));
                }
                _ => {}
            }
        }
        self.broadcast(&v);
    }
}

fn trace_call(packet: &Value) -> Option<(Box<str>, std::time::Instant)> {
    static TRACE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*TRACE.get_or_init(|| std::env::var_os("CODEX_LITE_TRACE_METHODS").is_some()) {
        return None;
    }
    Some((packet["method"].as_str()?.into(), std::time::Instant::now()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{Receiver, sync_channel};
    fn client(h: &mut Hub, n: usize) -> Receiver<Packet> {
        let (tx, rx) = sync_channel(10);
        h.attach(n, tx, json!(7));
        assert!(h.request(n, json!({"method":"initialized"})));
        rx.recv().unwrap();
        rx
    }
    fn server() -> (Hub, Receiver<Value>) {
        let (tx, rx) = sync_channel(10);
        let mut h = Hub::new(tx);
        h.incoming(json!({"id":0,"result":{}}));
        rx.recv().unwrap();
        (h, rx)
    }
    #[test]
    fn sleeping_needs_a_single_owner_and_no_active_work() {
        let (mut h, _rx) = server();
        let _owner = client(&mut h, 1);
        assert!(h.may_sleep(1));
        let _other = client(&mut h, 2);
        assert!(!h.may_sleep(1));
        h.disconnect(2);
        h.waiting.insert("a".into(), json!({}));
        assert!(!h.may_sleep(1));
        h.waiting.clear();
        h.active.insert("task".into(),"turn".into());
        assert!(!h.may_sleep(1));
        h.active.clear();
        h.idle.observe("thread/realtime/start","01234567-1234-4321-9876-0123456789ab");
        assert!(!h.may_sleep(1));
    }
    #[test]
    fn firebase_scope_is_only_the_requested_start_or_resume() {
        let (mut h, upstream) = server();
        let _owner = client(&mut h, 1);
        let config = json!({"command":"test","enabled":true});
        for method in ["thread/start", "thread/resume"] {
            for (available, requested) in [(false,true), (true,true), (true,false)] {
                h.plugins.firebase = available.then(|| config.clone());
                let mut params = json!({"config":{"mcp_servers.codex_lite":{"enabled":true}}});
                if requested { params["liteFirebase"] = json!(true); }
                assert!(h.request(1, json!({"id":1,"method":method,"params":params})));
                let req = upstream.recv().unwrap();
                assert!(req["params"].get("liteFirebase").is_none());
                assert_eq!(req["params"]["config"]["mcp_servers.codex_lite"]["enabled"], true);
                assert_eq!(req["params"]["config"]["mcp_servers.firebase"],
                    if available && requested { config.clone() } else { Value::Null });
            }
        }
    }
    #[test]
    fn draft_never_reaches_cli_and_defers_unsubscribe() {
        let (mut h, upstream) = server();
        let _peer = client(&mut h, 1);
        let tid = "aaaaaaaa-0000-0000-0000-000000000000";
        let c = h.idle.begin(tid.to_string(), None).unwrap();
        assert!(h.request(1, json!({"method":"lite/draftActivity","params":{"threadId":tid}})));
        assert!(upstream.try_recv().is_err());
        assert!(!h.idle.current(tid,c.ticket));
        assert!(!h.idle.finish(&c,true));
    }
    #[test]
    fn resuming_with_compat_tools_uses_one_owner_and_no_history_rewrite() {
        let (mut h, upstream) = server();
        let owner = client(&mut h, 1);
        let other = client(&mut h, 2);
        let tid = "aaaaaaaa-0000-0000-0000-000000000000";
        let tools = json!([{"name":"in_app_browser","tools":[{"name":"inspect","description":"inspect","inputSchema":{"type":"object"}}]}]);
        assert!(h.request(1,json!({"id":1,"method":"thread/resume","params":{"threadId":tid,"liteToolCatalog":tools}})));
        let request = upstream.recv().unwrap();
        let auth =
            request["params"]["config"]["mcp_servers.codex_lite"]["env"]["LITE_CHAT_KEY"].clone();
        assert_eq!(auth.as_str().map(str::len), Some(64));
        assert!(request["params"].get("liteToolCatalog").is_none());
        assert!(request["params"].get("history").is_none());
        assert!(request["params"].get("dynamicTools").is_none());
        let call = json!({"lite":"invoke","thread":tid,"key":auth,"name":"browser_inspect","arguments":{}});
        let shared = Arc::new(Mutex::new(h));
        assert_eq!(crate::chat_tools::call(&shared, &call)["isError"], true);
        shared
            .lock()
            .unwrap()
            .active
            .insert(tid.into(), "t1".into());
        let mut wrong = call.clone();
        wrong["key"] = json!("wrong");
        assert_eq!(crate::chat_tools::call(&shared, &wrong)["isError"], true);
        let handle = shared.clone();
        let task = std::thread::spawn(move || crate::chat_tools::call(&handle, &call));
        let p = owner
            .recv_timeout(std::time::Duration::from_secs(3))
            .unwrap();
        let req: Value = serde_json::from_str(&p).unwrap();
        assert_eq!(req["params"]["threadId"], tid);
        assert_eq!(req["params"]["turnId"], "t1");
        assert_eq!(req["params"]["tool"], "inspect");
        assert!(other.try_recv().is_err());
        let reply = json!({"id":req["id"],"result":{"success":true,"contentItems":[{"type":"inputText","text":"test"}]}});
        let mut h = shared.lock().unwrap();
        h.request(2, reply.clone());
        assert!(h.tools.busy());
        h.request(1, reply);
        assert!(!h.tools.busy());
        drop(h);
        let got = task.join().unwrap();
        assert_eq!(got["content"][0]["text"], "test");
        assert_eq!(got["isError"], false);
        assert!(upstream.try_recv().is_err());
    }
    #[test]
    fn failed_resume_forgets_provisional_tool_route() {
        let (mut h, upstream) = server();
        let _owner = client(&mut h, 1);
        let tid = "aaaaaaaa-0000-0000-0000-000000000002";
        let tools = json!([{"name":"read_thread_terminal","description":"read","inputSchema":{"type":"object"}}]);
        assert!(h.request(1,json!({"id":1,"method":"thread/resume","params":{"threadId":tid,"liteToolCatalog":tools}})));
        let msg = upstream.recv().unwrap();
        assert!(h.tools.contains(tid));
        h.disconnect(1);
        h.line(json!({"id":msg["id"],"error":{"code":-32600,"message":"busy"}}).to_string());
        assert!(!h.tools.contains(tid));
        assert!(h.calls.is_empty());
    }
    #[test]
    fn long_turn_does_not_pin_another_idle_conversation() {
        let a = "00000000-0000-0000-0000-000000000001";
        let b = "00000000-0000-0000-0000-000000000002";
        let (mut h, upstream) = server();
        let _owner = client(&mut h, 1);
        h.track_turn(true, a, Some("working"));
        h.idle.expire_for_test(b);
        let check = h.due_release().expect("unrelated turn pinned idle thread");
        assert_eq!(check.thread, b);
        assert!(!h.control("quit", &Value::Null)["ok"].as_bool().unwrap());
        let _checker = client(&mut h, 2);
        assert!(h.request(2, json!({"id":8,"method":"lite/checkedUnsubscribe",
            "params":{"threadId":b,"ticket":check.ticket}})));
        let req = upstream.try_recv().expect("only the idle thread should be released");
        assert_eq!(req["method"], "thread/unsubscribe");
        assert_eq!(req["params"], json!({"threadId":b}));
        assert_eq!(h.active.get(a).map(String::as_str), Some("working"));
        assert!(h.busy());
    }

    #[test]
    fn no_release_if_work_resumes_during_the_idle_check() {
        let a = "00000000-0000-0000-0000-000000000001";
        let b = "00000000-0000-0000-0000-000000000002";
        for event in ["start", "approval", "edit", "unidentified"] {
            let (mut h, upstream) = server();
            let _owner = client(&mut h, 1);
            h.idle.expire_for_test(b);
            let c = h.due_release().unwrap();
            let _check = client(&mut h, 2);
            h.track_turn(true, a, Some("working"));
            match event {
                "start" => h.track_turn(true, b, Some("new")),
                "approval" => h.incoming(json!({"id":99,"method":"item/tool/requestUserInput",
                    "params":{"threadId":a}})),
                "edit" => h.idle.editing(b),
                _ => h.track_turn(true, "", Some("unknown")),
            }
            assert!(h.request(2, json!({"id":8,"method":"lite/checkedUnsubscribe",
                "params":{"threadId":b,"ticket":c.ticket}})));
            assert!(upstream.try_recv().is_err(), "{event}");
        }
    }

    #[test]
    fn failed_submission_allows_reclaimed_prewarm_after_an_idle_period() {
        let b = "00000000-0000-0000-0000-000000000002";
        let (mut h, upstream) = server();
        let _owner = client(&mut h, 1);
        h.idle.editing(b);
        h.request(1, json!({"id":1,"method":"turn/start","params":{"threadId":b}}));
        let req = upstream.recv().unwrap();
        h.line(json!({"id":req["id"],"error":{"code":-32600,"message":"rejected"}}).to_string());
        assert!(h.idle.scheduled_for_test(b));
        assert!(!h.busy());
    }

    #[test]
    fn idle_release_skips_multiple_clients_and_pending_work() {
        let (mut h, upstream) = server();
        let r1 = client(&mut h, 1);
        let _r2 = client(&mut h, 2);
        let tid = "aaaaaaaa-0000-0000-0000-000000000001";
        let msg = json!({"id":1,"params":{"threadId":tid}});
        assert!(h.manual_release(1, &msg).is_none());
        r1.recv().unwrap();
        h.disconnect(2);
        h.waiting.insert("pending".into(), Value::Null);
        assert!(h.manual_release(1, &msg).is_none());
        r1.recv().unwrap();
        h.waiting.clear();
        let c = h.manual_release(1, &msg).unwrap();
        h.idle.started(tid);
        assert!(h.request(1,json!({"id":2,"method":"lite/checkedUnsubscribe","params":{"threadId":tid,"ticket":c.ticket}})));
        assert!(upstream.try_recv().is_err());
        let denied: Value = serde_json::from_str(&r1.recv().unwrap()).unwrap();
        assert_eq!(denied["result"]["status"], "skipped");
    }
    #[test]
    fn skills_are_refreshed_once_across_reattachments() {
        let (mut h, rx) = server();
        for p in 1..=2 {
            let _consumer = client(&mut h, p);
            h.request(
                p,
                json!({"id":1,"method":"skills/list","params":{"cwds":["C:/work"]}}),
            );
            if p == 1 {
                let warmup = rx.recv().unwrap();
                assert_eq!(warmup["method"], "plugin/installed");
                h.line(json!({"id":warmup["id"],"result":{}}).to_string());
            }
            let request = rx.recv().unwrap();
            assert_eq!(request["method"], "skills/list");
            assert_eq!(request["params"]["forceReload"] == true, p == 1);
            h.disconnect(p);
        }
    }
    #[test]
    fn unsupported_plugin_listing_still_loads_skills() {
        let (mut h, rx) = server();
        let _client = client(&mut h, 1);
        h.request(
            1,
            json!({"method":"skills/list","id":43,"params":{"cwds":["C:/work"]}}),
        );
        let prime = rx.recv().unwrap();
        h.line(json!({"id":prime["id"],"error":{"code":-32601}}).to_string());
        assert_eq!(rx.recv().unwrap()["method"], "skills/list");
        assert!(h.warming.is_none());
    }
    #[test]
    fn fast_path_retains_raw_payload_and_remaps_id() {
        let (mut h, rx) = server();
        let client = client(&mut h, 4);
        h.request(4, json!({"id":"gui-7","method":"thread/read"}));
        let id = rx.recv().unwrap()["id"].clone();
        let payload = r#"{"text":"日本語","number":9007199254740993}"#;
        h.line(format!("{{\"id\":{id},\"result\":{payload}}}"));
        let packet = client.recv().unwrap();
        assert!(packet.contains(payload));
        assert!(packet.contains("gui-7"));
        assert!(h.calls.is_empty());
    }
    #[test]
    fn queue_bytes_are_released() {
        let (tx, rx) = sync_channel(3);
        let p = Peer {
            tx,
            queued: Arc::default(),
            oversized: Arc::default(),
            init: json!(1),
            live: true,
        };
        assert!(p.queue(Arc::new("x".repeat(QUEUE_BYTES))));
        assert!(!p.queue(Arc::new("y".into())));
        drop(rx.recv().unwrap());
        assert!(p.queue(Arc::new("z".into())));
    }
    #[test]
    fn normal_responses_do_not_disconnect_a_client_during_a_large_catalog() {
        let (tx, rx) = sync_channel(4);
        let p = Peer {
            tx,
            queued: Arc::default(),
            oversized: Arc::default(),
            init: json!(1),
            live: true,
        };
        let large = Arc::new("x".repeat(QUEUE_BYTES + 1));
        assert!(p.queue(Arc::new("before".into())));
        assert!(p.queue(large.clone()));
        assert!(p.queue(Arc::new("after".into())));
        assert!(!p.queue(large.clone()));
        assert_eq!(&*rx.recv().unwrap(), "before");
        drop(rx.recv().unwrap());
        assert_eq!(&*rx.recv().unwrap(), "after");
        assert!(p.queue(large));
        drop(rx);
        assert_eq!(p.oversized.load(Ordering::Relaxed), 0);
        assert_eq!(p.queued.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn only_the_outer_id_changes_in_an_owned_result() {
        let (mut hub, rx) = server();
        let peer = client(&mut hub, 1);
        let id = "日本語のIDを含むテスト";
        hub.request(1, json!({"id":id,"method":"thread/read"}));
        let original = rx.recv().unwrap()["id"].clone();
        hub.line(format!(
            r#"{{"result":{{"id":{original}}},"id":{original}}}"#
        ));
        let packet = peer.recv().unwrap();
        let data: Value = serde_json::from_str(&packet).unwrap();
        assert_eq!(data["result"]["id"], original);
        assert_eq!(data["id"], id);
    }
    #[test]
    fn reconnect_and_single_decision() {
        let (mut h, rx) = server();
        let a = client(&mut h, 1);
        h.incoming(
            json!({"method":"item/tool/requestUserInput","id":43,"params":{"threadId":"t"}}),
        );
        assert!(a.recv().unwrap().contains("43"));
        h.disconnect(1);
        assert_eq!(h.control("quit", &Value::Null)["ok"], false);
        let b = client(&mut h, 2);
        let c = client(&mut h, 3);
        for x in [b, c] {
            assert!(x.recv().unwrap().contains("43"))
        }
        for p in [2, 3] {
            h.request(p, json!({"id":43,"result":{}}));
        }
        assert_eq!(rx.try_iter().count(), 1);
        assert!(!h.busy());
    }
    #[test]
    fn two_clients_share_request_numbers_safely() {
        let (mut h, rx) = server();
        let a = client(&mut h, 1);
        let b = client(&mut h, 2);
        for p in [1, 2] {
            h.request(p, json!({"id":1,"method":"thread/list"}));
        }
        let i = rx.recv().unwrap();
        let j = rx.recv().unwrap();
        assert_ne!(i["id"], j["id"]);
        h.incoming(json!({"id":j["id"],"result":"second"}));
        assert!(b.recv().unwrap().contains("second"));
        assert!(a.try_recv().is_err());
    }
    #[test]
    fn turn_events_share_one_frame_and_only_clear_the_matching_approval() {
        let (mut h, _upstream) = server();
        let owner = client(&mut h, 1);
        let other = client(&mut h, 2);
        h.line(r#"{"method":"turn/started","params":{"threadId":"a","turn":{"id":"run"}}}"#);
        owner.recv().unwrap();
        other.recv().unwrap();
        assert_eq!(h.active["a"], "run");
        for (key, tid) in [("keep", "b"), ("end", "a")] {
            h.waiting.insert(
                key.into(),
                json!({"params":{"threadId":tid,"turnId":"run"}}),
            );
        }
        let mut raw=r#"{"method":"turn/completed", "params":{"threadId":"a","turn":{"id":"run","items":[{"text":""#.to_owned();
        raw.push_str(&"x".repeat(1024 * 1024));
        raw.push_str(r#""}]}}}"#);
        raw.reserve(1);
        let ptr = raw.as_ptr();
        h.line(raw);
        let a = owner.recv().unwrap();
        let b = other.recv().unwrap();
        assert_eq!(ptr, a.as_ptr());
        assert_eq!(ptr, b.as_ptr());
        assert!(a.ends_with('\n'));
        assert!(!h.active.contains_key("a"));
        assert!(h.waiting.contains_key("keep"));
        assert!(!h.waiting.contains_key("end"));
    }

    #[test]
    #[ignore = "manual release benchmark, synthetic input only"]
    fn measure_large_turn_forwarding() {
        use std::time::Instant;
        let msg=json!({"method":"turn/completed","params":{"threadId":"a","turn":{"id":"run",
            "items":(0..2048).map(|_|json!({"type":"agentMessage","text":"x".repeat(1000)})).collect::<Vec<_>>()}}}).to_string();
        let (mut h, _upstream) = server();
        let rx = client(&mut h, 1);
        let mut samples = [Vec::new(), Vec::new()];
        for i in 0..42 {
            let line = msg.clone();
            let time = Instant::now();
            if i % 2 == 0 {
                h.incoming(serde_json::from_str(&line).unwrap());
            } else {
                h.line(line);
            }
            let frame = rx.recv().unwrap();
            let elapsed = time.elapsed().as_micros();
            assert_eq!(frame.len(), msg.len() + 1);
            if i >= 2 {
                samples[i % 2].push(elapsed);
            }
        }
        for (name, times) in ["materialized", "shared"].into_iter().zip(&mut samples) {
            times.sort_unstable();
            println!(
                "{name} {} bytes n={} median={} us",
                msg.len(),
                times.len(),
                (times[9] + times[10]) / 2
            );
        }
    }
    #[test]
    fn detached_turn_keeps_work_alive_in_both_event_orders() {
        for response_first in [false, true] {
            let (mut h, rx) = server();
            let _consumer = client(&mut h, 1);
            assert!(h.request(
                1,
                json!({"id":1,"method":"turn/start","params":{"threadId":"t"}})
            ));
            let id = rx.recv().unwrap()["id"].clone();
            h.disconnect(1);
            assert!(h.busy());
            let reply =
                json!({"id":id,"result":{"turn":{"id":"a","status":"inProgress"}}}).to_string();
            if response_first {
                h.line(&reply);
                assert_eq!(h.control("quit", &Value::Null)["ok"], false);
            }
            h.incoming(
                json!({"method":"turn/started","params":{"threadId":"t","turn":{"id":"a"}}}),
            );
            assert!(h.busy());
            h.incoming(
                json!({"method":"turn/completed","params":{"threadId":"t","turn":{"id":"a"}}}),
            );
            if !response_first {
                h.line(&reply);
            }
            assert!(!h.busy());
            assert!(rx.try_recv().is_err());
        }
    }
    #[test]
    fn pending_requests_follow_the_correct_thread_and_are_not_replayed_after_close() {
        let (mut h, rx) = server();
        for (id, method) in [
            "item/commandExecution/requestApproval",
            "item/tool/requestUserInput",
            "mcpServer/elicitation/request",
        ]
        .into_iter()
        .enumerate()
        {
            h.incoming(json!({"id":id,"method":method,"params":{"threadId":"t","turnId":"a"}}));
        }
        for n in 1..=10 {
            let ui = client(&mut h, n);
            assert_eq!(ui.try_iter().count(), 3);
            h.disconnect(n);
        }
        h.incoming(json!({"method":"thread/closed","params":{"threadId":"other"}}));
        assert!(h.busy());
        h.incoming(json!({"method":"thread/closed","params":{"threadId":"t"}}));
        assert!(!h.busy());
        assert!(client(&mut h, 11).try_recv().is_err());
        assert!(!h.answer(json!({"id":1,"result":{}})));
        assert!(rx.try_recv().is_err());
    }
    #[test]
    fn stale_completion_cannot_close_a_new_turn() {
        let (mut h, _) = server();
        h.incoming(json!({"method":"turn/started","params":{"threadId":"t","turn":{"id":"b"}}}));
        h.incoming(json!({"method":"turn/completed","params":{"threadId":"t","turn":{"id":"a"}}}));
        assert!(h.busy());
        assert!(!h.ending);
        h.incoming(json!({"method":"turn/completed","params":{"threadId":"t","turn":{"id":"b"}}}));
        assert_eq!(h.control("quit", &Value::Null)["ok"], true);
    }
}
