//! Read only the local agy CLI index. Never open transcript databases or launch
//! an agent to populate the sidebar. A missing/incompatible schema falls back
//! to Lite's own index and the explicit ACP folder import.
use super::*;
use rusqlite::{Connection, OpenFlags};
use std::collections::HashSet;
use std::time::Duration;

#[derive(Clone)]
pub(super) struct Catalog {
    pub(super) root: PathBuf,
    // The ACP backend and the sidebar share this routing information. Never
    // write discovered sessions into the user's Lite index just by listing them.
    sessions: Arc<Mutex<HashMap<String, Entry>>>,
    snapshot: Arc<Mutex<Option<([u128; 3], HashSet<String>)>>>,
}
struct Entry {
    cwd: PathBuf,
    title: String,
    updated: i64,
}

impl Entry {
    fn header(&self, id: &str) -> Value {
        header(&json!({"id":id, "cwd":self.cwd, "preview":self.title,
            "updatedAt":self.updated, "createdAt":self.updated}))
    }
}

impl Catalog {
    pub(super) fn new(root: PathBuf) -> Self {
        Self {
            root,
            sessions: Default::default(),
            snapshot: Default::default(),
        }
    }

    pub(super) fn find(&self, id: &str) -> Option<Value> {
        self.sessions.lock().get(id).map(|row| row.header(id))
    }

    pub(super) fn extend(&self, rows: &mut HashMap<String, Value>) {
        // Writers may only touch the WAL. Directory changes also invalidate deletions.
        let times = [
            "conversation_summaries.db",
            "conversation_summaries.db-wal",
            "conversations",
        ]
        .map(|p| crate::deferred::stamp(&self.root.join(p)));
        let mut snapshot = self.snapshot.lock();
        if snapshot.as_ref().is_none_or(|(last, _)| *last != times) {
            let Ok((entries, archived)) = self.scan() else {
                *snapshot = None;
                self.sessions.lock().clear();
                return;
            };
            *self.sessions.lock() = entries;
            *snapshot = Some((times, archived));
        }
        for id in &snapshot.as_ref().unwrap().1 {
            rows.remove(id);
        }
        let entries = self.sessions.lock();
        for (id, entry) in entries.iter() {
            if let Some(row) = rows.get_mut(id) {
                if row["updatedAt"].as_i64().unwrap_or(0) < entry.updated {
                    row["updatedAt"] = entry.updated.into();
                }
            } else {
                rows.insert(id.clone(), entry.header(id));
            }
        }
    }

    fn scan(&self) -> Result<(HashMap<String, Entry>, HashSet<String>)> {
        let file = self.root.join("conversation_summaries.db");
        let db = Connection::open_with_flags(
            file,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        db.busy_timeout(Duration::ZERO)?;
        db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")?;
        // A shared summary DB may also contain conversations from the IDE.
        let available = std::fs::read_dir(self.root.join("conversations"))?
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                let id = name.strip_suffix(".db")?;
                (uuid::Uuid::parse_str(id).is_ok() && e.file_type().ok()?.is_file())
                    .then(|| id.to_owned())
            })
            .collect::<HashSet<_>>();
        let mut archived = HashSet::new();
        if db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='conversations_fts' AND type='table')", [], |r|r.get::<_,bool>(0))? {
            let mut stmt = db.prepare(
                "SELECT DISTINCT conversation_id FROM conversations_fts WHERE archived = 1",
            )?;
            for id in stmt.query_map([], |row| row.get::<_, String>(0))? {
                archived.insert(id?);
            }
        }
        let mut stmt = db.prepare(
            "SELECT conversation_id, workspace_uris,
                    substr(coalesce(nullif(trim(title), ''), preview, ''),1,256),
                    CAST(strftime('%s',last_modified_time) AS INTEGER)
             FROM conversation_summaries
             WHERE app_data_dir = 'antigravity-cli' AND step_count > 0
               AND nesting_depth = 0 AND coalesce(parent_conversation_id,'') = ''",
        )?;
        let records = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })?;
        let mut entries = HashMap::new();
        for record in records {
            let Ok((id, uris, title, updated)) = record else {
                continue;
            };
            if !available.contains(&id) || archived.contains(&id) {
                continue;
            }
            let Some(cwd) = workspace(&uris) else {
                continue;
            };
            let title = caption(&title);
            entries.insert(
                id,
                Entry {
                    cwd,
                    updated,
                    title: if title.is_empty() {
                        "Gemini".into()
                    } else {
                        title
                    },
                },
            );
        }
        Ok((entries, archived))
    }
}

fn workspace(raw: &str) -> Option<PathBuf> {
    let uris: Vec<String> = serde_json::from_str(raw).ok()?;
    let url = url::Url::parse(uris.first()?).ok()?;
    if url.scheme() != "file"
        || url.host_str().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let path = url.to_file_path().ok()?;
    if !path.is_absolute() || path.to_string_lossy().contains('\0') {
        return None;
    }
    #[cfg(windows)]
    if !matches!(path.components().next(),Some(std::path::Component::Prefix(p)) if matches!(p.kind(),std::path::Prefix::Disk(_)))
    {
        return None;
    }
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn cli_catalog_is_read_only_scoped_and_keeps_lite_settings() -> Result<()> {
        let root = std::env::temp_dir().join(format!("lite-index-{}", uuid::Uuid::new_v4()));
        let db_path = root.join("conversation_summaries.db");
        let dir = root.join("conversations");
        fs::create_dir_all(&dir)?;
        let cwd = root.join("例 one #1");
        let uri = url::Url::from_directory_path(&cwd).unwrap();
        let workspaces = json!([uri.as_str()]).to_string();
        let db = Connection::open(&db_path)?;
        db.execute_batch(
            "CREATE TABLE conversation_summaries (
            conversation_id TEXT, workspace_uris TEXT, title TEXT, preview TEXT,
            last_modified_time DATETIME, app_data_dir TEXT, step_count INTEGER,
            nesting_depth INTEGER, parent_conversation_id TEXT);
            CREATE VIRTUAL TABLE conversations_fts USING fts5(
                conversation_id UNINDEXED, archived UNINDEXED, title);",
        )?;
        let mut ids = vec![];
        for n in 0..8 {
            let id = uuid::Uuid::new_v4().to_string();
            if n != 5 {
                fs::write(dir.join(format!("{id}.db")), b"never parsed")?;
            }
            db.execute(
                "INSERT INTO conversation_summaries VALUES(?1,?2,?3,'fallback',
                '2026-12-21 07:52:15.8799177+00:00',?4,?5,?6,'')",
                rusqlite::params![
                    id,
                    if n == 3 { "bad" } else { &workspaces },
                    if n == 0 { "" } else { "test" },
                    if n == 1 {
                        "antigravity"
                    } else {
                        "antigravity-cli"
                    },
                    if n == 2 { 0 } else { 5 },
                    if n == 4 { 1 } else { 0 }
                ],
            )?;
            if n == 6 {
                db.execute(
                    "INSERT INTO conversations_fts VALUES(?1,1,'archived')",
                    [&id],
                )?;
            }
            ids.push(id);
        }
        drop(db);
        let bytes = fs::read(&db_path)?;
        let h = History(root.join("lite"), Some(Catalog::new(root.clone())));
        let backend = h.clone();
        let mut sidebar = vec![];
        h.merge(&mut sidebar, false);
        assert_eq!(sidebar.len(), 2);
        assert!(!h.path().exists());
        let first = backend.find(&ids[0])?.unwrap();
        assert_eq!(first["preview"], "fallback");
        assert_eq!(Path::new(first["cwd"].as_str().unwrap()), cwd);
        assert_eq!(first["updatedAt"], 1797839535_i64);
        assert!(first["turns"].as_array().unwrap().is_empty());
        for id in &ids[1..7] {
            assert!(backend.find(id)?.is_none());
        }
        let mut row = first;
        row["model"] = "gemini-4-hydrogen".into();
        row["reasoningEffort"] = "low".into();
        row["updatedAt"] = 1.into();
        h.save(&[row], false)?;
        sidebar.clear();
        h.merge(&mut sidebar, false);
        let entry = sidebar
            .iter()
            .find(|t| t.id == format!("agy:{}", ids[0]))
            .unwrap();
        assert_eq!(entry.model.as_deref(), Some("agy:gemini-4-hydrogen"));
        assert_eq!(entry.reasoning_effort.as_deref(), Some("low"));
        assert_eq!(entry.updated_at, 1797839535);
        assert_eq!(sidebar.len(), 2);
        fs::remove_file(dir.join(format!("{}.db", ids[7])))?;
        sidebar.clear();
        h.merge(&mut sidebar, true);
        assert_eq!(sidebar.len(), 1);
        assert_eq!(sidebar[0].id, ids[0]);
        assert!(backend.find(&ids[7])?.is_none());
        assert_eq!(fs::read(&db_path)?, bytes);
        fs::write(&db_path, b"unknown format")?;
        sidebar.clear();
        h.merge(&mut sidebar, false);
        assert_eq!(sidebar.len(), 1);
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn skip_remote_or_malformed_workspaces() {
        for raw in [
            r#"["file://untrusted/share"]"#,
            r#"["https://example.org/project"]"#,
            "[]",
            "{",
            r#"["file:///C:/bad%00path"]"#,
        ] {
            assert!(workspace(raw).is_none());
        }
    }
}
