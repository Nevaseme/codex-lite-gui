//! Compatibility tools for conversations created by other clients. The CLI's
//! resume request accepts per-thread MCP servers but no dynamicTools field.
//! No ports, installation, saved credentials or edits to the original transcript.
use crate::relay::Shared;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    env,
    io::{self, BufRead, BufReader, Write},
    sync::{Arc, Weak, mpsc},
    time::Duration,
};
use subtle::ConstantTimeEq;
use uds_windows::UnixStream;

#[derive(Default)]
pub(crate) struct Catalog {
    routes: HashMap<String, Route>,
    schema: Weak<Vec<Value>>,
    pending: HashMap<String, Pending>,
    serial: u64,
}
struct Route {
    owner: usize,
    key: String,
    tools: Arc<Vec<Value>>,
}
struct Pending {
    peer: usize,
    thread: String,
    tx: mpsc::SyncSender<Value>,
}

fn flatten(list: Value) -> Vec<Value> {
    let mut out = Vec::new();
    for ns in list.as_array().into_iter().flatten().take(4) {
        let (prefix, desc) = match ns["name"].as_str() {
            Some("in_app_browser") => ("browser_", "Visible Lite browser. "),
            Some("windows_app") => ("windows_", "Local Windows UI. "),
            Some("read_thread_terminal") => {
                out.push(json!({"name":"read_thread_terminal","description":ns["description"],"inputSchema":ns["inputSchema"]}));
                continue;
            }
            _ => continue,
        };
        for tool in ns["tools"].as_array().into_iter().flatten().take(32) {
            if let (Some(name), Some(description)) =
                (tool["name"].as_str(), tool["description"].as_str())
            {
                out.push(json!({"name":format!("{prefix}{name}"),"description":format!("{desc}{description}"),"inputSchema":tool["inputSchema"]}));
            }
        }
    }
    out
}
impl Catalog {
    pub(crate) fn configure(&mut self, peer: usize, params: &mut Value) -> io::Result<()> {
        let Some(list) = params
            .as_object_mut()
            .and_then(|m| m.remove("liteToolCatalog"))
        else {
            return Ok(());
        };
        let Some(tid) = params["threadId"]
            .as_str()
            .filter(|id| crate::mobile::valid_thread_id(id))
            .map(str::to_owned)
        else {
            return Ok(());
        };
        if env::var_os("CODEX_LITE_NO_COMPAT_TOOLS").is_some()
            || !params["config"]["mcp_servers.codex_lite"].is_null()
            || !params["config"]["mcp_servers"]["codex_lite"].is_null()
        {
            return Ok(());
        }
        let tools = flatten(list);
        if tools.is_empty() {
            return Ok(());
        }
        // Several conversations can use the same tool descriptions. Do not
        // retain an extra copy once the final conversation closes.
        let tools = match self.schema.upgrade().filter(|old| **old == tools) {
            Some(shared) => shared,
            None => {
                let schema = Arc::new(tools);
                self.schema = Arc::downgrade(&schema);
                schema
            }
        };
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(|_| io::Error::other("MCP initialization failed"))?;
        let route = self.routes.entry(tid.clone()).or_insert_with(|| Route {
            owner: peer,
            key: bytes.iter().map(|v| format!("{v:02x}")).collect(),
            tools: tools.clone(),
        });
        route.owner = peer;
        route.tools = tools;
        params["config"]["mcp_servers.codex_lite"] = json!({
            "command":env::current_exe()?, "args":["--chat-tools"],
            "env":{"LITE_CHAT_KEY":route.key,"LITE_CHAT_THREAD":tid,"LITE_CHAT_SOCKET":crate::shared::socket()?},
            "enabled":true,"startup_timeout_sec":10,"tool_timeout_sec":150
        });
        Ok(())
    }
    pub(crate) fn contains(&self, id: &str) -> bool {
        self.routes.contains_key(id)
    }
    fn auth(&self, request: &Value) -> Option<&Route> {
        let route = self.routes.get(request["thread"].as_str()?)?;
        let key = request["key"].as_str()?;
        bool::from(route.key.as_bytes().ct_eq(key.as_bytes())).then_some(route)
    }
    pub(crate) fn answer(&mut self, peer: usize, message: &mut Value) -> bool {
        let Some(id) = message["id"]
            .as_str()
            .filter(|s| s.starts_with("lite-tools-"))
        else {
            return false;
        };
        if self.pending.get(id).is_some_and(|p| p.peer == peer)
            && let Some(p) = self.pending.remove(id)
        {
            let _ = p.tx.try_send(message["result"].take());
        }
        true
    }
    pub(crate) fn detach(&mut self, peer: usize) {
        self.pending.retain(|_, p| p.peer != peer);
    }
    pub(crate) fn finish(&mut self, tid: &str, closed: bool) {
        self.pending.retain(|_, p| p.thread != tid);
        if closed {
            self.routes.remove(tid);
        }
    }
    pub(crate) fn busy(&self) -> bool {
        !self.pending.is_empty()
    }
}

fn failure(text: &str) -> Value {
    json!({"isError":true,"content":[{"type":"text","text":text}]})
}
fn result(mut response: Value) -> Value {
    let Some(items) = response["contentItems"].as_array_mut() else {
        return failure("Lite could not perform this action.");
    };
    let mut out = Vec::new();
    for item in items {
        match item["type"].as_str() {
            Some("inputText") => {
                let mut t = json!({"type":"text"});
                t["text"] = item["text"].take();
                out.push(t);
            }
            Some("inputImage") => {
                if let Value::String(mut s) = item["imageUrl"].take()
                    && s.starts_with("data:image/png;base64,")
                {
                    s.drain(.."data:image/png;base64,".len());
                    let mut img = json!({"type":"image","mimeType":"image/png"});
                    img["data"] = Value::String(s);
                    out.push(img);
                }
            }
            _ => {}
        }
    }
    if out.is_empty() {
        return failure("No supported response");
    }
    let mut answer = json!({"isError":response["success"]!=true});
    answer["content"] = Value::Array(out);
    answer
}

pub fn call(h: &Shared, v: &Value) -> Value {
    let Some(tid) = v["thread"].as_str() else {
        return failure("No thread");
    };
    let (key, rx) = {
        let mut hub = h.lock().unwrap();
        let Some(route) = hub.tools.auth(v) else {
            return failure("Tool session expired");
        };
        if v["lite"] == "catalog" {
            return json!({"tools":route.tools.as_ref()});
        }
        let Some(name) = v["name"]
            .as_str()
            .filter(|n| route.tools.iter().any(|t| t["name"] == *n))
        else {
            return failure("Unknown tool");
        };
        let peer = route.owner;
        let Some(turn) = hub.active.get(tid).cloned() else {
            return failure("Select the active conversation in Lite.");
        };
        let (ns, tool) = if let Some(name) = name.strip_prefix("browser_") {
            ("in_app_browser", name)
        } else if let Some(name) = name.strip_prefix("windows_") {
            ("windows_app", name)
        } else {
            ("", name)
        };
        if hub.tools.pending.values().any(|p| p.thread == tid) {
            return failure("A tool is already running.");
        }
        hub.tools.serial += 1;
        let key = format!("lite-tools-{}", hub.tools.serial);
        let request = json!({"method":"item/tool/call","id":key,"params":{
            "threadId":tid,"turnId":turn,"callId":key,"namespace":ns,"tool":tool,"arguments":v["arguments"]}});
        if !hub.deliver(peer, &request) {
            return failure("Reopen this conversation in Lite.");
        }
        let (tx, rx) = mpsc::sync_channel(1);
        hub.tools.pending.insert(
            key.clone(),
            Pending {
                peer,
                thread: tid.to_owned(),
                tx,
            },
        );
        (key, rx)
    };
    match rx.recv_timeout(Duration::from_secs(130)) {
        Ok(reply) => result(reply),
        Err(_) => {
            h.lock().unwrap().tools.pending.remove(&key);
            failure("The tool was interrupted. Check state before retrying.")
        }
    }
}

fn invoke(request: &Value) -> io::Result<Value> {
    let mut stream = UnixStream::connect(
        env::var_os("LITE_CHAT_SOCKET").ok_or_else(|| io::Error::other("socket"))?,
    )?;
    stream.set_read_timeout(Some(Duration::from_secs(138)))?;
    let mut msg = json!({"lite":if request["method"]=="tools/list"{"catalog"}else{"invoke"},
        "thread":env::var("LITE_CHAT_THREAD").ok(),"key":env::var("LITE_CHAT_KEY").ok(),
        "name":request["params"]["name"],"arguments":request["params"]["arguments"]});
    if msg["arguments"].is_null() {
        msg["arguments"] = json!({});
    }
    writeln!(stream, "{msg}")?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line)?;
    Ok(serde_json::from_str(&line)?)
}
pub fn serve() -> io::Result<()> {
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());
    for line in io::stdin().lock().lines() {
        let request: Value = serde_json::from_str(&line?)?;
        let Some(id) = request.get("id") else {
            continue;
        };
        let mut resp = json!({"jsonrpc":"2.0","id":id});
        match request["method"].as_str() {
            Some("initialize") => {
                resp["result"] = json!({"protocolVersion":request["params"]["protocolVersion"],
                "serverInfo":{"name":"codex_lite","version":env!("CARGO_PKG_VERSION")},"capabilities":{"tools":{}}})
            }
            Some("tools/list" | "tools/call") => {
                resp["result"] =
                    invoke(&request).unwrap_or_else(|_| failure("Lite is unavailable."))
            }
            Some("ping") => resp["result"] = json!({}),
            _ => resp["error"] = json!({"code":-32601,"message":"Unknown method"}),
        }
        serde_json::to_writer(&mut out, &resp)?;
        writeln!(out)?;
        out.flush()?;
    }
    Ok(())
}
