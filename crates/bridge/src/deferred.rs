//! The foreground bridge never blocks GPUI on SQLite, decompression or process launch.
//! One writer owns both the cold -> live transition and the send queue.
use super::*;
use anyhow::{bail, ensure};
use std::{
    fs,
    sync::{atomic::AtomicBool, mpsc},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

struct Deferred(mpsc::SyncSender<Value>);
impl Backend for Deferred {
    fn send(&mut self, msg: Value) -> Result<()> {
        self.0
            .try_send(msg)
            .map_err(|_| anyhow!("Lite request queue full or closed"))
    }
}
pub(super) fn delay() -> Duration {
    Duration::from_secs(
        std::env::var("CODEX_LITE_IDLE_SECONDS")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(120)
            .min(86400),
    )
}
#[derive(Default)]
struct Metadata {
    data: Value,
    path: PathBuf,
    key: String,
}
pub(super) fn stamp(path: &Path) -> u128 {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|v| v.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |v| v.as_nanos())
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
impl Metadata {
    fn load(root: &Path) -> Self {
        let path = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| root.into())
            .join("CodexLite/catalog-v1.json");
        let key = format!(
            "{}:{:?}:{}:{}",
            root.display(),
            std::env::var_os("CODEX_BIN"),
            stamp(&root.join("auth.json")),
            stamp(&root.join("config.toml"))
        );
        let data = fs::read(&path)
            .ok()
            .filter(|v| v.len() < 2_000_000)
            .and_then(|s| serde_json::from_slice::<Value>(&s).ok())
            .filter(|v| v["key"] == key)
            .unwrap_or_else(|| json!({"key":key}));
        Self { data, path, key }
    }
    fn save(&mut self, m: &str, value: &Value) {
        // Do not persist getAuthStatus, config, environment, prompts or tool payloads.
        let v = match m {
            "model/list" if value["data"].as_array().is_some_and(|a| !a.is_empty()) => {
                value.clone()
            }
            "account/rateLimits/read" if value["rateLimits"].is_object() => value.clone(),
            "account/read" if value["requiresOpenaiAuth"].is_boolean() => {
                json!({"account":value["account"].as_object().map(|_|json!({"type":value["account"]["type"],"planType":value["account"]["planType"]})),"requiresOpenaiAuth":value["requiresOpenaiAuth"]})
            }
            _ => return,
        };
        self.data[m] = json!({"at":now(),"value":v});
        if self.data["key"] != self.key {
            return;
        }
        if let Ok(raw) = serde_json::to_vec(&self.data)
            && raw.len() < 2_000_000
        {
            let temp = self
                .path
                .with_extension(format!("{}.tmp", std::process::id()));
            if self
                .path
                .parent()
                .is_some_and(|p| fs::create_dir_all(p).is_ok())
                && fs::write(&temp, raw).is_ok()
            {
                let _ = fs::rename(temp, &self.path);
            }
        }
    }
    fn get(&self, m: &str) -> Option<Value> {
        let entry = &self.data[m];
        // A partial account response must not turn a temporary lookup failure
        // into an unusable Home screen for the entire lifetime of the cache.
        if m == "account/read" && !entry["value"]["requiresOpenaiAuth"].is_boolean() {
            return None;
        }
        (now().saturating_sub(entry["at"].as_u64()?)
            < if m == "account/rateLimits/read" {
                300
            } else {
                86400
            })
        .then(|| entry["value"].clone())
    }
}
fn config(root: &Path) -> Value {
    let mut c = json!({});
    if let Some(doc) = fs::read_to_string(root.join("config.toml"))
        .ok()
        .and_then(|s| s.parse::<toml::Table>().ok())
    {
        for k in [
            "model",
            "model_provider",
            "model_reasoning_effort",
            "model_reasoning_summary",
            "service_tier",
            "personality",
            "approval_policy",
            "sandbox_mode",
            "approvals_reviewer",
            "web_search",
            "features",
            "windows",
            "sandbox_workspace_write",
        ] {
            if let Some(v) = doc.get(k) {
                c[k] = json!(v);
            }
        }
    }
    c
}
fn models(root: &Path, c: &Value) -> Result<Value> {
    let mut data = vec![];
    if let Ok(bytes) = fs::read(root.join("models_cache.json")) {
        let v: Value = serde_json::from_slice(&bytes)?;
        for m in v["models"].as_array().context("models")? {
            if m["visibility"] != "list" {
                continue;
            }
            let levels = m["supported_reasoning_levels"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|e| json!({"reasoningEffort":e["effort"],"description":e["description"]}))
                .collect::<Vec<_>>();
            let row = json!({"model":m["slug"],"id":m["slug"],"displayName":m["display_name"].as_str().or(m["slug"].as_str()),"description":m["description"].as_str().unwrap_or(""),"hidden":false,"isDefault":data.is_empty(),"defaultReasoningEffort":m["default_reasoning_level"].as_str().unwrap_or("medium"),"supportedReasoningEfforts":levels,"inputModalities":m["input_modalities"],"availableAccessPrograms":m["available_access_programs"]});
            if Model::deserialize(&row).is_ok() {
                data.push(row);
            }
        }
    }
    if data.is_empty()
        && let Some(model) = c["model"].as_str()
    {
        let effort = c["model_reasoning_effort"].as_str().unwrap_or("medium");
        data.push(json!({"model":model,"id":model,"displayName":model,"description":"","hidden":false,"isDefault":true,"defaultReasoningEffort":effort,"supportedReasoningEfforts":[{"reasoningEffort":effort}]}));
    }
    ensure!(!data.is_empty());
    Ok(local::page(data, None))
}
fn browse(root: &Path, meta: &Mutex<Metadata>, m: &str, p: &Value) -> Result<Value> {
    if m.starts_with("thread/") || m == "threadSection/list" {
        if !root.join("state_5.sqlite").exists()
            && matches!(m, "thread/list" | "threadSection/list")
        {
            return Ok(local::page(vec![], None));
        }
        return local::read(root, m, p);
    }
    if p["refreshToken"] != true
        && let Some(v) = meta.lock().get(m)
    {
        return Ok(v);
    }
    Ok(match m {
        "initialize" => json!({"userAgent":"Codex Lite","codexHome":root,"platformOs":"windows"}),
        "initialized" => Value::Null,
        "model/list" => models(root, &config(root))?,
        "config/read" if p["includeLayers"] != true => json!({"config":config(root)}),
        "account/read" if p["refreshToken"] != true => {
            let external = config(root)["model_provider"]
                .as_str()
                .is_some_and(|v| v != "openai");
            json!({"account":null,"requiresOpenaiAuth":!external&&!root.join("auth.json").exists()&&std::env::var_os("OPENAI_API_KEY").is_none()})
        }
        "configRequirements/read" => json!({"requirements":null}),
        "skills/list" | "collaborationMode/list" | "experimentalFeature/list" | "hooks/list" => {
            local::page(vec![], None)
        }
        "remoteControl/status/read" => json!({"status":"disabled"}),
        _ => bail!("requires live server"),
    })
}
struct Live {
    out: Lines,
    closing: Arc<AtomicBool>,
}
impl Drop for Live {
    fn drop(&mut self) {
        self.closing.store(true, Ordering::Release);
    }
}
fn start<R: Read + Send + 'static, W: Write + Send + 'static>(
    open: &impl Fn() -> Result<(R, W)>,
    sink: Sink,
    meta: Arc<Mutex<Metadata>>,
    cwd: &Path,
) -> Result<Live> {
    let (reader, writer) = open()?;
    let mut reader = BufReader::new(reader);
    let mut out = Lines(Box::new(writer));
    out.send(json!({"id":-1,"method":"initialize","params":{"clientInfo":{"name":"codex-gpui","version":env!("CARGO_PKG_VERSION")},"capabilities":{"experimentalApi":true,"requiredHumanApproval":true}}}))?;
    let mut line = String::new();
    loop {
        line.clear();
        ensure!(reader.read_line(&mut line)? > 0, "Lite handshake closed");
        let msg: Incoming = serde_json::from_str(&line)?;
        if msg.id == Some(json!(-1)) {
            ensure!(msg.error.is_none(), "Lite handshake rejected");
            break;
        }
        sink.incoming(msg);
    }
    out.send(json!({"method":"initialized"}))?;
    let closing = Arc::new(AtomicBool::new(false));
    let close = closing.clone();
    let refresh = [
        ("account/read", json!({})),
        ("model/list", json!({})),
        ("account/rateLimits/read", json!({})),
        ("skills/list", json!({"cwds":[cwd]})),
        ("collaborationMode/list", json!({})),
    ];
    for (i, (method, params)) in refresh.iter().enumerate() {
        out.send(json!({"id":-2-i as i64,"method":method,"params":params}))?;
    }
    thread::spawn(move || {
        for line in reader.lines().map_while(std::result::Result::ok) {
            let Ok(msg) = serde_json::from_str::<Incoming>(&line) else {
                continue;
            };
            if let Some(id) = msg
                .id
                .as_ref()
                .and_then(Value::as_i64)
                .filter(|id| (-6..=-2).contains(id))
                && msg.method.is_none()
            {
                if msg.error.is_none() {
                    let key = refresh[(-id - 2) as usize].0;
                    meta.lock().save(key, &msg.result);
                    if key == "account/rateLimits/read" {
                        sink.notify("account/rateLimits/updated", msg.result);
                        continue;
                    }
                    let mut p = json!({"key":key});
                    p["value"] = msg.result;
                    sink.notify("lite/catalog", p);
                }
                continue;
            }
            if msg.method.as_deref() == Some("account/rateLimits/updated") {
                meta.lock().save("account/rateLimits/read", &msg.params);
            }
            sink.incoming(msg);
        }
        if !close.load(Ordering::Acquire) {
            sink.event(Event::Closed);
            sink.close();
        }
    });
    Ok(Live { out, closing })
}
impl Bridge {
    pub fn deferred<R: Read + Send + 'static, W: Write + Send + 'static>(
        cwd: PathBuf,
        open: impl Fn() -> Result<(R, W)> + Send + 'static,
        stop: impl Fn() -> bool + Send + 'static,
    ) -> Result<(Self, Receiver<Event>)> {
        let root = local::home().context("Codex home unavailable")?;
        let (sink, events) = Sink::new();
        let (tx, rx) = mpsc::sync_channel::<Value>(256);
        let mut bridge = Self::new(Box::new(Deferred(tx)), sink.clone(), None, false);
        let sleeping = Arc::new(AtomicBool::new(true));
        bridge.sleeping = Some(sleeping.clone());
        thread::spawn(move || {
            let meta = Arc::new(Mutex::new(Metadata::load(&root)));
            let mut live: Option<Live> = None;
            let mut catalog: Option<([u128; 2], Value)> = None;
            let timeout = delay();
            let mut touched = Instant::now();
            let mut allow_sleep = true;
            let mut retry = false;
            loop {
                let msg = if live.is_some() && !timeout.is_zero() && allow_sleep {
                    match rx.recv_timeout(timeout.saturating_sub(touched.elapsed())) {
                        Ok(v) => v,
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(_) => {
                            let conn = live.as_ref().unwrap();
                            conn.closing.store(true, Ordering::Release);
                            let idle = sink.pending.lock().as_ref().is_some_and(|p| p.is_empty());
                            if idle && stop() {
                                live = None;
                                sleeping.store(true, Ordering::Release);
                                sink.notify("lite/sleep", json!({}));
                            } else {
                                conn.closing.store(false, Ordering::Release);
                            }
                            // The broker may still be releasing the last thread on its own deadline.
                            touched = if live.is_some() && !retry {
                                Instant::now()
                                    .checked_sub(timeout.saturating_sub(Duration::from_secs(2)))
                                    .unwrap_or_else(Instant::now)
                            } else {
                                Instant::now()
                            };
                            retry = !retry;
                            continue;
                        }
                    }
                } else {
                    match rx.recv() {
                        Ok(v) => v,
                        Err(_) => break,
                    }
                };
                let method = msg["method"].as_str().unwrap_or("");
                let id = msg["id"].as_i64();
                let p = &msg["params"];
                let local_cursor = p["cursor"].as_str().is_some_and(|s| s.starts_with("lite-"));
                if live.is_none() || local_cursor {
                    if matches!(method, "getAuthStatus" | "account/rateLimits/read")
                        && meta.lock().get(method).is_none()
                    {
                        if let Some(id) = id {
                            sink.reply(id, Err(failure("起動後にアカウント情報を更新します")));
                        }
                        continue;
                    }
                    let snapshot = (method == "thread/list"
                        && p.as_object().is_some_and(|o| o.is_empty()))
                    .then(|| {
                        ["state_5.sqlite", "state_5.sqlite-wal"].map(|s| stamp(&root.join(s)))
                    });
                    if let (Some(id), Some(times), Some((last, v))) = (id, snapshot, &catalog)
                        && &times == last
                    {
                        sink.reply(id, Ok(v.clone()));
                        continue;
                    }
                    if let Ok(v) = browse(&root, &meta, method, p) {
                        if let Some(times) = snapshot {
                            catalog = Some((times, v.clone()));
                        }
                        if let Some(id) = id {
                            sink.reply(id, Ok(v));
                        }
                        continue;
                    }
                    if local_cursor {
                        if let Some(id) = id {
                            sink.reply(
                                id,
                                Err(failure("履歴が更新されました。会話を開き直してください")),
                            );
                        }
                        continue;
                    }
                    if std::env::var_os("CODEX_LITE_TRACE_METHODS").is_some() {
                        eprintln!("lite wake: {method}");
                    }
                    match start(&open, sink.clone(), meta.clone(), &cwd) {
                        Ok(v) => {
                            catalog = None;
                            live = Some(v);
                            sleeping.store(false, Ordering::Release);
                            sink.notify("lite/awake", json!({}));
                        }
                        Err(e) => {
                            if let Some(id) = id {
                                sink.reply(id, Err(failure(&e.to_string())));
                            }
                            continue;
                        }
                    }
                }
                if !matches!(
                    method,
                    "thread/list"
                        | "account/rateLimits/read"
                        | "getAuthStatus"
                        | "remoteControl/status/read"
                ) {
                    touched = Instant::now();
                    retry = false;
                }
                if matches!(
                    method,
                    "thread/realtime/start" | "command/exec" | "process/spawn"
                ) || (method == "thread/start" && p["ephemeral"] == true)
                {
                    allow_sleep = false;
                }
                if method == "lite/wake" {
                    continue;
                }
                if let Some(conn) = live.as_mut()
                    && let Err(e) = conn.out.send(msg)
                    && let Some(id) = id
                {
                    sink.reply(id, Err(failure(&e.to_string())));
                }
            }
        });
        Ok((bridge, events))
    }
    pub fn browsing(&self) -> bool {
        self.sleeping
            .as_ref()
            .is_some_and(|s| s.load(Ordering::Acquire))
    }
    pub fn warm_codex(&self) {
        if self.sleeping.is_some() {
            let _ = self.notify("lite/wake", json!({}));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incomplete_account_cache_falls_back_and_does_not_replace_good_data() {
        let mut meta = Metadata {
            data: json!({"account/read":{"at": now(), "value":{"account":null,"requiresOpenaiAuth":null}}}),
            ..Default::default()
        };
        assert!(meta.get("account/read").is_none());
        let valid = json!({"account":null,"requiresOpenaiAuth":false});
        meta.data["account/read"]["value"] = valid.clone();
        meta.save("account/read", &json!({"account":null}));
        assert_eq!(meta.get("account/read"), Some(valid));
    }
}

fn failure(s: &str) -> RpcError {
    RpcError {
        code: -32000,
        message: s.to_owned(),
        data: Value::Null,
    }
}
