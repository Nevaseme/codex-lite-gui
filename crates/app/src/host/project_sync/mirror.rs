//! Opt-in desktop projection for Codex versions with a separate, cached registry.
//! Never edit the CLI database. Do not touch a live desktop, a changed record,
//! a remote profile, an unknown schema or a ChatGPT-backed project.
use super::*;
use rusqlite::TransactionBehavior;
use std::os::windows::fs::OpenOptionsExt;
use ui::screens::sidebar::projects::ProjectSync;

const QUEUE: &str = ".codex-lite-project-queue.json";
const WAIT: &str = "公式版への反映を保留中です。公式版を完全終了すると自動で再試行します。";
const DB: &str = ".codex-global-state.sqlite";
const HOSTS: &str = "thread-project-membership-host-ids";
const KEYS: &[&str] = &[
    PROJECTS,
    ALIASES,
    ORDER,
    LINKS,
    UNASSIGNED,
    THREAD_ORDER,
    HOSTS,
];
const CONFLICT: &str = "公式版の登録内容が変わったため反映を保留しました";

fn snapshot(db: &Connection) -> Result<Value> {
    let mut state = json!({});
    let mut q = db.prepare("SELECT value FROM settings WHERE scope='global' AND key=?1")?;
    for key in KEYS {
        if let Some(raw) = q.query_row([key], |r| r.get::<_, String>(0)).optional()? {
            state[*key] = serde_json::from_str(&raw)?;
        }
    }
    ensure!(
        state[PROJECTS].is_object() && state[ALIASES].is_object(),
        "公式版の保存形式を確認できません"
    );
    Ok(state)
}

// App-server may send extended drive/UNC paths. Compare ordered roots without
// resolving symlinks, folding case, or collapsing relative path components.
fn same_roots(a: &Value, b: &Value) -> bool {
    fn spelling(path: &str) -> String {
        let path = path.replace('\\', "/");
        if let Some(unc) = path.strip_prefix("//?/UNC/") {
            return format!("//{unc}");
        }
        if let Some(drive) = path.strip_prefix("//?/")
            && drive.as_bytes().get(1..3) == Some(b":/")
        {
            return drive.to_owned();
        }
        path
    }
    let (Some(a), Some(b)) = (a.as_array(), b.as_array()) else {
        return false;
    };
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| match (x.as_str(), y.as_str()) {
                (Some(x), Some(y)) => spelling(x) == spelling(y),
                _ => false,
            })
}

fn change(state: &mut Value, host: &str, kind: &str, id: &str, input: &Value) -> Result<()> {
    if matches!(kind, "assign" | "unassign") {
        let thread = input["thread"]
            .as_str()
            .filter(|t| !t.is_empty() && !bridge::gemini::belongs(t))
            .context("Invalid thread")?;
        ensure!(state[HOSTS].is_null() || state[HOSTS].is_object(), CONFLICT);
        ensure!(state[LINKS].is_null() || state[LINKS].is_object(), CONFLICT);
        let prior = &state[LINKS][thread];
        ensure!(prior.is_null() || prior["projectKind"] == "local", CONFLICT);
        ensure!(
            state[HOSTS][thread].is_null() || state[HOSTS][thread] == "local",
            CONFLICT
        );
        if let Some(previous) = prior["projectId"].as_str().map(str::to_owned) {
            ensure!(
                state[PROJECTS][&previous]["chatGptBacking"].is_null()
                    && !previous.starts_with("g-p-"),
                CONFLICT
            );
            if let Some(ids) = state
                .get_mut(THREAD_ORDER)
                .and_then(|o| o.get_mut(&previous))
                .and_then(|entry| entry.get_mut("threadIds"))
                .and_then(Value::as_array_mut)
            {
                ids.retain(|v| v != thread);
            }
        }
        if kind == "unassign" {
            if let Some(links) = state[LINKS].as_object_mut() {
                links.remove(thread);
            }
            if let Some(hosts) = state[HOSTS].as_object_mut() {
                hosts.remove(thread);
            }
            if state[UNASSIGNED].is_null() {
                state[UNASSIGNED] = json!([]);
            }
            let ids = state[UNASSIGNED].as_array_mut().context(CONFLICT)?;
            if !ids.iter().any(|v| v == thread) {
                ids.push(thread.into());
            }
            return Ok(());
        }
    }
    ensure!(!id.is_empty(), "Missing project id");
    let map = state[ALIASES][host]
        .as_object()
        .context("現在のPCの対応表がありません")?;
    let mut matching = map.iter().filter(|(_, v)| **v == id);
    let legacy = matching.next().map(|(k, _)| k.clone());
    ensure!(matching.next().is_none(), CONFLICT);
    let key = legacy.as_deref().unwrap_or(id);
    let old = &state[PROJECTS][key];
    ensure!(
        !key.starts_with("g-p-")
            && old["chatGptBacking"].is_null()
            && old["chatGptBackingCreation"].is_null(),
        "ChatGPT 連携プロジェクトは公式版で操作してください"
    );
    if kind != "create" {
        ensure!(
            old["id"] == key && legacy.is_some(),
            "公式側の登録が見つかりません"
        );
    }
    match kind {
        "create" | "edit" | "delete" => {
            if kind == "create" {
                ensure!(old.is_null() && legacy.is_none(), CONFLICT);
            } else {
                let base = &input["base"];
                ensure!(
                    old["name"] == base["name"] && same_roots(&old["rootPaths"], &paths(base)?),
                    CONFLICT
                );
            }
            if kind == "delete" {
                // Keep the legacy->server tombstone. Never touch files, rollouts or other projects.
                state[PROJECTS].as_object_mut().unwrap().remove(key);
                if let Some(ids) = state[ORDER].as_array_mut() {
                    ids.retain(|v| v != key);
                }
                if let Some(orders) = state[THREAD_ORDER].as_object_mut() {
                    orders.remove(key);
                }
                let mut removed = Vec::new();
                if let Some(links) = state[LINKS].as_object_mut() {
                    links.retain(|thread, a| {
                        if a["projectKind"] != "local" || a["projectId"] != key {
                            return true;
                        }
                        removed.push(thread.clone());
                        false
                    });
                }
                if let Some(hosts) = state[HOSTS].as_object_mut() {
                    for thread in removed {
                        hosts.remove(&thread);
                    }
                }
            } else {
                let row = &input["project"];
                ensure!(
                    row["id"] == id && row["name"].is_string(),
                    "Invalid project"
                );
                let roots = paths(row)?;
                let updated = row["updatedAt"]
                    .as_i64()
                    .context("Missing updatedAt")?
                    .saturating_mul(1000);
                if kind == "create" {
                    state[ALIASES][host][id] = id.into();
                    state[PROJECTS][key] = json!({"id":key,"createdAt":row["createdAt"].as_i64().unwrap_or_default().saturating_mul(1000)});
                    if state[ORDER].is_null() {
                        state[ORDER] = json!([]);
                    }
                    state[ORDER]
                        .as_array_mut()
                        .context("Invalid order")?
                        .insert(0, id.into());
                }
                state[PROJECTS][key]["name"] = row["name"].clone();
                state[PROJECTS][key]["rootPaths"] = roots;
                state[PROJECTS][key]["updatedAt"] = updated.into();
            }
        }
        "move" => {
            let to = match input["before"].as_str() {
                None => None,
                Some(target) => Some(
                    map.iter()
                        .find(|(_, v)| **v == target)
                        .context(CONFLICT)?
                        .0
                        .clone(),
                ),
            };
            let ids = state[ORDER].as_array_mut().context("Invalid order")?;
            ids.retain(|v| v != key);
            let offset = match to {
                Some(t) => ids.iter().position(|v| *v == t).context(CONFLICT)?,
                None => ids.len(),
            };
            ids.insert(offset, key.into());
        }
        "order-chats" => {
            let rows = input["threadIds"].as_array().context(CONFLICT)?;
            ensure!(
                rows.iter().all(|v| v
                    .as_str()
                    .is_some_and(|s| !s.is_empty() && !bridge::gemini::belongs(s))),
                CONFLICT
            );
            ensure!(
                state[THREAD_ORDER].is_null() || state[THREAD_ORDER].is_object(),
                CONFLICT
            );
            ensure!(
                state[THREAD_ORDER][key].is_null() || state[THREAD_ORDER][key].is_object(),
                CONFLICT
            );
            state[THREAD_ORDER][key]["threadIds"] = input["threadIds"].clone();
        }
        "assign" => {
            let thread = input["thread"].as_str().context("Missing thread")?;
            ensure!(
                !thread.is_empty() && !bridge::gemini::belongs(thread),
                "Invalid thread"
            );
            let prior = &state[LINKS][thread];
            ensure!(prior.is_null() || prior["projectKind"] == "local", CONFLICT);
            if let Some(ids) = state[UNASSIGNED].as_array_mut() {
                ids.retain(|v| v != thread);
            }
            state[LINKS][thread] = json!({"projectKind":"local","projectId":key});
            state[HOSTS][thread] = json!("local");
        }
        _ => bail!("Unknown project change"),
    }
    Ok(())
}
fn paths(row: &Value) -> Result<Value> {
    let roots = row["roots"]
        .as_array()
        .context("Missing roots")?
        .iter()
        .map(|v| v["path"].as_str().context("Invalid root"))
        .collect::<Result<Vec<_>>>()?;
    Ok(json!(roots))
}

fn save(path: &Path, value: &Value) -> Result<()> {
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().context("Missing folder")?)?;
    serde_json::to_writer(&mut temp, value)?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    Ok(())
}

fn read_queue(home: &Path) -> Result<Value> {
    match fs::read(home.join(QUEUE)) {
        Ok(v) => Ok(serde_json::from_slice(&v)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(e) => Err(e.into()),
    }
}

// One reversible batch, even for successive edits to the same record.
fn enqueue(home: &Path, kind: &str, id: &str, input: &Value) -> Result<()> {
    let _lock = lock(home)?;
    let db = open(&home.join(DB))?.context("公式アプリの一覧がありません")?;
    let before = snapshot(&db)?;
    let mut plan = read_queue(home)?;
    let mut after = merged(&before, &plan)?;
    let scope = profile_key(&after, home)?.context("現在のPCの対応表がありません")?;
    change(&mut after, &scope, kind, id, input)?;
    for &key in KEYS {
        if before[key] != after[key] {
            plan[key] = json!({"before":before[key],"after":after[key]});
        } else {
            plan.as_object_mut().context("Invalid queue")?.remove(key);
        }
    }
    save(&home.join(QUEUE), &plan)
}

fn lock(home: &Path) -> Result<fs::File> {
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(home.join(".codex-lite-project-queue.lock"))?;
    file.lock()?;
    Ok(file)
}

fn merged(current: &Value, plan: &Value) -> Result<Value> {
    let mut out = current.clone();
    for (key, patch) in plan.as_object().context("Invalid queue")? {
        ensure!(
            KEYS.contains(&key.as_str())
                && patch.get("after").is_some_and(|v| {
                    if matches!(key.as_str(), ORDER | UNASSIGNED) {
                        v.is_array()
                    } else {
                        v.is_object()
                    }
                }),
            "Unsupported change"
        );
        let before = &patch["before"];
        let after = &patch["after"];
        if &current[key] == after {
            continue;
        }
        if &current[key] == before {
            out[key] = after.clone();
            continue;
        }
        // Two independent creates change both the host mapping and the order.
        // Merge only new mappings. Never guess which legacy id should own an
        // existing server id, even when project names or folders are identical.
        if key == ALIASES {
            for (host, entries) in after.as_object().context(CONFLICT)? {
                if before[host] == *entries {
                    continue;
                }
                ensure!(host.starts_with("local:"), CONFLICT);
                let dest = out[key][host].as_object_mut().context(CONFLICT)?;
                for (legacy, server) in entries.as_object().context(CONFLICT)? {
                    if before[host][legacy] == *server {
                        continue;
                    }
                    ensure!(
                        before[host][legacy].is_null() && server == legacy.as_str(),
                        CONFLICT
                    );
                    ensure!(dest.get(legacy).is_none_or(|id| id == server), CONFLICT);
                    ensure!(
                        !dest.iter().any(|(k, v)| k != legacy && v == server),
                        CONFLICT
                    );
                    dest.insert(legacy.clone(), server.clone());
                }
            }
        } else if key == ORDER {
            // Only a prefix of new local projects is safe to combine with
            // independent desktop changes. Concurrent reorders stay pending.
            let old = if before.is_null() {
                &[][..]
            } else {
                before.as_array().context(CONFLICT)?.as_slice()
            };
            let new = after.as_array().context(CONFLICT)?;
            let added = new.strip_suffix(old).context(CONFLICT)?;
            let now = current[key].as_array().context(CONFLICT)?;
            let mut combined = Vec::new();
            for entry in added {
                let id = entry.as_str().context(CONFLICT)?;
                ensure!(
                    plan[PROJECTS]["before"][id].is_null()
                        && plan[PROJECTS]["after"][id]["id"] == id,
                    CONFLICT
                );
                if !now.contains(entry) {
                    combined.push(entry.clone());
                }
            }
            combined.extend_from_slice(now);
            out[key] = Value::Array(combined);
        } else if matches!(key.as_str(), PROJECTS | LINKS | THREAD_ORDER | HOSTS)
            && current[key].is_object()
        {
            let mut ids = HashSet::new();
            for obj in [before, after].into_iter().filter_map(Value::as_object) {
                ids.extend(obj.keys());
            }
            for id in ids {
                if before[id] == after[id] || current[key][id] == after[id] {
                    continue;
                }
                ensure!(before[id] == current[key][id], CONFLICT);
                if let Some(row) = after.get(id) {
                    out[key][id] = row.clone();
                } else {
                    out[key].as_object_mut().unwrap().remove(id);
                }
            }
        } else {
            bail!(CONFLICT)
        }
    }
    // A project and its chat links are stored under different keys. A
    // concurrent edit to the other key must not leave a dangling assignment.
    for (id, entry) in plan[THREAD_ORDER]["after"]
        .as_object()
        .into_iter()
        .flatten()
    {
        if plan[THREAD_ORDER]["before"][id] != *entry {
            ensure!(out[PROJECTS][id]["id"] == id.as_str(), CONFLICT);
        }
    }
    for thread in plan[UNASSIGNED]["after"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if !plan[UNASSIGNED]["before"]
            .as_array()
            .is_some_and(|ids| ids.iter().any(|id| id == thread))
        {
            ensure!(out[LINKS][thread].is_null(), CONFLICT);
        }
    }
    let links = &plan[LINKS];
    for (thread, row) in out[LINKS].as_object().into_iter().flatten() {
        if row["projectKind"] != "local" {
            continue;
        }
        let Some(id) = row["projectId"].as_str() else {
            continue;
        };
        let deleted =
            plan[PROJECTS]["before"][id].is_object() && plan[PROJECTS]["after"][id].is_null();
        let assigned =
            links["after"][thread].is_object() && links["before"][thread] != links["after"][thread];
        ensure!(!deleted, CONFLICT);
        if assigned {
            ensure!(out[PROJECTS][id]["id"] == id, CONFLICT);
            ensure!(
                !out[UNASSIGNED]
                    .as_array()
                    .is_some_and(|ids| ids.iter().any(|v| v == thread)),
                CONFLICT
            );
        }
    }
    Ok(out)
}

fn apply(home: &Path, running: impl Fn() -> bool) -> Result<Option<&'static str>> {
    if !home.join(QUEUE).try_exists()? {
        return Ok(None);
    }
    let _lock = lock(home)?;
    let plan = read_queue(home)?;
    if plan == json!({}) {
        return Ok(None);
    }
    let path = home.join(DB);
    let wait = Some(WAIT);
    if running() {
        return Ok(wait);
    }
    // Only sharing and lock violations are transient. A missing database or
    // denied access needs a visible explanation, not an endless retry loop.
    match fs::OpenOptions::new().read(true).share_mode(0).open(&path) {
        Ok(file) => drop(file),
        Err(error) if matches!(error.raw_os_error(), Some(32 | 33)) => return Ok(wait),
        Err(error) => {
            return Err(error).context("公式版のプロジェクト保存先を開けませんでした");
        }
    }
    let mut db = Connection::open_with_flags(
        &path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    db.busy_timeout(Duration::from_millis(150))?;
    db.execute_batch("PRAGMA trusted_schema=OFF;PRAGMA synchronous=FULL")?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if running() {
        return Ok(wait);
    }
    ensure!(
        tx.query_row(
            "SELECT count(*)=0 FROM sqlite_schema WHERE type='trigger' AND tbl_name='settings'",
            [],
            |r| r.get::<_, bool>(0)
        )?,
        "Unknown desktop schema"
    );
    let current = snapshot(&tx)?;
    let next = merged(&current, &plan)?;
    if current != next {
        let dir = home.join("lite-project-backups");
        fs::create_dir_all(&dir)?;
        let backup = dir.join(format!("{}.json", crate::uuid_v4()));
        let mut receipt = json!({});
        for &key in KEYS {
            if current[key] != next[key] {
                receipt[key] = json!({"before":current[key],"after":next[key]});
            }
        }
        save(&backup, &receipt)?;
        for &key in KEYS {
            if current[key] != next[key] {
                tx.execute("INSERT INTO settings(scope,key,value) VALUES('global',?1,?2) ON CONFLICT(scope,key) DO UPDATE SET value=excluded.value",params![key,next[key].to_string()])?;
            }
        }
        ensure!(snapshot(&tx)? == next, CONFLICT);
        if running() {
            return Ok(wait);
        }
        tx.commit()?;
    }
    save(&home.join(QUEUE), &json!({}))?;
    Ok(Some(if current == next {
        "公式版のプロジェクト一覧にすでに反映されています"
    } else {
        "バックアップを保存し、公式版のプロジェクト一覧に反映しました"
    }))
}

impl LocalHost {
    fn mirror_enabled(&self) -> bool {
        self.settings.as_ref().is_some_and(|s| {
            s.read_all().get("lite-project-desktop-sync") == Some(&Value::Bool(true))
        })
    }
    pub(in crate::host) fn record_desktop(&self, kind: &str, id: &str, data: &Value) -> Result<()> {
        if self.mirror_enabled() {
            enqueue(&self.home, kind, id, data)
                .context("CLI に保存しましたが、公式の一覧への反映を登録できませんでした")?;
        }
        Ok(())
    }
    pub(in crate::host) fn reconcile_desktop(&self) -> (ProjectSync, Option<String>) {
        if !self.mirror_enabled() {
            return match fs::metadata(self.home.join(QUEUE)) {
                Ok(m) if m.len() > 2 => (
                    ProjectSync::Disabled,
                    Some("公式版への未反映の変更があります。設定で反映を停止しています。".into()),
                ),
                _ => (ProjectSync::Idle, None),
            };
        }
        match apply(&self.home, || {
            !self.mirror_enabled() || crate::resources::desktop_running()
        }) {
            Ok(Some(WAIT)) => (ProjectSync::Waiting, Some(WAIT.into())),
            Ok(status) => (ProjectSync::Idle, status.map(str::to_owned)),
            Err(e) => (
                ProjectSync::Blocked,
                Some(format!("公式版への反映を保留しました。{e}")),
            ),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compare_roots_preserves_order_and_rejects_ambiguous_aliases() {
        let mut state = json!({PROJECTS:{"old":{"id":"old","name":"A","rootPaths":[r"C:\a",r"\\host\share\b"]}},ALIASES:{"local":{"old":"p"}}});
        let input = json!({"base":{"name":"A","roots":[{"path":r"\\?\C:\a"},{"path":r"\\?\UNC\host\share\b"}]}});
        let mut changed = input.clone();
        changed["base"]["roots"].as_array_mut().unwrap().reverse();
        assert!(change(&mut state, "local", "delete", "p", &changed).is_err());
        state[ALIASES]["local"]["other"] = json!("p");
        assert!(change(&mut state, "local", "delete", "p", &input).is_err());
        state[ALIASES]["local"]
            .as_object_mut()
            .unwrap()
            .remove("other");
        change(&mut state, "local", "delete", "p", &input).unwrap();
        assert!(state[PROJECTS]["old"].is_null());
    }

    #[test]
    fn a_new_link_or_deleted_destination_blocks_the_entire_batch() {
        let old = json!({"a":{"id":"a","name":"A"}});
        let link = json!({"t":{"projectKind":"local","projectId":"a"}});
        let delete = json!({PROJECTS:{"before":old,"after":{}}});
        let assign = json!({LINKS:{"before":{},"after":link}});
        let current = json!({PROJECTS:old,LINKS:link});
        assert!(merged(&current, &delete).is_err());
        assert!(merged(&json!({PROJECTS:{},LINKS:{}}), &assign).is_err());
        assert!(merged(&json!({PROJECTS:old,LINKS:{},UNASSIGNED:["t"]}), &assign).is_err());
        assert_eq!(
            merged(&json!({PROJECTS:old,LINKS:{}}), &assign).unwrap()[LINKS],
            link
        );
    }

    #[test]
    fn missing_database_keeps_the_batch_without_creating_a_registry() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let home = tmp.path();
        let plan = json!({ORDER:{"before":["a","b"],"after":["b","a"]}});
        save(&home.join(QUEUE), &plan)?;
        assert_eq!(apply(home, || true)?, Some(WAIT));
        assert!(apply(home, || false).is_err());
        assert_eq!(read_queue(home)?, plan);
        assert!(!home.join(DB).exists());
        Ok(())
    }

    #[test]
    fn detach_and_order_preserve_unrelated_desktop_data() -> Result<()> {
        let mut state = json!({
            PROJECTS:{"old":{"id":"old","name":"A","rootPaths":["C:/a"]}},
            ALIASES:{"local":{"old":"a"}},
            LINKS:{"x":{"projectKind":"local","projectId":"old"}},
            HOSTS:{"x":"local","remote":"remote"},
            THREAD_ORDER:{"old":{"threadIds":["x","y"],"extra":42}}
        });
        change(&mut state, "local", "unassign", "", &json!({"thread":"x"}))?;
        assert_eq!(state[UNASSIGNED], json!(["x"]));
        assert!(state[LINKS]["x"].is_null());
        assert_eq!(state[HOSTS], json!({"remote":"remote"}));
        assert_eq!(state[THREAD_ORDER]["old"]["threadIds"], json!(["y"]));
        assert!(
            change(
                &mut state,
                "local",
                "unassign",
                "",
                &json!({"thread":"remote"})
            )
            .is_err()
        );
        change(&mut state, "local", "assign", "a", &json!({"thread":"x"}))?;
        change(
            &mut state,
            "local",
            "order-chats",
            "a",
            &json!({"threadIds":["y","x"]}),
        )?;
        assert_eq!(state[UNASSIGNED], json!([]));
        assert_eq!(state[LINKS]["x"]["projectId"], "old");
        assert_eq!(
            state[THREAD_ORDER]["old"],
            json!({"threadIds":["y","x"],"extra":42})
        );
        assert!(merged(&state, &json!({UNASSIGNED:{"before":[],"after":["x"]}})).is_err());
        Ok(())
    }

    #[test]
    fn independent_creates_survive_simultaneous_use_and_replay() -> Result<()> {
        let projects = json!({"old":{"id":"old"}});
        let before = json!({PROJECTS:projects, ORDER:["old"], ALIASES:{"local:h":{"old":"a"}}});
        let mut lite = before.clone();
        let mut official = before.clone();
        for (state, id) in [(&mut lite, "b"), (&mut official, "c")] {
            let row =
                json!({"id":id,"name":id,"createdAt":1,"updatedAt":1,"roots":[{"path":"C:/same"}]});
            change(state, "local:h", "create", id, &json!({"project":row}))?;
        }
        change(&mut lite, "local:h", "assign", "b", &json!({"thread":"t"}))?;
        let mut plan = json!({});
        for &k in KEYS {
            if before[k] != lite[k] {
                plan[k] = json!({"before":before[k],"after":lite[k]});
            }
        }
        let both = merged(&official, &plan)?;
        assert_eq!(both[ORDER], json!(["b", "c", "old"]));
        assert_eq!(both[ALIASES]["local:h"], json!({"old":"a","b":"b","c":"c"}));
        assert_eq!(both[LINKS]["t"]["projectId"], "b");
        assert_eq!(both[PROJECTS]["c"], official[PROJECTS]["c"]);
        assert_eq!(merged(&both, &plan)?, both);
        official[ALIASES]["local:h"]["collision"] = json!("b");
        assert!(merged(&official, &plan).is_err());
        Ok(())
    }

    #[test]
    fn delayed_changes_preserve_other_records_and_never_overwrite_conflicts() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let home = tmp.path();
        let path = home.join(DB);
        let scope = format!("local:{}", home.display());
        let db = Connection::open(&path)?;
        db.execute_batch("CREATE TABLE settings(scope TEXT NOT NULL,key TEXT NOT NULL,value TEXT NOT NULL,PRIMARY KEY(scope,key)) WITHOUT ROWID;
    INSERT INTO settings VALUES('other','local-projects','42')")?;
        for (key, value) in [
            (
                PROJECTS,
                json!({"legacy":{"id":"legacy","name":"A","rootPaths":["C:/a"]}}),
            ),
            (ORDER, json!(["legacy"])),
            (ALIASES, json!({scope:{"legacy":"a"}})),
            (UNASSIGNED, json!(["t"])),
        ] {
            db.execute(
                "INSERT INTO settings VALUES('global',?1,?2)",
                [key, &value.to_string()],
            )?;
        }
        let row = json!({"id":"b","name":"B","createdAt":1,"updatedAt":1,"roots":[{"path":"C:/b"},{"path":"C:/beta"}]});
        enqueue(home, "create", "b", &json!({"project":row}))?;
        enqueue(home, "move", "b", &json!({"before":null}))?;
        enqueue(home, "assign", "b", &json!({"thread":"t"}))?;
        assert!(apply(home, || true)?.unwrap().contains("保留"));
        assert!(apply(home, || false)?.unwrap().contains("保留"));
        assert!(snapshot(&db)?[PROJECTS]["b"].is_null());
        let pending = read_queue(home)?;
        drop(db);
        // The desktop can restart after the lock probe. Do not commit a
        // half-finished edit or remove the retry batch.
        let checks = std::cell::Cell::new(0);
        assert_eq!(
            apply(home, || {
                checks.set(checks.get() + 1);
                checks.get() == 2
            })?,
            Some(WAIT)
        );
        assert_eq!(read_queue(home)?, pending);
        assert!(snapshot(&Connection::open(&path)?)?[PROJECTS]["b"].is_null());
        assert!(apply(home, || false)?.unwrap().contains("保存"));
        assert!(apply(home, || false)?.is_none());
        // Simulate exit after SQLite commit but before clearing the queue.
        save(&home.join(QUEUE), &pending)?;
        assert!(apply(home, || false)?.unwrap().contains("すでに"));
        assert_eq!(read_queue(home)?, json!({}));
        let db = Connection::open(&path)?;
        let state = snapshot(&db)?;
        assert_eq!(state[ORDER], json!(["legacy", "b"]));
        assert_eq!(state[LINKS]["t"]["projectId"], "b");
        assert_eq!(state[UNASSIGNED], json!([]));
        assert_eq!(
            state[PROJECTS]["b"]["rootPaths"],
            json!(["C:/b", "C:/beta"])
        );
        assert_eq!(
            db.query_row("SELECT value FROM settings WHERE scope='other'", [], |r| {
                r.get::<_, String>(0)
            })?,
            "42"
        );
        assert_eq!(fs::read_dir(home.join("lite-project-backups"))?.count(), 1);
        let mut edited = row.clone();
        edited["name"] = json!("B2");
        enqueue(home, "edit", "b", &json!({"base":row,"project":edited}))?;
        let mut other = state[PROJECTS].clone();
        other["unrelated"] = json!({"id":"unrelated"});
        db.execute(
            "UPDATE settings SET value=?1 WHERE key='local-projects' AND scope='global'",
            [other.to_string()],
        )?;
        drop(db);
        apply(home, || false)?;
        let db = Connection::open(&path)?;
        let mut records = snapshot(&db)?[PROJECTS].clone();
        assert_eq!(records["unrelated"]["id"], "unrelated");
        assert_eq!(records["b"]["name"], "B2");
        enqueue(home, "delete", "b", &json!({"base":edited}))?;
        records["b"]["name"] = json!("Concurrent");
        db.execute(
            "UPDATE settings SET value=?1 WHERE key='local-projects' AND scope='global'",
            [records.to_string()],
        )?;
        drop(db);
        assert!(apply(home, || false).is_err());
        let db = Connection::open(&path)?;
        assert_eq!(snapshot(&db)?[PROJECTS]["b"]["name"], "Concurrent");
        records["b"]["name"] = json!("B2");
        db.execute(
            "UPDATE settings SET value=?1 WHERE key='local-projects' AND scope='global'",
            [records.to_string()],
        )?;
        drop(db);
        apply(home, || false)?;
        assert!(snapshot(&Connection::open(&path)?)?[PROJECTS]["b"].is_null());
        Ok(())
    }
}
