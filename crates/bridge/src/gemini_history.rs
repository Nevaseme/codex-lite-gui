//! Antigravity owns the transcript. Lite stores only sidebar metadata, never
//! tool output, credentials, images, or a second copy of the conversation.
use super::*;
use crate::gemini::prefix;
use std::fs::{self, File, OpenOptions};

#[derive(Clone)]
pub(super) struct History(PathBuf, Option<catalog::Catalog>);

#[path = "gemini_catalog.rs"]
mod catalog;
#[path="gemini_preview.rs"]
mod preview;

pub(super) fn caption(text: &str) -> String {
    let text = text
        .strip_prefix("以下は参考用の過去の会話です。")
        .and_then(|s| s.rsplit_once("--- 引用終了 ---\n\n今回の依頼\n"))
        .map_or(text, |(_, question)| question);
    text.trim()
        .lines()
        .next()
        .unwrap_or_default()
        .chars()
        .take(96)
        .collect()
}

pub(super) fn header(t: &Value) -> Value {
    json!({"id":t["id"],"cwd":t["cwd"],"model":t["model"],"reasoningEffort":t["reasoningEffort"],
      "preview":caption(t["preview"].as_str().unwrap_or_default()),"name":null,
      "modelProvider":"Antigravity","createdAt":t["createdAt"],"updatedAt":t["updatedAt"],
      "status":{"type":"idle"},"turns":[]})
}

fn valid(row: &Value) -> bool {
    row["id"]
        .as_str()
        .is_some_and(|s| !s.is_empty() && s.len() <= 512 && !s.chars().any(char::is_control))
        && row["cwd"]
            .as_str()
            .is_some_and(|s| Path::new(s).is_absolute())
        && row["updatedAt"].is_i64()
        && row["createdAt"].is_i64()
}

impl History {
    #[cfg(test)]
    pub(super) fn fixture(dir: PathBuf) -> Self {
        Self(dir, None)
    }

    pub(super) fn local() -> Option<Self> {
        let root = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
        let catalog = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .filter(|p| cfg!(windows) && p.is_absolute())
            .map(|p| catalog::Catalog::new(p.join(".gemini/antigravity-cli")));
        root.is_absolute()
            .then(|| Self(root.join("CodexLite/Gemini"), catalog))
    }

    fn path(&self) -> PathBuf {
        self.0.join("session_index.jsonl")
    }

    fn rows(&self) -> std::io::Result<HashMap<String, Value>> {
        let mut entries = HashMap::new();
        let file = match File::open(self.path()) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(entries),
            Err(e) => return Err(e),
        };
        for line in BufReader::new(file).split(b'\n') {
            if let Ok(row) = serde_json::from_slice::<Value>(&line?)
                && valid(&row)
            {
                entries.insert(row["id"].as_str().unwrap().to_owned(), header(&row));
            }
        }
        Ok(entries)
    }

    pub(super) fn find(&self, id: &str) -> std::io::Result<Option<Value>> {
        Ok(self
            .rows()?
            .remove(id)
            .or_else(|| self.1.as_ref()?.find(id)))
    }

    pub(super) fn merge(&self, items: &mut Vec<Thread>, standalone: bool) {
        let mut present: std::collections::HashSet<String> =
            items.iter().map(|t| t.id.clone()).collect();
        let mut rows = self.rows().unwrap_or_default();
        if let Some(catalog) = &self.1 {
            catalog.extend(&mut rows);
        }
        for (_, mut row) in rows {
            if !standalone {
                prefix(&mut row["id"]);
                prefix(&mut row["model"]);
            }
            if let Ok(thread) = serde_json::from_value::<Thread>(row)
                && present.insert(thread.id.clone())
            {
                items.push(thread)
            }
        }
        items.sort_by_key(|t| std::cmp::Reverse(t.updated_at));
    }

    // Serialize writers across standalone and normal windows. A truncated
    // last line cannot swallow the next write. Compact via atomic replacement.
    pub(super) fn save(&self, headers: &[Value], only_new: bool) -> Result<usize> {
        if headers.is_empty() {
            return Ok(0);
        }
        fs::create_dir_all(&self.0)?;
        let guard = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.0.join("session_index.lock"))?;
        guard.lock()?;
        let mut known = if only_new {
            self.rows()?
        } else {
            HashMap::new()
        };
        let mut count = 0;
        let path = self.path();
        let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
        for row in headers.iter().filter(|r| valid(r)) {
            let key = row["id"].as_str().unwrap();
            if only_new && known.insert(key.to_owned(), Value::Null).is_some() {
                continue;
            }
            let mut line = vec![b'\n'];
            serde_json::to_writer(&mut line, &header(row))?;
            file.write_all(&line)?;
            count += 1;
        }
        let size = file.metadata()?.len();
        drop(file);
        if size > 2 * 1024 * 1024 && size % 1048576 < 2048 {
            let tmp = self.0.join("index.pending");
            let mut dest = File::create(&tmp)?;
            for row in self.rows()?.values() {
                serde_json::to_writer(&mut dest, row)?;
                dest.write_all(b"\n")?;
            }
            dest.sync_all()?;
            drop(dest);
            fs::rename(tmp, path)?;
        }
        Ok(count)
    }
}

/// Reconstruct display-only turns from session/load. Do not issue prompts,
/// emit live updates, re-run tools or revive any historical permission request.
pub(crate) struct Replay {
    pub(crate) thread: Value,
    next_user: bool,
}
impl Replay {
    pub(crate) fn new(thread: Value) -> Self {
        Self {
            thread,
            next_user: false,
        }
    }
    pub(crate) fn update(&mut self, u: &Value) {
        let role = match u["sessionUpdate"].as_str() {
            Some("user_message_chunk") => "userMessage",
            Some("agent_message_chunk") => "agentMessage",
            Some("tool_call" | "agent_thought_chunk") => {
                self.next_user = true;
                return;
            }
            _ => return,
        };
        let Some(s) = u["content"]["text"].as_str() else {
            return;
        };
        if u["content"]["type"] != "text" || s.is_empty() {
            return;
        }
        let sid = self.thread["id"].as_str().unwrap_or_default().to_owned();
        let turns = self.thread["turns"].as_array_mut().expect("header turns");
        if turns.is_empty() || (role == "userMessage" && self.next_user) {
            let id = format!("{sid}-turn-{}", turns.len() + 1);
            turns.push(json!({"id":id,"items":[],"status":"completed"}));
        }
        self.next_user = role != "userMessage";
        let turn = turns.last_mut().unwrap();
        let id = turn["id"].as_str().unwrap().to_owned();
        let items = turn["items"].as_array_mut().unwrap();
        if items.last().is_none_or(|i| i["type"] != role) {
            let id = format!("{id}-item-{}", items.len());
            items.push(if role == "userMessage" {
                json!({"type":role,"id":id,"content":[{"type":"text","text":""}]})
            } else {
                json!({"type":role,"id":id,"text":""})
            });
        }
        let item = items.last_mut().unwrap();
        let Value::String(text) = (if role == "userMessage" {
            &mut item["content"][0]["text"]
        } else {
            &mut item["text"]
        }) else {
            return;
        };
        text.push_str(s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(path: &Path) -> Value {
        json!({"id":"sid","preview":"hello\nprivate","model":"gemini-demo","reasoningEffort":"low",
        "cwd":path,"createdAt":1,"updatedAt":2,"turns":[{"private":"secret"}]})
    }
    #[test]
    fn metadata_survives_truncated_tail_and_merges_without_duplicates() {
        let root = std::env::temp_dir().join(format!("lite-history-{}", uuid::Uuid::new_v4()));
        let h = History::fixture(root.clone());
        let mut row = sample(&root);
        h.save(&[row.clone()], false).unwrap();
        let saved = fs::read_to_string(h.path()).unwrap();
        assert!(!saved.contains("private") && !saved.contains("secret"));
        OpenOptions::new()
            .append(true)
            .open(h.path())
            .unwrap()
            .write_all(b"\n{")
            .unwrap();
        row["updatedAt"] = json!(3);
        h.save(&[row.clone()], false).unwrap();
        assert_eq!(h.save(&[row], true).unwrap(), 0);
        let mut list = vec![];
        h.merge(&mut list, false);
        h.merge(&mut list, false);
        assert_eq!(list.len(), 1);
        assert_eq!((&*list[0].id, list[0].updated_at), ("agy:sid", 3));
        assert_eq!(list[0].model.as_deref(), Some("agy:gemini-demo"));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn replay_groups_chunks_and_rejects_tool_and_thought_text() {
        let mut r = Replay::new(header(&sample(&std::env::temp_dir())));
        for (kind, text) in [
            ("user_message_chunk", "a"),
            ("user_message_chunk", "b"),
            ("agent_thought_chunk", "secret"),
            ("tool_call", "secret"),
            ("agent_message_chunk", "c"),
            ("agent_message_chunk", "d"),
            ("user_message_chunk", "e"),
        ] {
            r.update(&json!({"sessionUpdate":kind,"content":{"type":"text","text":text}}));
        }
        assert!(!r.thread.to_string().contains("secret"));
        assert_eq!(r.thread["turns"][0]["items"][0]["content"][0]["text"], "ab");
        assert_eq!(r.thread["turns"][0]["items"][1]["text"], "cd");
        assert_eq!(
            serde_json::from_value::<Thread>(r.thread)
                .unwrap()
                .turns
                .len(),
            2
        );
    }
}
