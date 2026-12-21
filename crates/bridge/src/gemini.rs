//! The optional local Antigravity connection is scoped to one Lite window.
//! Its session and permission IDs must never collide with those of the Codex broker.
use super::*;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Choice {
    pub id: String,
    pub label: String,
    pub efforts: Vec<String>,
}

pub fn belongs(id: &str) -> bool {
    id.starts_with("agy:")
}

fn parse_models(output: &str) -> Vec<Choice> {
    let mut rows: Vec<Choice> = Vec::new();
    for line in output.lines() {
        let Some((slug, label)) = line.trim().split_once(char::is_whitespace) else {
            continue;
        };
        let Some((family, effort)) = slug.rsplit_once('-') else {
            continue;
        };
        if !family.starts_with("gemini-")
            || !family
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-')
            || !matches!(effort, "low" | "medium" | "high" | "xhigh")
        {
            continue;
        }
        let id = format!("agy:{family}");
        let index = rows.iter().position(|r| r.id == id).unwrap_or_else(|| {
            let name = label.split(" (").next().unwrap_or(label).trim();
            rows.push(Choice {
                id,
                label: if name.starts_with("Gemini ") {
                    name.to_owned()
                } else {
                    family.to_owned()
                },
                efforts: vec![],
            });
            rows.len() - 1
        });
        let levels = &mut rows[index].efforts;
        if !levels.iter().any(|e| e == effort) {
            levels.push(effort.to_owned());
        }
    }
    for row in &mut rows {
        row.efforts.sort_by_key(|s| match &**s {
            "low" => 0,
            "medium" => 1,
            "high" => 2,
            _ => 3,
        });
    }
    rows
}

pub(super) struct Gemini {
    exe: PathBuf,
    pub(super) history: Option<gemini_history::History>,
    cached: Mutex<Vec<Choice>>,
    child: Arc<Mutex<Option<Arc<Bridge>>>>,
    touched: Arc<Mutex<std::time::Instant>>,
    start: async_lock::Mutex<()>,
    opening: async_lock::Mutex<()>,
    configure: async_lock::Mutex<()>,
}

fn command(exe: &Path) -> Command {
    let mut cmd = Command::new(exe);
    cmd.env_remove("CODEX_GPUI_ACP").env_remove("CODEX_LITE_AGENT");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.stderr(Stdio::null());
    cmd
}

// Defaults for the optional ACP child only. Preserve inherited runtime settings.
#[cfg(any(windows, test))]
fn tune_agent(cmd: &mut Command, configured: impl Fn(&str) -> bool) {
    if configured("CODEX_LITE_KEEP_AGY_RUNTIME") { return; }
    for (name, value) in [("GOGC", "45"), ("GOMEMLIMIT", "80MiB")] {
        if !configured(name) { cmd.env(name, value); }
    }
}

pub(super) fn prefix(id: &mut Value) {
    if let Some(raw) = id.as_str() {
        *id = format!("agy:{raw}").into();
    }
}

fn namespace(params: &mut Value) {
    if let Some(id) = params.get_mut("threadId") {
        prefix(id);
    }
    if let Some(thread) = params.get_mut("thread") {
        prefix(&mut thread["id"]);
        prefix(&mut thread["model"]);
    }
}

fn confirmed(reply: &Value, key: &str, expected: &str) -> bool {
    reply["configOptions"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|opt| opt["id"] == key && opt["currentValue"] == expected)
}

impl Bridge {
    pub fn standalone_gemini(exe: PathBuf) -> Result<(Self, Receiver<Event>)> {
        anyhow::ensure!(exe.is_file(), "Antigravity unavailable");
        let (sink, events) = Sink::new();
        let mut b = Self::new(Box::new(Lines(Box::new(std::io::sink()))), sink, None, true);
        b.sleeping = Some(Default::default());
        b.enable_gemini(exe);
        Ok((b, events))
    }
    pub async fn gemini_preview(&self, id: &str, cursor: Option<&str>) -> Result<Thread> {
        let g = self.gemini.as_ref().context("no catalog")?;
        let h = g.history.clone().context("no history")?;
        let standalone = self.acp;
        if cursor.is_none()
            && (self.gemini_child().is_some() || (standalone && self.sleeping.is_none()))
        {
            anyhow::bail!("live session")
        }
        let sid = id.strip_prefix("agy:").unwrap_or(id).to_string();
        let before = cursor.map(str::to_owned);
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.try_send(h.preview(&sid, before.as_deref(), standalone));
        });
        rx.recv().await?
    }
    pub async fn search_gemini(&self, id: &str, query: &str) -> Result<Vec<String>> {
        let mut found = vec![];
        let mut before = None;
        let query = query.to_lowercase();
        loop {
            let t = self.gemini_preview(id, before.as_deref()).await?;
            for turn in t.turns {
                if turn.items.iter().any(|item|match item{
                   ThreadItem::UserMessage{content,..}=>content.iter().any(|v| matches!(v,UserInput::Text{text} if text.to_lowercase().contains(&query))),
                   ThreadItem::AgentMessage{text,..}=>text.to_lowercase().contains(&query),
                   _=>false,
                }){found.push(turn.id);}
            }
            if t.older_cursor.is_none() || found.len() >= 250 {
                break;
            }
            before = t.older_cursor;
        }
        Ok(found)
    }
    pub async fn warm_gemini(&self, id: &str) -> Result<()> {
        let g = self.gemini.as_ref().context("Gemini unavailable")?;
        if self.acp && self.sleeping.is_none() {
            return Ok(());
        }
        let child = self.start_gemini(g).await?;
        if id.is_empty() {
            // A submit may already be waiting for the same ACP initialize. It has
            // not reached the call table yet. Never queue a list ahead of it.
            if g.opening.try_lock().is_none() {
                return Ok(());
            }
            // Scope the query to an unused path, never enumerate the user's other chats.
            // No draft, session/new, or workspace content is sent. Don't await this on
            // the submit path; agents without list support still start normally.
            let cwd = std::env::temp_dir().join(format!("lite-warm-{}", std::process::id()));
            let _ = child.request_inner::<_, Value>("lite/prime", json!({"cwd":cwd})).await;
        } else if self.acp || belongs(id) {
            let _guard = g.configure.lock().await;
            let _: Value = child
                .request_inner(
                    "lite/ensure",
                    json!({"threadId":id.strip_prefix("agy:").unwrap_or(id)}),
                )
                .await?;
        }
        Ok(())
    }

    pub fn enable_gemini(&mut self, exe: PathBuf) {
        if exe.is_absolute() && exe.is_file() {
            let history = gemini_history::History::local();
            if self.acp
                && let Some(h) = &history
            {
                self.backend.lock().enable_history(h.clone());
            }
            self.gemini = Some(Box::new(Gemini {
                history,
                exe,
                cached: Default::default(),
                child: Default::default(),
                touched: Arc::new(Mutex::new(std::time::Instant::now())),
                start: async_lock::Mutex::new(()),
                opening: async_lock::Mutex::new(()),
                configure: async_lock::Mutex::new(()),
            }));
        }
    }
    pub fn gemini_models(&self) -> Option<Vec<Choice>> {
        self.gemini.as_ref().map(|g| g.cached.lock().clone())
    }
    /// Off the UI thread, on picker open or when Gemini is the user's default.
    pub fn discover_gemini(&self) -> Vec<Choice> {
        let Some(g) = &self.gemini else { return vec![] };
        let cache = g
            .exe
            .parent()
            .and_then(Path::parent)
            .and_then(Path::parent)
            .map(|p| p.join("CodexLite/agy-models.json"));
        if let Some(path) = &cache
            && let Ok(m) = path.metadata()
            && m.len() < 65536
            && m.modified().is_ok_and(|v| {
                v.elapsed().is_ok_and(|t| t.as_secs() < 86400)
                    && g.exe
                        .metadata()
                        .and_then(|f| f.modified())
                        .is_ok_and(|stamp| stamp <= v)
            })
            && let Ok(bytes) = std::fs::read(path)
            && let Ok(rows) = serde_json::from_slice::<Vec<Choice>>(&bytes)
            && !rows.is_empty()
            && rows.iter().all(|m| m.id.starts_with("agy:gemini-"))
        {
            *g.cached.lock() = rows.clone();
            return rows;
        }
        let Ok(mut cmd) = command(&g.exe)
            .arg("models")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
        else {
            return vec![];
        };
        let mut stdout = cmd.stdout.take().expect("piped output");
        let reader = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = stdout.by_ref().take(256 * 1024).read_to_end(&mut bytes);
            bytes
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
        let ok = loop {
            match cmd.try_wait() {
                Ok(Some(status)) => break status.success(),
                Ok(None) if std::time::Instant::now() < deadline => {
                    std::thread::sleep(std::time::Duration::from_millis(40))
                }
                _ => {
                    let _ = cmd.kill();
                    let _ = cmd.wait();
                    break false;
                }
            }
        };
        if ok && let Ok(bytes) = reader.join() {
            let rows = parse_models(&String::from_utf8_lossy(&bytes));
            if !rows.is_empty()
                && let Some(path) = cache
                && let Ok(bytes) = serde_json::to_vec(&rows)
            {
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let _ = std::fs::write(path, bytes);
            }
            *g.cached.lock() = rows.clone();
            return rows;
        }
        vec![]
    }

    async fn start_gemini(&self, g: &Gemini) -> Result<Arc<Bridge>> {
        let _guard = g.start.lock().await;
        *g.touched.lock() = std::time::Instant::now();
        if let Some(child) = g
            .child
            .lock()
            .clone()
            .filter(|b| b.pending.lock().is_some())
        {
            return Ok(child);
        }
        let mut cmd = command(&g.exe);
        cmd.arg("acp");
        #[cfg(windows)]
        tune_agent(&mut cmd, |name| std::env::var_os(name).is_some());
        let (child, events) = Bridge::spawn_acp(cmd)?;
        if let Some(h) = &g.history {
            child.backend.lock().enable_history(h.clone());
        }
        let sink = Sink {
            pending: self.pending.clone(),
            events: self.event_subscribers.clone(),
            subscribers: self.subscribers.clone(),
        };
        let standalone = self.acp;
        let touch = g.touched.clone();
        std::thread::spawn(move || {
            while let Ok(mut event) = events.recv_blocking() {
                *touch.lock() = std::time::Instant::now();
                match &mut event {
                    Event::Request { id, params, .. } => {
                        *id = format!("agy:{id}").into();
                        if !standalone {
                            namespace(params);
                        }
                    }
                    Event::Notification { params, .. } => {
                        if !standalone {
                            namespace(params)
                        }
                    }
                    Event::Closed => break,
                }
                sink.event(event)
            }
        });
        let init = json!({"clientInfo":{"name":"codex-lite","version":env!("CARGO_PKG_VERSION")}});
        child.request_inner::<_, Value>("initialize", init).await?;
        let child = Arc::new(child);
        *g.child.lock() = Some(child.clone());
        let delay = deferred::delay();
        if !delay.is_zero() {
            let session = Arc::downgrade(&g.child);
            let current = Arc::downgrade(&child);
            let touch = g.touched.clone();
            std::thread::spawn(move || {
                loop {
                    let wait = delay.saturating_sub(touch.lock().elapsed());
                    std::thread::sleep(wait.max(std::time::Duration::from_secs(1)));
                    let Some(slot) = session.upgrade() else { break };
                    let mut slot = slot.lock();
                    let Some(b) = slot.as_ref() else { break };
                    if !std::ptr::eq(current.as_ptr(), Arc::as_ptr(b)) {
                        break;
                    }
                    if touch.lock().elapsed() >= delay
                        && Arc::strong_count(b) == 1
                        && b.backend.lock().inactive()
                    {
                        slot.take();
                        break;
                    }
                }
            });
        }
        Ok(child)
    }

    /// Only on an explicit folder selection. Keep existing model/effort choices.
    pub async fn import_gemini(&self, dir: &Path) -> Result<usize> {
        let g = self
            .gemini
            .as_ref()
            .context("Antigravity CLI がありません")?;
        let index = g
            .history
            .as_ref()
            .context("Gemini の履歴フォルダーを利用できません")?;
        let live = if self.acp && self.sleeping.is_none() {
            None
        } else {
            Some(self.start_gemini(g).await?)
        };
        let child = live.as_deref().unwrap_or(self);
        let mut params = json!({"cwd":dir});
        let mut records = vec![];
        let mut cursors = std::collections::HashSet::new();
        loop {
            let result: Value = child.request_inner("lite/list", &params).await?;
            let rows = result["sessions"]
                .as_array()
                .context("Gemini の一覧を取得できませんでした")?;
            for row in rows {
                let Some(cwd) = row["cwd"].as_str() else {
                    continue;
                };
                if Path::new(cwd) != dir
                    && !(cfg!(windows)
                        && cwd
                            .replace('/', "\\")
                            .eq_ignore_ascii_case(&dir.to_string_lossy().replace('/', "\\")))
                {
                    continue;
                }
                let updated = row["updatedAt"]
                    .as_str()
                    .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                    .map_or(0, |v| v.timestamp());
                let title = row["title"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("Gemini");
                records.push(json!({"id":row["sessionId"],"cwd":dir,"preview":title,"updatedAt":updated,"createdAt":updated}));
            }
            let Some(cursor) = result["nextCursor"].as_str().filter(|s| !s.is_empty()) else {
                break;
            };
            anyhow::ensure!(
                cursors.insert(cursor.to_owned()),
                "Gemini の一覧取得が進みません"
            );
            params["cursor"] = cursor.into();
        }
        index.save(&records, true)
    }

    pub(super) fn gemini_child(&self) -> Option<Arc<Bridge>> {
        self.gemini.as_ref()?.child.lock().clone()
    }

    pub(super) async fn gemini_request(&self, method: &str, mut msg: Value) -> Result<Value> {
        let g = self
            .gemini
            .as_ref()
            .context("Antigravity が利用できません。agy login を確認してください")?;
        let p = &mut msg["params"];
        if method == "thread/start" {
            // Only serialize startup, which already takes the process start lock.
            // Do not block the next submit on a network round trip.
            let opening = g.opening.lock().await;
            let live = if self.acp && self.sleeping.is_none() {
                None
            } else {
                Some(self.start_gemini(g).await?)
            };
            let child = live.as_deref().unwrap_or(self);
            drop(opening);
            let mut result: Value = child.request_inner(method, json!({"cwd":p["cwd"]})).await?;
            result["thread"]["model"] = p["model"].clone();
            if !self.acp {
                result["thread"]["id"] = format!(
                    "agy:{}",
                    result["thread"]["id"]
                        .as_str()
                        .context("Missing session ID")?
                )
                .into();
            }
            result["model"] = p["model"].clone();
            result["thread"]["reasoningEffort"] = p["effort"].clone();
            return Ok(result);
        }
        let live = if self.acp && self.sleeping.is_none() {
            None
        } else if matches!(method, "thread/read" | "thread/resume" | "turn/start") {
            Some(self.start_gemini(g).await?)
        } else {
            Some(
                self.gemini_child()
                    .context("この Gemini セッションは終了しています")?,
            )
        };
        let child = live.as_deref().unwrap_or(self);
        let id = p["threadId"]
            .as_str()
            .and_then(|id| {
                if self.acp {
                    Some(id)
                } else {
                    id.strip_prefix("agy:")
                }
            })
            .context("Gemini の新しい会話を開始してください")?
            .to_owned();
        p["threadId"] = id.clone().into();
        if method == "turn/start" {
            let _lock = g.configure.lock().await;
            let saved: Value = child
                .request_inner("lite/ensure", json!({"threadId":id}))
                .await?;
            if self.acp && !p["model"].as_str().is_some_and(belongs) {
                return child.request_message(method, msg).await;
            }
            if p["model"] == "agy:gemini-restore" {
                let model = saved["thread"]["model"]
                    .as_str()
                    .filter(|m| m.starts_with("gemini-"))
                    .context("Gemini のモデルを選択してください")?;
                p["model"] = format!("agy:{model}").into();
                p["effort"] = saved["thread"]["reasoningEffort"].clone();
            }
            let model = p["model"]
                .as_str()
                .and_then(|m| m.strip_prefix("agy:"))
                .context("Gemini モデルを選択してください")?;
            let effort = p["effort"].as_str().unwrap_or("medium");
            // Do not prompt a default model if either selection is unavailable.
            for (key, value) in [("model", model), ("thought_level", effort)] {
                let reply: Value = child
                    .request_inner(
                        "lite/config",
                        json!({"sessionId":id,"configId":key,"value":value}),
                    )
                    .await?;
                anyhow::ensure!(
                    confirmed(&reply, key, value) && confirmed(&reply, "model", model),
                    "Gemini のモデルまたは推論強度を確認できないため、送信を中止しました"
                );
            }
            return child.request_message(method, msg).await;
        }
        let mut result: Value = child.request_message(method, msg).await?;
        if !self.acp {
            namespace(&mut result);
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn runtime_defaults_respect_existing_limits_and_opt_out() {
        let mut agent = Command::new("agy");
        tune_agent(&mut agent, |name| name == "GOMEMLIMIT");
        let vars = agent.get_envs().collect::<Vec<_>>();
        assert_eq!(vars.len(), 1);
        assert_eq!(vars[0].0, "GOGC");
        assert_eq!(vars[0].1.unwrap(), "45");
        let mut keep = Command::new("agy");
        tune_agent(&mut keep, |name| name == "CODEX_LITE_KEEP_AGY_RUNTIME");
        assert_eq!(keep.get_envs().count(), 0);
    }
    #[test]
    fn catalog_is_grouped_and_sorted() {
        let rows = parse_models(
            "gemini-helium-high\tGemini Helium (High)\ngemini-helium-low Gemini Helium (Low)\ngemini-helium-low duplicate\ngemini-4-hydrogen-xhigh Gemini Hydrogen (Extra High)\nother-low Other (Low)",
        );
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].label, "Gemini Helium");
        assert_eq!(rows[0].efforts, ["low", "high"]);
        assert_eq!(rows[1].id, "agy:gemini-4-hydrogen");
    }
    #[test]
    fn only_confirmed_config_counts() {
        let r = json!({"configOptions":[{"id":"model","currentValue":"gemini-helium"}]});
        assert!(confirmed(&r, "model", "gemini-helium"));
        assert!(!confirmed(&r, "thought_level", "medium"));
        assert!(!confirmed(&r, "model", "gemini-4-hydrogen"));
    }
}
