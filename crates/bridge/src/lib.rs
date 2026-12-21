//! Client for `codex app-server`: newline-delimited JSON-RPC over stdio, without the
//! `"jsonrpc"` field, the same transport the Codex desktop app uses.
//!
//! Protocol types are hand-rolled in [`types`] from `codex-rs/app-server-protocol` at tag
//! `rust-v0.162.0-alpha.17.2` (the exact version the desktop app bundles). The upstream crate
//! is not a dependency: it pulls in `codex-protocol`, `codex-rollout`, `codex-secrets`, `rmcp`,
//! `zstd` and most of the agent core, while the UI reads a few fields of about a dozen methods.
//! Fields the UI does not read stay `serde_json::Value` or are left out.
//!
//! The API is runtime-agnostic: one reader thread per connection, `async-channel` for
//! replies and events, so GPUI's executors (or any other) can drive it.
//!
//! A `Backend` carries the client's messages: `Lines` writes them to `codex app-server` (or
//! a replay) as they are; `acp::Acp` translates them for an Agent Client Protocol agent.

mod api;
mod command_output;
pub use command_output::CommandOutput;
pub use api::{
    ConfigEdit, MergeStrategy, ServerNotification, ServerRequest, ThreadListQuery,
    ThreadStatusChanged, TurnStart,
};
mod acp;
mod local;
mod deferred;
pub mod gemini;
mod gemini_history;
mod automation;
pub use automation::AutomationTurn;
mod cloud;
pub use cloud::CLOUD_ENDPOINT;
mod room;
pub use room::Room;
pub mod imports;
mod replay;
pub mod security;
pub mod security_cloud;
pub mod storage;
pub mod types;
pub mod widget;

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use anyhow::{Context, Result, anyhow};
use async_channel::{Receiver, Sender};
use parking_lot::Mutex;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use types::*;

/// A message the server sent without being asked.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Notification {
        method: String,
        params: Value,
    },
    /// Answer with [`Bridge::respond`] using the same `id` (approvals, user input, ...).
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    /// A spawned server process exited (stdout closed); replayed transcripts never send it.
    Closed,
}

/// JSON-RPC error returned by the server; reach it with `err.downcast_ref::<RpcError>()`.
#[derive(Debug, Clone, Deserialize)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    #[serde(default)]
    pub data: Value,
}

impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "JSON-RPC error {}: {}", self.code, self.message)
    }
}

impl std::error::Error for RpcError {}

type Reply = Result<Value, RpcError>;
/// `None` once the server has closed stdout: later requests fail instead of hanging.
type Pending = Arc<Mutex<Option<HashMap<i64, Sender<Reply>>>>>;
type Subscribers = Arc<Mutex<Vec<std::sync::mpsc::Sender<Event>>>>;
type EventSubscribers = Arc<Mutex<Vec<Sender<Event>>>>;

struct PendingRequest<'a> {
    id: i64,
    pending: &'a Pending,
}

impl Drop for PendingRequest<'_> {
    fn drop(&mut self) {
        if let Some(pending) = self.pending.lock().as_mut() {
            pending.remove(&self.id);
        }
    }
}

/// Where a [`Bridge`] sends the client's requests, notifications and answers.
trait Backend: Send {
    fn inactive(&self)->bool{false}
    fn enable_history(&mut self, _history: gemini_history::History) {}
    fn send(&mut self, msg: Value) -> Result<()>;
}

/// Newline-delimited JSON as is: the `codex app-server` transport.
struct Lines(Box<dyn Write + Send>);

impl Backend for Lines {
    fn send(&mut self, msg: Value) -> Result<()> {
        let mut line = serde_json::to_string(&msg)?;
        line.push('\n');
        self.0.write_all(line.as_bytes())?;
        self.0.flush()?;
        Ok(())
    }
}

/// On Windows a deep link can start reads during window construction, even
/// before the async task that sends initialize is scheduled. Keep them on this
/// connection only. Never replay a request on a new connection.
struct LiveLines {
    lines: Lines,
    early: Option<Vec<Value>>,
}

impl Backend for LiveLines {
    fn send(&mut self, msg: Value) -> Result<()> {
        match msg["method"].as_str() {
            Some("initialize") => return self.lines.send(msg),
            Some("initialized") => {
                self.lines.send(msg)?;
                for queued in self.early.take().unwrap_or_default() {
                    self.lines.send(queued)?;
                }
                return Ok(());
            }
            _ => {}
        }
        if let Some(queue) = self.early.as_mut() {
            anyhow::ensure!(queue.len() < 64, "too many requests during initialization");
            queue.push(msg);
            return Ok(());
        }
        self.lines.send(msg)
    }
}

#[cfg(test)]
#[test]
fn deep_link_reads_do_not_overtake_the_handshake() {
    struct Capture(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
    impl Write for Capture {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(data);
            Ok(data.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let out = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut connection = LiveLines {
        lines: Lines(Box::new(Capture(out.clone()))),
        early: Some(Vec::new()),
    };
    for m in [
        "thread/read",
        "initialize",
        "configRequirements/read",
        "initialized",
        "thread/list",
    ] {
        connection.send(json!({"method":m})).unwrap();
    }
    let bytes = out.lock().unwrap();
    let methods: Vec<_> = serde_json::Deserializer::from_slice(&bytes)
        .into_iter::<Value>()
        .map(|v| v.unwrap()["method"].clone())
        .collect();
    assert_eq!(
        methods,
        [
            "initialize",
            "initialized",
            "thread/read",
            "configRequirements/read",
            "thread/list"
        ]
    );
}

/// Where server messages land: answers wake their [`Bridge::request`], the rest are events.
#[derive(Clone)]
struct Sink {
    pending: Pending,
    events: EventSubscribers,
    subscribers: Subscribers,
}

impl Sink {
    fn new() -> (Sink, Receiver<Event>) {
        let (events, rx) = async_channel::unbounded();
        let pending = Arc::new(Mutex::new(Some(HashMap::new())));
        (
            Sink {
                pending,
                events: Arc::new(Mutex::new(vec![events])),
                subscribers: Arc::default(),
            },
            rx,
        )
    }

    fn reply(&self, id: i64, reply: Reply) {
        if let Some(waiter) = self.pending.lock().as_mut().and_then(|map| map.remove(&id)) {
            let _ = waiter.try_send(reply);
        }
    }

    fn event(&self, event: Event) {
        self.subscribers
            .lock()
            .retain(|s| s.send(event.clone()).is_ok());
        let mut subscribers = self.events.lock();
        subscribers.retain(|subscriber| !subscriber.is_closed());
        if let Some((last, others)) = subscribers.split_last() {
            for subscriber in others {
                let _ = subscriber.try_send(event.clone());
            }
            let _ = last.try_send(event);
        }
    }

    fn notify(&self, method: &str, params: Value) {
        self.event(Event::Notification {
            method: method.into(),
            params,
        });
    }

    fn incoming(&self, msg: Incoming) {
        match (msg.method, msg.id) {
            (Some(method), Some(id)) => self.event(Event::Request {
                id,
                method,
                params: msg.params,
            }),
            (Some(method), None) => self.notify(&method, msg.params),
            (None, Some(id)) => {
                if let Some(id) = id.as_i64() {
                    self.reply(id, msg.error.map_or(Ok(msg.result), Err));
                }
            }
            (None, None) => {}
        }
    }

    /// Dropping the waiters wakes them with "closed"; later requests fail at once.
    fn close(&self) {
        self.pending.lock().take();
        self.subscribers.lock().clear();
        self.events.lock().clear();
    }
}

pub struct Bridge {
    sleeping: Option<Arc<std::sync::atomic::AtomicBool>>,
    gemini: Option<Box<gemini::Gemini>>,
    backend: Mutex<Box<dyn Backend>>,
    pending: Pending,
    next_id: AtomicI64,
    event_subscribers: EventSubscribers,
    initialized: async_lock::Mutex<Option<InitializeResponse>>,
    child: Option<Child>,
    acp: bool,
    cloud_account_id: Option<String>,
    automation_turns: Mutex<HashMap<String, Arc<AutomationTurn>>>,
    shared_threads: Mutex<std::collections::HashSet<String>>,
    subscribers: Subscribers,
}

/// `$CODEX_BIN`, else the binary bundled in ChatGPT.app, else `codex` on `PATH`; runs `app-server`.
pub fn default_command() -> Command {
    const BUNDLED: &str = "/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex";
    let bin = std::env::var_os("CODEX_BIN")
        .map(PathBuf::from)
        .or_else(|| Path::new(BUNDLED).exists().then(|| BUNDLED.into()))
        .unwrap_or_else(|| "codex".into());
    let mut cmd = Command::new(bin);
    cmd.arg("app-server");
    cmd
}

/// Installs the pinned Computer Use relay and hooks for the exact app-server executable.
pub fn setup_computer_use() -> Result<()> {
    let codex = default_command();
    let status = Command::new("/bin/bash")
        .args([
            "-c",
            include_str!("../../../tools/lcu-setup.sh"),
            "lcu-setup.sh",
            "--codex",
        ])
        .arg(codex.get_program())
        .status()
        .context("starting Computer Use setup")?;
    anyhow::ensure!(status.success(), "Computer Use setup failed: {status}");
    Ok(())
}

/// Legacy ACP command for callers which do not report configuration errors.
pub fn acp_command() -> Option<Command> {
    try_acp_command().ok().flatten()
}

/// JSON argv keeps spaced Windows paths intact and never goes through a shell.
/// A malformed explicit choice must not fall through to the Codex backend.
pub fn try_acp_command() -> Result<Option<Command>> {
    let Some(line) = std::env::var_os("CODEX_GPUI_ACP") else {
        return Ok(None);
    };
    parse_acp(line.to_str().context("Invalid ACP command encoding")?).map(Some)
}

fn parse_acp(line: &str) -> Result<Command> {
    let args: Vec<String> = if line.trim_start().starts_with('[') {
        serde_json::from_str(line)
            .context("Expected ACP executable and arguments as a JSON array")?
    } else {
        line.split_whitespace().map(str::to_owned).collect()
    };
    let (exe, args) = args
        .split_first()
        .filter(|(s, _)| !s.trim().is_empty())
        .context("No ACP executable selected")?;
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .env_remove("CODEX_GPUI_ACP")
        .env_remove("CODEX_LITE_AGENT");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    Ok(cmd)
}

impl Bridge {
    /// Spawns the app-server with piped stdin/stdout; stderr is left as configured on `cmd`.
    pub fn spawn(cmd: Command) -> Result<(Bridge, Receiver<Event>)> {
        let (child, stdout, stdin) = spawn_piped(cmd)?;
        Ok(Self::from_io(stdout, stdin, Some(child)))
    }

    /// Spawns an Agent Client Protocol agent (`omp acp`, ...) and talks to it through
    /// `acp::Acp`: chats, streaming, Stop and permission prompts. The other app-server
    /// methods fail with a "not supported by the ACP backend" error.
    pub fn spawn_acp(cmd: Command) -> Result<(Bridge, Receiver<Event>)> {
        let (child, stdout, stdin) = spawn_piped(cmd)?;
        Ok(Self::acp_io(stdout, stdin, Some(child)))
    }

    /// Serves responses and notifications from a recorded JSONL transcript (see `replay.rs`).
    pub fn replay(path: &Path) -> Result<(Bridge, Receiver<Event>)> {
        let script = replay::load(path)?;
        let (client_read, server_write) = std::io::pipe()?;
        let (server_read, client_write) = std::io::pipe()?;
        std::thread::spawn(move || {
            replay::serve(&script, BufReader::new(server_read), server_write)
        });
        Ok(Self::from_io(client_read, client_write, None))
    }

    /// The connection of an app-server that could not start: it reports [`Event::Closed`]
    /// at once, so the app shows its crash page with Try again.
    pub fn failed() -> (Bridge, Receiver<Event>) {
        let (sink, events) = Sink::new();
        sink.event(Event::Closed);
        sink.close();
        let backend = Box::new(Lines(Box::new(std::io::sink())));
        (Self::new(backend, sink, None, false), events)
    }

    /// The bridge over a pipe pair, for tests and embedding.
    pub fn from_io(
        read: impl Read + Send + 'static,
        write: impl Write + Send + 'static,
        child: Option<Child>,
    ) -> (Bridge, Receiver<Event>) {
        let live = child.is_some();
        Self::from_transport(read, write, child, live)
    }

    /// A persistent local server outlives this connection. Report EOF so Retry works.
    pub fn from_live_io(
        read: impl Read + Send + 'static,
        write: impl Write + Send + 'static,
    ) -> (Bridge, Receiver<Event>) {
        Self::from_transport(read, write, None, true)
    }

    fn from_transport(
        read: impl Read + Send + 'static,
        write: impl Write + Send + 'static,
        child: Option<Child>,
        spawned: bool,
    ) -> (Bridge, Receiver<Event>) {
        let (sink, events) = Sink::new();
        let listener = sink.clone();
        std::thread::spawn(move || {
            read_loop(BufReader::new(read), &listener);
            if spawned {
                listener.event(Event::Closed);
            }
            listener.close();
        });
        let lines = Lines(Box::new(write));
        let backend: Box<dyn Backend> = if spawned && child.is_none() {
            Box::new(LiveLines {
                lines,
                early: Some(Vec::new()),
            })
        } else {
            Box::new(lines)
        };
        (Self::new(backend, sink, child, false), events)
    }

    fn acp_io(
        read: impl Read + Send + 'static,
        write: impl Write + Send + 'static,
        child: Option<Child>,
    ) -> (Bridge, Receiver<Event>) {
        let (sink, events) = Sink::new();
        let backend = Box::new(acp::Acp::start(read, Lines(Box::new(write)), sink.clone()));
        (Self::new(backend, sink, child, true), events)
    }

    fn new(backend: Box<dyn Backend>, sink: Sink, child: Option<Child>, acp: bool) -> Self {
        Bridge {
            gemini: None,
            sleeping: None,
            backend: Mutex::new(backend),
            pending: sink.pending,
            event_subscribers: sink.events,
            initialized: async_lock::Mutex::new(None),
            next_id: AtomicI64::new(1),
            child,
            acp,
            cloud_account_id: None,
            automation_turns: Mutex::new(HashMap::new()),
            shared_threads: Mutex::new(std::collections::HashSet::new()),
            subscribers: sink.subscribers,
        }
    }

    pub fn subscribe_async(&self) -> Receiver<Event> {
        let (sender, receiver) = async_channel::unbounded();
        let mut subscribers = self.event_subscribers.lock();
        if self.pending.lock().is_some() {
            subscribers.push(sender);
        }
        receiver
    }

    /// Whether the app-server has closed its response stream.
    pub fn is_closed(&self) -> bool {
        self.pending.lock().is_none()
    }

    /// Ends the client's side of the connection: the app-server reads end of input.
    pub fn close(&self) {
        *self.backend.lock() = Box::new(Lines(Box::new(std::io::sink())));
    }

    /// Whether this connection runs an ACP agent ([`Bridge::spawn_acp`]).
    pub fn is_acp(&self) -> bool {
        self.acp
    }

    /// Observes events without taking them from the renderer's event stream.
    pub fn subscribe(&self) -> std::sync::mpsc::Receiver<Event> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.subscribers.lock().push(tx);
        rx
    }

    /// Keeps subsequent requests on the thread's selected access mode.
    pub fn set_thread_access(&self, id: &str, shared: bool) {
        let mut threads = self.shared_threads.lock();
        if shared {
            threads.insert(id.to_owned());
        } else {
            threads.remove(id);
        }
    }

    pub async fn request<P: Serialize, R: DeserializeOwned>(
        &self,
        method: &str,
        params: P,
    ) -> Result<R> {
        let msg = message(method, params)?;
        if self.acp && self.sleeping.is_some() {
            let v=match method{
                "initialize"=>json!({"userAgent":"Antigravity","codexHome":"","platformOs":"windows"}),
                "thread/list"=>local::page(vec![],None),
                "thread/start"|"thread/read"|"thread/resume"|"turn/start"|"turn/interrupt"=>Box::pin(self.gemini_request(method,msg)).await?,
                _=>anyhow::bail!("Unsupported Antigravity method: {method}"),
            };
            return Ok(serde_json::from_value(v)?)
        }
        if msg["params"]["threadId"].as_str().is_some_and(gemini::belongs)
            || msg["params"]["model"].as_str().is_some_and(gemini::belongs)
        {
            let result = Box::pin(self.gemini_request(method,msg)).await?;
            return Ok(serde_json::from_value(result)?)
        }
        self.observe_automation_request(method, &msg["params"])
            .await?;
        self.request_message(method, msg).await
    }

    async fn request_inner<P: Serialize, R: DeserializeOwned>(
        &self,
        method: &str,
        params: P,
    ) -> Result<R> {
        self.request_message(method, message(method, params)?).await
    }

    async fn request_message<R: DeserializeOwned>(
        &self,
        method: &str,
        mut msg: Value,
    ) -> Result<R> {
        let shared = msg["params"]["threadId"]
            .as_str()
            .is_some_and(|id| self.shared_threads.lock().contains(id));
        if shared {
            msg["params"]["threadAccess"] = Value::String("shared".into());
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        msg["id"] = id.into();
        let (tx, rx) = async_channel::bounded(1);
        self.pending
            .lock()
            .as_mut()
            .context("app-server closed")?
            .insert(id, tx);
        let _pending = PendingRequest {
            id,
            pending: &self.pending,
        };
        self.write(msg)?;
        let result = rx
            .recv()
            .await
            .map_err(|_| anyhow!("app-server closed before answering {method}"))??;
        serde_json::from_value(result).with_context(|| format!("decoding {method} response"))
    }

    pub fn notify(&self, method: &str, params: impl Serialize) -> Result<()> {
        self.write(message(method, params)?)
    }

    /// Answers a server [`Event::Request`].
    pub fn respond(&self, id: Value, result: impl Serialize) -> Result<()> {
        self.respond_value(id, serde_json::to_value(result)?)
    }

    /// Move large tool results (especially PNG data URLs) into the envelope once.
    pub fn respond_value(&self, id: Value, result: Value) -> Result<()> {
        let mut packet = json!({});
        packet["id"] = id;
        packet["result"] = result;
        self.write(packet)
    }

    /// Answers a server request with a JSON-RPC error so the server does not wait for it.
    pub fn respond_error(&self, id: Value, code: i64, message: String) -> Result<()> {
        self.write(json!({ "id": id, "error": { "code": code, "message": message } }))
    }

    fn write(&self, mut msg: Value) -> Result<()> {
        if msg.get("method").is_none()
            && let Some(raw)=msg["id"].as_str().and_then(|s|s.strip_prefix("agy:"))
        {
            msg["id"]=serde_json::from_str(raw)?;
            return self.gemini_child().context("Antigravity disconnected")?.write(msg);
        }
        self.backend.lock().send(msg)
    }

    /// Sends `initialize` (opting into the experimental API, like the desktop app), then `initialized`.
    pub async fn initialize(&self, client_name: &str, version: &str) -> Result<InitializeResponse> {
        let mut initialized = self.initialized.lock().await;
        if let Some(response) = initialized.as_ref() {
            return Ok(response.clone());
        }
        let params = json!({
            "clientInfo": { "name": client_name, "title": null, "version": version },
            "capabilities": { "experimentalApi": true, "requestAttestation": false, "requiredHumanApproval": true },
        });
        let response: InitializeResponse = self.request("initialize", params).await?;
        self.notify("initialized", ())?;
        *initialized = Some(response.clone());
        Ok(response)
    }

    /// `cwd: None` uses the server's working directory.
    pub async fn thread_start(&self, cwd: Option<&str>) -> Result<ThreadStartResponse> {
        self.request("thread/start", json!({ "cwd": cwd })).await
    }

    pub async fn turn_start(&self, thread_id: &str, text: &str) -> Result<TurnStartResponse> {
        let input = json!([{ "type": "text", "text": text, "text_elements": [] }]);
        let params = json!({ "threadId": thread_id, "input": input });
        self.request("turn/start", params).await
    }

    pub async fn turn_interrupt(&self, thread_id: &str, turn_id: &str) -> Result<()> {
        let params = json!({ "threadId": thread_id, "turnId": turn_id });
        self.request::<_, Value>("turn/interrupt", params).await?;
        Ok(())
    }

    pub async fn thread_list(&self) -> Result<ThreadListResponse> {
        let mut list:ThreadListResponse=self.request("thread/list", json!({})).await?;
        if let Some(child)=self.gemini_child()
            && let Ok(mut other)=child.request_inner::<_,ThreadListResponse>("thread/list",json!({})).await
        {
            if !self.acp {for thread in &mut other.data {
                thread.id.insert_str(0,"agy:");
                if let Some(m)=thread.model.as_mut(){m.insert_str(0,"agy:");}
            }
            }
            list.data.extend(other.data);
            list.data.sort_by_key(|t|std::cmp::Reverse(t.updated_at));
        }
        if let Some(history) = self.gemini.as_ref().and_then(|g|g.history.as_ref()) {
            history.merge(&mut list.data, self.acp);
        }
        Ok(list)
    }

    pub async fn thread_read(
        &self,
        thread_id: &str,
        include_turns: bool,
    ) -> Result<ThreadReadResponse> {
        let params = json!({ "threadId": thread_id, "includeTurns": include_turns });
        self.request("thread/read", params).await
    }

    pub async fn model_list(&self) -> Result<ModelListResponse> {
        self.request("model/list", json!({})).await
    }

    pub async fn config_read(&self) -> Result<ConfigReadResponse> {
        self.request("config/read", json!({})).await
    }

    pub async fn account_read(&self) -> Result<AccountReadResponse> {
        self.request("account/read", json!({})).await
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn spawn_piped(mut cmd: Command) -> Result<(Child, ChildStdout, ChildStdin)> {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .with_context(|| format!("spawning {:?}", cmd.get_program()))?;
    let stdin = child.stdin.take().context("no stdin")?;
    let stdout = child.stdout.take().context("no stdout")?;
    Ok((child, stdout, stdin))
}

/// `{"method", "params"}`, leaving `params` out when it serializes to `null`.
fn message(method: &str, params: impl Serialize) -> Result<Value> {
    let mut msg = json!({ "method": method });
    let params = serde_json::to_value(params)?;
    if !params.is_null() {
        msg["params"] = params;
    }
    Ok(msg)
}

#[derive(Deserialize)]
struct Incoming {
    id: Option<Value>,
    method: Option<String>,
    #[serde(default)]
    params: Value,
    #[serde(default)]
    result: Value,
    error: Option<RpcError>,
}

fn read_loop(reader: impl BufRead, sink: &Sink) {
    for line in reader.lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let msg: Incoming = match serde_json::from_str(&line) {
            Ok(msg) => msg,
            Err(err) => {
                eprintln!("bridge: skipping unparsable line ({err}): {line}");
                continue;
            }
        };
        sink.incoming(msg);
    }
}

#[cfg(test)]
mod event_tests {
    use super::*;

    #[test]
    fn dropping_a_request_releases_its_pending_reply() {
        use std::{
            future::Future,
            pin::pin,
            task::{Context, Poll, Waker},
        };
        let (input, producer) = std::io::pipe().unwrap();
        let (bridge, _) = Bridge::from_io(input, std::io::sink(), None);
        {
            let mut request = pin!(bridge.request::<_, Value>("process/spawn", json!({})));
            assert!(matches!(
                request
                    .as_mut()
                    .poll(&mut Context::from_waker(Waker::noop())),
                Poll::Pending
            ));
            assert_eq!(bridge.pending.lock().as_ref().unwrap().len(), 1);
        }
        assert!(bridge.pending.lock().as_ref().unwrap().is_empty());
        drop(producer);
    }

    #[test]
    fn closing_one_window_preserves_other_event_subscribers() {
        let (input, mut producer) = std::io::pipe().unwrap();
        let (bridge, first) = Bridge::from_io(input, std::io::sink(), None);
        let second = bridge.subscribe_async();
        let observer = bridge.subscribe();
        writeln!(
            producer,
            "{{\"method\":\"thread/started\",\"params\":{{\"threadId\":\"one\"}}}}"
        )
        .unwrap();
        let event = first.recv_blocking().unwrap();
        assert_eq!(second.recv_blocking().unwrap(), event);
        assert_eq!(
            observer
                .recv_timeout(std::time::Duration::from_secs(1))
                .unwrap(),
            event
        );
        drop(first);
        writeln!(producer, "{{\"method\":\"turn/completed\",\"params\":{{\"threadId\":\"one\",\"turnId\":\"turn\"}}}}").unwrap();
        assert_eq!(
            second.recv_blocking().unwrap(),
            Event::Notification {
                method: "turn/completed".into(),
                params: json!({"threadId": "one", "turnId": "turn"}),
            }
        );
        drop(producer);
        assert!(second.recv_blocking().is_err());
        assert!(bridge.is_closed());
        assert!(bridge.subscribe_async().is_closed());
    }

    #[test]
    fn concurrent_windows_initialize_the_shared_server_once() {
        use std::{
            future::Future as _,
            pin::pin,
            sync::atomic::{AtomicUsize, Ordering},
            task::Poll,
        };
        let (input, mut response) = std::io::pipe().unwrap();
        let (requests, output) = std::io::pipe().unwrap();
        let (bridge, _) = Bridge::from_io(input, output, None);
        let (release, ready) = std::sync::mpsc::channel();
        let count = Arc::new(AtomicUsize::new(0));
        let calls = count.clone();
        let server = std::thread::spawn(move || {
            for line in BufReader::new(requests).lines() {
                let request: Value = serde_json::from_str(&line.unwrap()).unwrap();
                match request["method"].as_str().unwrap() {
                    "initialize" => {
                        let first = calls.fetch_add(1, Ordering::SeqCst) == 0;
                        if first {
                            ready.recv().unwrap();
                        }
                        let reply = if first {
                            json!({"id":request["id"],"result":{"userAgent":"shared","codexHome":"/fixture","platformOs":"macos"}})
                        } else {
                            json!({"id":request["id"],"error":{"code":-32600,"message":"Already initialized"}})
                        };
                        writeln!(response, "{reply}").unwrap();
                    }
                    "initialized" => break,
                    _ => panic!("unexpected initialization method"),
                }
            }
        });
        futures_lite::future::block_on(async {
            let mut first = pin!(bridge.initialize("primary", "1"));
            let mut second = pin!(bridge.initialize("popout", "1"));
            futures_lite::future::poll_fn(|cx| {
                assert!(first.as_mut().poll(cx).is_pending());
                assert!(second.as_mut().poll(cx).is_pending());
                release.send(()).unwrap();
                Poll::Ready(())
            })
            .await;
            let (first, second) = futures_lite::future::zip(first, second).await;
            assert_eq!(first.unwrap().user_agent, "shared");
            assert_eq!(second.unwrap().user_agent, "shared");
        });
        server.join().unwrap();
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }
}

#[cfg(windows)]
#[test]
fn structured_acp_keeps_a_spaced_windows_executable_and_separate_arguments() {
    let cmd = parse_acp(r#"["C:/Program Files/Google/agy.exe","acp","a b"]"#).unwrap();
    assert_eq!(cmd.get_program(), "C:/Program Files/Google/agy.exe");
    assert_eq!(cmd.get_args().collect::<Vec<_>>(), ["acp", "a b"]);
    assert!(parse_acp("[]").is_err());
    assert!(parse_acp("[not valid").is_err());
    assert_eq!(parse_acp("agy acp").unwrap().get_program(), "agy");
}
