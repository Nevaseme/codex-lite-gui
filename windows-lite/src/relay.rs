//! One state machine owns the JSON-RPC id space and pending human decisions.
//! A reattached client gets a fresh snapshot, never a replay of an old turn/start.
use crate::mobile::Access;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, mpsc::SyncSender},
};
pub type Shared = Arc<Mutex<Hub>>;
type Out = SyncSender<Arc<String>>;

struct Peer {
    tx: Out,
    init: Value,
    live: bool,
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
    p.tx.try_send(frame(v)).is_ok()
}
impl Hub {
    pub fn new(input: SyncSender<Value>) -> Self {
        Self {
            input,
            peers: HashMap::new(),
            calls: HashMap::new(),
            seq: 0,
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
        let data = frame(v);
        self.peers
            .retain(|_, p| !p.live || p.tx.try_send(data.clone()).is_ok());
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
        self.input.try_send(v).is_ok()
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
    fn client(h: &mut Hub, n: usize) -> Receiver<Arc<String>> {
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
