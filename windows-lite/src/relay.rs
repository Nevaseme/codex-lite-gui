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
// A single large history reply can pass an empty queue. Never block another client.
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

struct Peer {
    tx: Out,
    queued: Arc<AtomicUsize>,
    init: Value,
    live: bool,
}
impl Peer {
    fn queue(&self, data: Arc<String>) -> bool {
        let n = self.queued.load(Ordering::Relaxed);
        if n != 0 && n.saturating_add(data.len()) > QUEUE_BYTES {
            return false;
        }
        self.queued.fetch_add(data.len(), Ordering::Relaxed);
        self.tx
            .try_send(Packet {
                data,
                queued: self.queued.clone(),
            })
            .is_ok()
    }
}
struct Call {
    peer: usize,
    id: Value,
    starts: bool,
}
pub struct Hub {
    input: SyncSender<Value>,
    peers: HashMap<usize, Peer>,
    calls: HashMap<u64, Call>,
    seq: u64,
    refreshed_skills: bool,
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
            input,
            peers: HashMap::new(),
            calls: HashMap::new(),
            seq: 0,
            refreshed_skills: false,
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
        self.peers.remove(&id);
        self.calls.retain(|_, call| call.peer != id || call.starts);
    }
    fn broadcast(&mut self, v: &Value) {
        if !self.peers.values().any(|p| p.live) {
            return;
        }
        let data = frame(v);
        self.peers.retain(|_, p| !p.live || p.queue(data.clone()));
    }
    pub fn line(&mut self, line: &str) {
        // Avoid materializing a second tree of strings for large history, skills
        // and tool inventories. Forward the original JSON, rewriting only its ID.
        if let Ok(envelope) = serde_json::from_str::<Envelope>(line) {
            if envelope.method.is_none()
                && let (Some(id), Some(raw)) = (envelope.id, envelope.result)
                && let Ok(id) = id.get().parse::<u64>()
                && id != 0
            {
                if let Some(call) = self.calls.remove(&id)
                    && let Some(peer) = self.peers.get(&call.peer)
                {
                    let data =
                        Arc::new(format!("{{\"id\":{},\"result\":{}}}\n", call.id, raw.get()));
                    if !peer.queue(data) {
                        self.peers.remove(&call.peer);
                    }
                }
                return;
            }
            if envelope.id.is_none()
                && !matches!(
                    envelope.method,
                    Some(
                        "turn/started"
                            | "turn/completed"
                            | "serverRequest/resolved"
                            | "thread/closed"
                    )
                )
            {
                if self.peers.values().any(|p| p.live) {
                    let data = Arc::new(format!("{line}\n"));
                    self.peers.retain(|_, p| !p.live || p.queue(data.clone()));
                }
                return;
            }
        }
        if let Ok(v) = serde_json::from_str(line) {
            self.incoming(v)
        }
    }
    pub fn busy(&self) -> bool {
        !self.waiting.is_empty() || !self.active.is_empty() || self.calls.values().any(|c| c.starts)
    }
    pub fn control(&mut self, action: &str, arg: &Value) -> Value {
        match action {
            "quit" if !self.busy() || arg["force"] == true => {
                self.ending = true;
                json!({"ok":true})
            }
            "status" | "quit" => {
                json!({"pid":std::process::id(),"busy":self.busy(),"ready":self.init.as_ref().is_some_and(|r|r.get("result").is_some()),"clients":self.peers.len(),"running":self.active.len(),"pending":self.waiting.len(),"mobile":self.mobile.is_some(),"ok":action=="status"})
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
        // A warm desktop plug-in cache can still be incomplete during the first
        // app-server handshake. Refresh once, not for each newly opened window.
        if v["method"] == "skills/list" && !self.refreshed_skills && v["params"].is_object() {
            v["params"]["forceReload"] = Value::Bool(true);
            self.refreshed_skills = true;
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
            let starts = v["method"] == "turn/start";
            self.calls.insert(self.seq, Call { peer, id, starts });
        }
        let ticket = v["id"].as_u64();
        if self.input.try_send(v).is_err() {
            if let Some(id) = ticket {
                self.calls.remove(&id);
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
                } else if let Some(call) = self.calls.remove(&id)
                    && let Some(p) = self.peers.get(&call.peer)
                {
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
                "turn/started" => {
                    if let Some(turn) = params["turn"]["id"].as_str() {
                        self.active.insert(thread.into(), turn.into());
                    }
                }
                "turn/completed" => {
                    if self.active.get(thread).map(String::as_str) == params["turn"]["id"].as_str()
                    {
                        self.active.remove(thread);
                    }
                }
                "serverRequest/resolved" => {
                    self.waiting.remove(&params["requestId"].to_string());
                }
                "thread/closed" => {
                    self.active.remove(thread);
                }
                _ => {}
            }
        }
        self.broadcast(&v);
    }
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
    fn skills_are_refreshed_once_across_reattachments() {
        let (mut h, rx) = server();
        for p in 1..=2 {
            let _consumer = client(&mut h, p);
            h.request(
                p,
                json!({"id":1,"method":"skills/list","params":{"cwds":["C:/work"]}}),
            );
            let request = rx.recv().unwrap();
            assert_eq!(request["params"]["forceReload"] == true, p == 1);
            h.disconnect(p);
        }
    }
    #[test]
    fn fast_path_retains_raw_payload_and_remaps_id() {
        let (mut h, rx) = server();
        let client = client(&mut h, 4);
        h.request(4, json!({"id":"gui-7","method":"thread/read"}));
        let id = rx.recv().unwrap()["id"].clone();
        let payload = r#"{"text":"日本語","number":9007199254740993}"#;
        h.line(&format!("{{\"id\":{id},\"result\":{payload}}}"));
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
            init: json!(1),
            live: true,
        };
        assert!(p.queue(Arc::new("x".repeat(QUEUE_BYTES))));
        assert!(!p.queue(Arc::new("y".into())));
        drop(rx.recv().unwrap());
        assert!(p.queue(Arc::new("z".into())));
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
