//! Windows project view. Only the opt-in offline mirror can update desktop settings.
//! Changes to Codex records go through app-server. Keep view preferences and
//! the baseline for cross-client moves separate from the CLI's project data.
use super::*;
#[cfg(windows)]
mod mirror;
use ui::screens::sidebar::projects::Membership;

const ALIASES: &str = "app-server-project-id-by-legacy-project-id-by-host";
const PROJECTS: &str = "local-projects";
const ORDER: &str = "project-order";
const PRIVATE: &str = "lite-project-order";
const LINKS: &str = "thread-project-assignments";
const UNASSIGNED: &str = "projectless-thread-ids";
const PINS: &str = "pinned-project-ids";
const THREAD_ORDER: &str = "sidebar-project-thread-orders";
const LOCAL_ORDER: &str = "lite-project-thread-orders";
const EXPANDED: &str = "lite-project-expanded";
const MOVES: &str = "lite-thread-moves";
const FIELDS: &[&str] = &[
    THREAD_ORDER,
    LOCAL_ORDER,
    EXPANDED,
    MOVES,
    PROJECTS,
    ORDER,
    LINKS,
    UNASSIGNED,
    PINS,
    ALIASES,
    PRIVATE,
    project_layout::KEY,
    "lite-chat-projects",
];

fn open(path: &Path) -> Result<Option<Connection>> {
    if !path.try_exists()? {
        return Ok(None);
    }
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    db.busy_timeout(Duration::from_millis(120))?;
    db.execute_batch(
        "PRAGMA query_only=ON; PRAGMA trusted_schema=OFF; PRAGMA cache_size=-256; BEGIN",
    )?;
    Ok(Some(db))
}

fn projection(path: &Path) -> Result<Value> {
    match fs::read(path) {
        Ok(bytes) => state_fields::select(&bytes, FIELDS, true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(e) => Err(e.into()),
    }
}

fn desktop(db: &Connection, state: &mut Value) -> Result<()> {
    let mut stmt = db.prepare("SELECT value FROM settings WHERE scope='global' AND key=?1")?;
    for key in [
        PROJECTS,
        ORDER,
        LINKS,
        UNASSIGNED,
        PINS,
        ALIASES,
        THREAD_ORDER,
    ] {
        if let Some(value) = stmt
            .query_row([key], |r| r.get::<_, String>(0))
            .optional()?
        {
            state[key] = serde_json::from_str(&value)?;
        } else if matches!(key, LINKS | UNASSIGNED | ORDER | PINS | THREAD_ORDER) {
            // A removed preference must not be resurrected from the legacy export.
            state[key] = Value::Null;
        }
    }
    Ok(())
}

/// The desktop uses native separators, but CODEX_HOME can have mixed separators,
/// a verbatim prefix or a trailing slash. Never borrow mappings from another host.
fn profile_key(state: &Value, home: &Path) -> Result<Option<String>> {
    fn normalized(raw: &str) -> String {
        let path = raw.replace('\\', "/").to_lowercase();
        let path = path.trim_end_matches('/');
        if let Some(unc) = path.strip_prefix("//?/unc/") {
            return format!("//{unc}");
        }
        path.strip_prefix("//?/").unwrap_or(path).to_owned()
    }
    let expected = normalized(&home.to_string_lossy());
    let mut keys = state[ALIASES]
        .as_object()
        .into_iter()
        .flat_map(|map| map.keys())
        .filter(|k| {
            k.strip_prefix("local:")
                .is_some_and(|path| normalized(path) == expected)
        });
    let key = keys.next().cloned();
    ensure!(
        keys.next().is_none(),
        "同じ保存先に複数のプロジェクト対応表があります"
    );
    Ok(key)
}

fn resolve<'a>(aliases: &'a Value, id: &'a str) -> &'a str {
    aliases[id].as_str().unwrap_or(id)
}

fn remap(ids: &Value, aliases: &Value) -> Vec<Value> {
    ids.as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|id| Value::from(resolve(aliases, id)))
        .collect()
}

/// Skip incompatible pre-project indexes. Never run migrations or create the db on a read.
fn server(db: &Connection, state: &mut Value, aliases: &Value) -> Result<bool> {
    if !db.query_row("SELECT count(*)=2 FROM sqlite_schema WHERE type='table' AND name IN ('projects','project_roots')", [], |r| r.get::<_,bool>(0))? {
        return Ok(false);
    }
    if !db.query_row(
        "SELECT (SELECT COUNT(*) FROM pragma_table_info('projects') WHERE name IN ('id','name','position','created_at_ms','updated_at_ms'))=5 AND
         (SELECT COUNT(*) FROM pragma_table_info('project_roots') WHERE name IN ('project_id','position','path'))=3",
        [], |r| r.get::<_,bool>(0),
    )? { return Ok(false); }
    let mut stmt = db.prepare(
        "SELECT p.id,p.name,p.created_at_ms,p.updated_at_ms,r.path FROM projects p
         LEFT JOIN project_roots r ON p.id=r.project_id ORDER BY p.position,p.id,r.position",
    )?;
    let mut rows = stmt.query([])?;
    let mut order = Vec::new();
    let mut projects = serde_json::Map::new();
    while let Some(row) = rows.next()? {
        let id = row.get::<_, String>(0)?;
        if !projects.contains_key(&id) {
            let name = row.get::<_, String>(1)?;
            let created = row.get::<_, i64>(2)?;
            let updated = row.get::<_, i64>(3)?;
            projects.insert(
                id.clone(),
                json!({"id":id,"name":name,"rootPaths":[],"createdAt":created,"updatedAt":updated}),
            );
            order.push(Value::from(id.clone()));
        }
        if let Some(root) = row.get::<_, Option<String>>(4)? {
            projects[&id]["rootPaths"]
                .as_array_mut()
                .unwrap()
                .push(root.into());
        }
    }
    state["lite-server-projects"] = json!(order);
    // Keep desktop-only rows pending import. A mapped ID missing on the server was deleted.
    if let Some(local) = state[PROJECTS].as_object() {
        for (id, value) in local {
            if aliases[id].is_null() && !projects.contains_key(id) {
                projects.insert(id.clone(), value.clone());
            }
        }
    }
    if !order.is_empty() || aliases.is_object() {
        state[ORDER] = order.into();
    }
    state[PROJECTS] = projects.into();
    if db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('threads') WHERE name='project_id')",
        [],
        |r| r.get::<_, bool>(0),
    )? {
        let mut links = db.prepare(
            "SELECT id,project_id FROM threads WHERE project_id IS NOT NULL AND project_id<>''",
        )?;
        let mut rows = links.query([])?;
        while let Some(row) = rows.next()? {
            let thread = row.get::<_, String>(0)?;
            let project = row.get::<_, String>(1)?;
            state[LINKS][thread] = json!({"projectKind":"local","projectId":project});
        }
    }
    Ok(true)
}

impl LocalHost {
    pub(super) fn sync_order(&self) -> bool {
        self.settings.as_ref().is_none_or(|s| {
            s.read_all().get("lite-project-order-sync") != Some(&Value::Bool(false))
        })
    }

    pub(super) fn project_view(&self) -> Result<Value> {
        self.project_view_for(None)
    }

    fn project_view_for(&self, moving: Option<&str>) -> Result<Value> {
        let mut state = projection(&self.home.join(".codex-global-state.json"))?;
        let lite = projection(&self.home.join(".codex-lite-state.json"))?;
        // Before v0.6 a single Lite edit captured the whole desktop list. Compare to the
        // original legacy export BEFORE replacing it with the current desktop snapshot.
        let extras: Vec<_> = lite[PROJECTS]
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(id, _)| state[PROJECTS][*id].is_null())
            .collect();
        let current = open(&self.home.join(".codex-global-state.sqlite"))?;
        if let Some(db) = current.as_ref() {
            desktop(db, &mut state)?;
        }
        if state[PROJECTS].is_null() {
            state[PROJECTS] = json!({});
        }
        ensure!(
            state[PROJECTS].is_object(),
            "Unsupported desktop project format"
        );
        if state[LINKS].is_null() {
            state[LINKS] = json!({});
        }
        ensure!(
            state[LINKS].is_object(),
            "Unsupported project assignment format"
        );
        let aliases = match profile_key(&state, &self.home)? {
            Some(key) => state[ALIASES][key].take(),
            None => Value::Null,
        };
        for (id, row) in extras {
            if state[PROJECTS][id].is_null() && aliases[id].is_null() {
                state[PROJECTS][id] = row.clone();
                if state[ORDER].is_null() {
                    state[ORDER] = json!([]);
                }
                if let Some(order) = state[ORDER].as_array_mut() {
                    order.push(id.clone().into());
                }
            }
        }
        for entry in state[LINKS].as_object_mut().unwrap().values_mut() {
            if entry["projectKind"] == "local"
                && let Some(old) = entry["projectId"].as_str()
            {
                entry["projectId"] = resolve(&aliases, old).into();
            }
        }
        for id in state[UNASSIGNED]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .filter_map(Value::as_str)
        {
            state[LINKS][id] = json!({"projectKind":"none"});
        }
        if let Some(t) = moving {
            state["lite-desktop-link"] = state[LINKS][t].clone();
        }
        // Retain the desktop values of threads that Lite has explicitly moved.
        let before: Vec<_> = lite[MOVES]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(thread, record)| (thread, record, state[LINKS][thread].clone()))
            .collect();
        let indexed = match open(&self.home.join("state_5.sqlite"))? {
            Some(db) => server(&db, &mut state, &aliases)?,
            None => false,
        };
        let synced = indexed || current.is_some();
        state["lite-indexed"] = Value::Bool(indexed);
        if !indexed && aliases.is_object() {
            // The CLI index may be unavailable. Keep desktop IDs in this read-only view.
            for entry in state[LINKS].as_object_mut().unwrap().values_mut() {
                if let Some((id, _)) = aliases
                    .as_object()
                    .unwrap()
                    .iter()
                    .find(|(_, v)| **v == entry["projectId"])
                {
                    entry["projectId"] = id.clone().into();
                }
            }
        }
        let aliases = if indexed { aliases } else { Value::Null };
        if let Some(map) = state[PROJECTS].as_object_mut() {
            map.retain(|id, row| {
                !id.starts_with("g-p-")
                    && !row["rootPaths"].as_array().is_some_and(|paths| {
                        paths
                            .iter()
                            .filter_map(Value::as_str)
                            .any(|s| s.replace('\\', "/").contains("/.chatgpt-projects/"))
                    })
            });
        }
        let mut ranked = json!({});
        for (id, entry) in state[THREAD_ORDER].as_object().into_iter().flatten() {
            if entry["threadIds"].is_array() {
                ranked[resolve(&aliases, id)] = entry["threadIds"].clone();
            }
        }
        // An order saved in Lite overrides only the matching desktop revision.
        let share_order = self.sync_order();
        for (id, entry) in lite[LOCAL_ORDER].as_object().into_iter().flatten() {
            if entry["ids"].is_array() && (entry["base"] == ranked[id] || !share_order) {
                ranked[id] = entry["ids"].clone();
            }
        }
        state[THREAD_ORDER] = ranked;
        for (id, expanded) in lite[EXPANDED].as_object().into_iter().flatten() {
            if expanded.is_boolean() {
                state["electron-persisted-atom-state"][format!(
                    "sidebar-project-expanded-v1-codex:{}",
                    resolve(&aliases, id)
                )] = expanded.clone();
            }
        }
        for key in [PINS, project_layout::KEY] {
            let source = lite.get(key).unwrap_or(&state[key]);
            state[key] = remap(source, &aliases).into();
        }
        if !share_order || !synced {
            if let Some(order) = lite
                .get(PRIVATE)
                .or_else(|| lite.get(ORDER))
                .filter(|o| o.is_array())
            {
                state[ORDER] = remap(order, &aliases).into();
            }
        }
        for (thread, project) in lite["lite-chat-projects"].as_object().into_iter().flatten() {
            if project == "" {
                state[LINKS][thread] = json!({"projectKind":"none"});
            } else if let Some(id) = project.as_str() {
                state[LINKS][thread] =
                    json!({"projectKind":"local","projectId":resolve(&aliases,id)});
            }
        }
        for (thread, entry) in lite[LINKS].as_object().into_iter().flatten() {
            if state[LINKS][thread].is_null()
                && entry["projectKind"] == "local"
                && let Some(id) = entry["projectId"].as_str()
            {
                state[LINKS][thread] =
                    json!({"projectKind":"local","projectId":resolve(&aliases,id)});
            }
        }
        // CLI clears project_id to SQL NULL. Keep an explicit "no project" so
        // cwd inference cannot put the chat right back into its former project.
        for (thread, record, desktop) in before {
            let target = &record["target"];
            if !target.is_string() {
                continue;
            }
            if target == "" {
                if record["base"] == desktop
                    && (state[LINKS][thread] == desktop || state[LINKS][thread].is_null())
                {
                    state[LINKS][thread] = json!({"projectKind":"none"});
                }
            } else if desktop != record["base"]
                && !desktop.is_null()
                && state[LINKS][thread]["projectId"] == *target
            {
                // The desktop moved this thread later and the CLI still contains our old write.
                state[LINKS][thread] = desktop;
            }
        }
        Ok(state)
    }

    pub(super) fn save_view(
        &self,
        id: &str,
        expanded: Option<bool>,
        order: Option<&[String]>,
    ) -> Result<()> {
        let mut mirror = None;
        self.update_global_state(|overlay| {
            for key in [EXPANDED, LOCAL_ORDER] {
                ensure!(
                    overlay[key].is_null() || overlay[key].is_object(),
                    "プロジェクトの表示設定を読み取れません"
                );
            }
            let state = self.project_view()?;
            ensure!(
                state[PROJECTS][id].is_object(),
                "プロジェクトが変更されました"
            );
            if let Some(value) = expanded {
                overlay[EXPANDED][id] = value.into();
            }
            if let Some(rows) = order {
                let mut seen = HashSet::new();
                ensure!(
                    rows.iter()
                        .all(|t| !t.is_empty() && seen.insert(t.as_str())),
                    "会話順が不正です"
                );
                let mut ids = rows.to_vec();
                if !ids.is_empty() {
                    // Unloaded chats must survive moving one of the visible rows.
                    ids.extend(
                        state[THREAD_ORDER][id]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str)
                            .filter(|t| seen.insert(t))
                            .map(str::to_owned),
                    );
                }
                let prior = &overlay[LOCAL_ORDER][id];
                let base = if prior["ids"].is_array() && prior["ids"] == state[THREAD_ORDER][id] {
                    prior["base"].clone()
                } else {
                    state[THREAD_ORDER][id].clone()
                };
                if self.sync_order() && !ids.iter().any(|t| bridge::gemini::belongs(t)) {
                    mirror = Some(json!({"threadIds":ids}));
                }
                overlay[LOCAL_ORDER][id] = json!({"ids":ids,"base":base});
            }
            Ok(true)
        })?;
        if let Some(data) = mirror {
            self.record_project_change("order-chats", id, &data)?;
        }
        Ok(())
    }

    pub(super) fn arrange_shared(&self, id: &str, pause: bool, target: Option<&str>) -> Result<()> {
        self.update_global_state(|overlay| {
            let mut view = self.project_view()?;
            if !project_layout::arrange(&mut view, id, pause, target)? {
                return Ok(false);
            }
            if !pause && let Some(to) = target {
                if self.sync_order() && view["lite-indexed"] == true {
                    let bridge = self.project_bridge()?;
                    let order = view[ORDER]
                        .as_array()
                        .context("Project order unavailable")?;
                    let index = order
                        .iter()
                        .position(|p| p == id)
                        .context("Project disappeared")?;
                    let before = order.get(index + 1).and_then(Value::as_str);
                    ensure!(view[PROJECTS][to].is_object(), "移動先が変更されました");
                    pollster::block_on(async {
                        bridge
                            .initialize("codex-gpui", env!("CARGO_PKG_VERSION"))
                            .await?;
                        let _: Value = bridge
                            .request(
                                "project/move",
                                json!({"projectId":id,"beforeProjectId":before}),
                            )
                            .await?;
                        self.record_project_change("move", id, &json!({"before":before}))
                    })?;
                } else {
                    overlay[PRIVATE] = view[ORDER].take();
                }
            }
            overlay[project_layout::KEY] = view[project_layout::KEY].take();
            Ok(true)
        })
    }

    fn project_bridge(&self) -> Result<&Bridge> {
        self.bridge
            .as_deref()
            .filter(|bridge| !bridge.is_acp())
            .context("Codex のプロジェクト接続を利用できません")
    }

    pub(super) fn assign_chat(&self, thread: &str, id: &str) -> Result<()> {
        ensure!(!thread.is_empty(), "Invalid chat");
        let state = self.project_view_for(Some(thread))?;
        ensure!(
            id.is_empty() || state[PROJECTS][id].is_object(),
            "移動先が変更されました"
        );
        if bridge::gemini::belongs(thread) {
            return self.update_global_state(|state| {
                state["lite-chat-projects"][thread] = id.into();
                Ok(true)
            });
        }
        let bridge = self.project_bridge()?;
        pollster::block_on(async {
            bridge
                .initialize("codex-gpui", env!("CARGO_PKG_VERSION"))
                .await?;
            let _: Value = bridge
                .request(
                    "thread/metadata/update",
                    json!({"threadId":thread,"projectId":id}),
                )
                .await?;
            self.update_global_state(|overlay| {
                ensure!(
                    overlay[MOVES].is_null() || overlay[MOVES].is_object(),
                    "会話の所属記録を読み取れません"
                );
                let base = state["lite-desktop-link"].clone();
                overlay[MOVES][thread] = json!({"base":base,"target":id});
                Ok(true)
            })?;
            self.record_project_change(
                if id.is_empty() { "unassign" } else { "assign" },
                id,
                &json!({"thread":thread}),
            )
        })
    }
}

pub(super) fn membership(state: &Value) -> Membership {
    let mut result = Membership::default();
    result.server_projects.extend(
        state["lite-server-projects"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned),
    );
    for (id, ids) in state[THREAD_ORDER].as_object().into_iter().flatten() {
        let order: Vec<_> = ids
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        if !order.is_empty() {
            result.thread_orders.insert(id.clone(), order);
        }
    }
    for (thread, assignment) in state[LINKS].as_object().into_iter().flatten() {
        let project = match assignment["projectKind"].as_str() {
            Some("local") => assignment["projectId"].as_str(),
            None => assignment.as_str(),
            _ => None,
        };
        result
            .assignments
            .insert(thread.clone(), project.map(str::to_owned));
    }
    for (id, project) in state[PROJECTS].as_object().into_iter().flatten() {
        for path in project["rootPaths"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            result.add_root(id, path);
        }
    }
    result
}
