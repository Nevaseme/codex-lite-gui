//! Real host, isolated desktop storage. Never edit the user's project files.
#![cfg(windows)]
use app::host::{Host, LocalHost};
use rusqlite::Connection;
use serde_json::json;
use std::fs;

#[test]
fn latest_desktop_projects_survive_a_stale_lite_snapshot() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path();
    let row = |id: &str, name: &str| json!({"id":id, "name":name, "rootPaths":[home.join(id)], "createdAt":1, "updatedAt":2});
    let old = json!({"local-projects":{"a":row("a","Old name"),"b":row("b","Removed")},"project-order":["a","b"]});
    fs::write(home.join(".codex-global-state.json"), old.to_string())?;
    let mut overlay = old.clone();
    overlay["local-projects"]["extra"] = row("extra", "Only in Lite");
    overlay["project-order"] = json!(["a", "b", "extra"]);
    fs::write(home.join(".codex-lite-state.json"), overlay.to_string())?;
    let db = Connection::open(home.join(".codex-global-state.sqlite"))?;
    db.execute_batch("CREATE TABLE settings(scope TEXT NOT NULL,key TEXT NOT NULL,value TEXT NOT NULL, PRIMARY KEY(scope,key)) WITHOUT ROWID;")?;
    for (key, val) in [
        (
            "local-projects",
            json!({"a":row("a","Edited"),"c":row("c","New")}),
        ),
        ("project-order", json!(["c", "a"])),
    ] {
        db.execute(
            "INSERT INTO settings VALUES('global',?1,?2)",
            [key, &val.to_string()],
        )?;
    }
    let host = LocalHost::new(home);
    let rows = host.sidebar_projects()?.0;
    let names = rows.iter().map(|p| p.label.to_string()).collect::<Vec<_>>();
    assert_eq!(names, ["New", "Edited", "Only in Lite"]);
    host.arrange_project("a", true, None)?;
    let (active, paused, _) = LocalHost::new(home).sidebar_projects()?;
    assert_eq!(active.len(), 2);
    assert_eq!(paused[0].id.as_ref(), "a");
    assert_eq!(
        fs::read_to_string(home.join(".codex-global-state.json"))?,
        old.to_string()
    );
    Ok(())
}

#[test]
fn explicit_moves_nested_roots_paused_and_unassigned() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path();
    let state = json!({"local-projects":{
        "a":{"id":"a","rootPaths":["C:/project", "D:/repo"],"name":"parent","createdAt":0,"updatedAt":0},
        "b":{"id":"b","rootPaths":["D:/repo/child"],"name":"child","createdAt":0,"updatedAt":0}},
        "thread-project-assignments":{"moved":{"projectKind":"local","projectId":"a"},
            "external":{"projectKind":"other","projectId":"elsewhere"}},"projectless-thread-ids":["none"]});
    fs::write(home.join(".codex-global-state.json"), state.to_string())?;
    let host = LocalHost::new(home);
    host.arrange_project("b", true, None)?;
    let (active, paused, index) = host.sidebar_projects()?;
    assert_eq!((active.len(), paused.len()), (1, 1));
    assert_eq!(index.owner("other", r"\\?\D:\REPO\src"), Some("a"));
    assert_eq!(index.owner("other", r"D:\repo\child\src"), Some("b"));
    assert_eq!(index.owner("other", r"D:\repository"), None);
    assert_eq!(index.owner("moved", r"D:\repo\child"), Some("a"));
    assert_eq!(index.owner("external", r"C:\project"), None);
    assert_eq!(index.owner("none", r"C:\project"), None);
    assert_eq!(
        host.terminal_workspaces("moved", "D:/repo/child")?,
        ["C:/project", "D:/repo"]
    );
    Ok(())
}

#[test]
fn desktop_aliases_deletions_order_and_conflicts() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path();
    let desktop = Connection::open(home.join(".codex-global-state.sqlite"))?;
    desktop.execute_batch("CREATE TABLE settings(scope TEXT NOT NULL,key TEXT NOT NULL,value TEXT NOT NULL,PRIMARY KEY(scope,key)) WITHOUT ROWID")?;
    // Desktop writes backslashes. The launcher may pass forward slashes, a
    // verbatim prefix or a different case for the exact same local profile.
    let scope = format!(
        "local:{}/",
        home.display().to_string().replace('\\', "/").to_uppercase()
    );
    for (key, value) in [
        (
            "app-server-project-id-by-legacy-project-id-by-host",
            json!({scope:{"old":"p1","gone":"deleted"}}),
        ),
        (
            "local-projects",
            json!({"old":{"id":"old","name":"stale","rootPaths":["C:/old"],"createdAt":1,"updatedAt":2},"gone":{"id":"gone","name":"gone","rootPaths":["C:/gone"],"createdAt":1,"updatedAt":2}}),
        ),
        (
            "thread-project-assignments",
            json!({"t":{"projectKind":"local","projectId":"old"}}),
        ),
        ("pinned-project-ids", json!(["old"])),
        ("sidebar-project-thread-orders",json!({"old":{"threadIds":["u","t","not_loaded"]}})),
    ] {
        desktop.execute(
            "INSERT INTO settings VALUES('global',?1,?2)",
            [key, &value.to_string()],
        )?;
    }
    let db = Connection::open(home.join("state_5.sqlite"))?;
    db.execute_batch("CREATE TABLE projects(id TEXT PRIMARY KEY,name TEXT,position INTEGER,created_at_ms INTEGER,updated_at_ms INTEGER);
    CREATE TABLE project_roots(project_id TEXT,position INTEGER,path TEXT);
    CREATE TABLE threads(id TEXT,project_id TEXT);
    INSERT INTO projects VALUES('p1','One',0,0,0),('p2','Two',1,1,1);
    INSERT INTO project_roots VALUES('p1',0,'C:/one'),('p1',1,'D:/second'),('p2',0,'C:/two');")?;
    let mut settings = app::host_settings::Settings::default();
    let host = LocalHost::new(home).with_settings(Some(settings.clone()));
    let (rows, _, index) = host.sidebar_projects()?;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].roots.len(), 2);
    assert_eq!(index.owner("t", "C:/two"), Some("p1"));
    assert!(rows[0].pinned);
    assert!(index.server_projects.contains("p1"));
    assert_eq!(index.thread_orders["p1"], ["u","t","not_loaded"]);
    host.save_project_view("p1",Some(false),None)?;
    host.save_project_view("p1",None,Some(&["t".into(),"u".into()]))?;
    let (saved,_,links) = LocalHost::new(home).sidebar_projects()?;
    assert!(!saved[0].expanded);
    assert!(saved[1].expanded);
    assert_eq!(links.thread_orders["p1"], ["t","u","not_loaded"]);
    assert!(host.save_project_view("p1",None,Some(&["u".into(),"u".into()])).is_err());
    desktop.execute("UPDATE settings SET value=?1 WHERE key='sidebar-project-thread-orders'",[json!({"old":{"threadIds":["not_loaded","u","t"]}}).to_string()])?;
    assert_eq!(host.sidebar_projects()?.2.thread_orders["p1"],["not_loaded","u","t"]);
    host.save_project_view("p1",Some(true),Some(&[]))?;
    let (saved,_,links) = LocalHost::new(home).sidebar_projects()?;
    assert!(saved[0].expanded);
    assert!(!links.thread_orders.contains_key("p1"));
    // Desktop stored an alias. Lite unpins by server ID and must keep other pins.
    host.set_project_pinned("p2", true)?;
    assert!(host.sidebar_projects()?.0.iter().all(|p| p.pinned));
    host.set_project_pinned("p1", false)?;
    let reopened = LocalHost::new(home).sidebar_projects()?.0;
    assert_eq!(reopened.len(), 2);
    assert_eq!(reopened[0].id.as_ref(), "p2");
    assert!(reopened[0].pinned);
    assert_eq!(reopened[1].id.as_ref(), "p1");
    assert!(!reopened[1].pinned);
    host.set_project_pinned("p2", false)?;
    assert!(host.sidebar_projects()?.0.iter().all(|p| !p.pinned));
    assert_eq!(
        desktop.query_row(
            "SELECT value FROM settings WHERE key='pinned-project-ids'",
            [],
            |r| r.get::<_, String>(0)
        )?,
        r#"["old"]"#
    );
    settings.write("lite-project-order-sync", json!(false))?;
    host.arrange_project("p2", false, Some("p1"))?;
    assert_eq!(host.sidebar_projects()?.0[0].id.as_ref(), "p2");
    settings.write("lite-project-order-sync", json!(true))?;
    assert_eq!(host.sidebar_projects()?.0[0].id.as_ref(), "p1");
    db.execute_batch(
        "INSERT INTO threads VALUES('t','p2'); UPDATE projects SET name='Renamed' WHERE id='p2';",
    )?;
    let (rows, _, index) = host.sidebar_projects()?;
    assert_eq!(index.owner("t", "C:/one"), Some("p2"));
    assert_eq!(rows[1].label.as_ref(), "Renamed");
    db.execute_batch("DELETE FROM projects WHERE id='p1';")?;
    assert!(host.arrange_project("p2", false, Some("p1")).is_err());
    assert_eq!(host.sidebar_projects()?.0.len(), 1);
    Ok(())
}

#[test]
#[ignore = "Set LITE_TEST_CLI and LITE_TEST_BUNDLED to the two installed Codex executables"]
fn dual_app_servers_on_an_isolated_profile() -> anyhow::Result<()> {
    use bridge::Bridge;
    use std::{os::windows::process::CommandExt, process::Command, sync::Arc};
    let tmp = tempfile::tempdir()?;
    let home = tmp.path();
    fs::write(home.join("config.toml"), r#"analytics.enabled = false
model_provider = "fixture"
model = "offline"
[model_providers.fixture]
name = "Offline fixture"
base_url = "http://127.0.0.1:1/v1"
requires_openai_auth = false
"#)?;
    let start = |name: &str| -> anyhow::Result<_> {
        let mut cmd = Command::new(std::env::var(name)?);
        cmd.current_dir(home)
            .args(["app-server", "--listen", "stdio://"])
            .creation_flags(0x08000000);
        for key in [
            "CODEX_HOME",
            "USERPROFILE",
            "CODEX_SQLITE_HOME",
            "APPDATA",
            "LOCALAPPDATA",
        ] {
            cmd.env(key, home);
        }
        for key in ["OPENAI_API_KEY", "CODEX_API_KEY"] {
            cmd.env_remove(key);
        }
        let (bridge, events) = Bridge::spawn(cmd)?;
        pollster::block_on(bridge.initialize("codex-gpui", env!("CARGO_PKG_VERSION")))?;
        Ok((Arc::new(bridge), events))
    };
    let (a, _a) = start("LITE_TEST_CLI")?;
    let (b, _b) = start("LITE_TEST_BUNDLED")?;
    let req = |b: &Bridge, m: &str, p: serde_json::Value| pollster::block_on(b.request::<_, serde_json::Value>(m, p));
    let host = LocalHost::new(home).with_bridge(a.clone());
    let roots = [home.join("alpha"), home.join("beta"), home.join("gamma")];
    for r in &roots {
        fs::create_dir(r)?;
    }
    host.create_project("Lite", &roots[..2], None, &[])?;
    let list = req(&b, "project/list", json!({}))?;
    assert_eq!(list["data"][0]["name"], "Lite");
    assert_eq!(list["data"][0]["roots"].as_array().unwrap().len(), 2);
    let one = list["data"][0]["id"].as_str().unwrap();
    let duplicate = host.create_identified_project("Shared folder",&roots[..1],None,&[])?.1.unwrap();
    assert_ne!(one,duplicate);
    let started = req(&a,"thread/start",json!({"cwd":roots[0],"projectId":duplicate,"ephemeral":true,"sandbox":"read-only","approvalPolicy":"never"}))?;
    assert_eq!(started["thread"]["projectId"],duplicate);
    req(&b, "project/delete", json!({"projectId":duplicate}))?;
    let imported = req(
        &b,
        "project/import",
        json!({"name":"Other","roots":[{"path":roots[2]}],"idempotencyKey":"lite-isolated-probe"}),
    )?;
    let two = imported["project"]["id"].as_str().unwrap();
    req(
        &b,
        "project/update",
        json!({"projectId":one,"name":"Edited"}),
    )?;
    let (items, _, _) = host.sidebar_projects()?;
    assert_eq!(items.len(), 2);
    assert!(items.iter().any(|p| p.label.as_ref() == "Edited"));
    host.arrange_project(&items[1].id, false, Some(&items[0].id))?;
    assert_eq!(
        req(&b, "project/list", json!({}))?["data"][0]["id"],
        items[1].id.as_ref()
    );
    let thread = "01a2a1ae-dc34-7a01-abd7-55b07299c182";
    let db = Connection::open(home.join("state_5.sqlite"))?;
    db.execute("INSERT INTO threads (id,rollout_path,created_at,updated_at,source,model_provider,cwd,title,sandbox_policy,approval_mode) VALUES(?1,?2,1,1,'cli','openai',?3,'fixture','read-only','never')", [thread,home.join("fixture.jsonl").to_str().unwrap(),roots[0].to_str().unwrap()])?;
    host.move_chat_to_project(thread, two)?;
    assert_eq!(
        db.query_row(
            "SELECT project_id FROM threads WHERE id=?1",
            [thread],
            |r| r.get::<_, String>(0)
        )?,
        two
    );
    host.move_chat_to_project(thread,"")?;
    assert_eq!(db.query_row("SELECT project_id FROM threads WHERE id=?1",[thread],|r|r.get::<_,Option<String>>(0))?,None);
    assert_eq!(LocalHost::new(home).sidebar_projects()?.2.owner(thread,roots[0].to_str().unwrap()),None);
    host.move_chat_to_project(thread,two)?;
    assert_eq!(LocalHost::new(home).sidebar_projects()?.2.owner(thread,roots[0].to_str().unwrap()),Some(two));
    req(
        &b,
        "thread/metadata/update",
        json!({"threadId":thread,"projectId":one}),
    )?;
    assert_eq!(host.sidebar_projects()?.2.owner(thread, ""), Some(one));
    req(&b, "project/delete", json!({"projectId":two}))?;
    assert_eq!(host.sidebar_projects()?.0.len(), 1);
    drop(host);
    drop(a);
    drop(b);
    let (fresh, _) = start("LITE_TEST_BUNDLED")?;
    assert_eq!(
        req(&fresh, "project/list", json!({}))?["data"][0]["name"],
        "Edited"
    );
    let fresh_host = LocalHost::new(home);
    assert_eq!(
        fresh_host.sidebar_projects()?.2.owner(thread, ""),
        Some(one)
    );
    Ok(())
}

#[test]
#[ignore = "Read-only smoke test of an explicitly named home"]
fn live_read_only_projection() -> anyhow::Result<()> {
    let home = std::path::PathBuf::from(
        std::env::var_os("LITE_READ_HOME").expect("explicit read-only profile"),
    );
    let host = LocalHost::new(&home);
    // Validate the actual local catalog, including entries absent from a tool's
    // filtered list. Never print a user's project names, paths, or thread IDs.
    let db = Connection::open_with_flags(
        home.join("state_5.sqlite"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    let mut query = db.prepare("SELECT id FROM projects p WHERE id NOT LIKE 'g-p-%' AND NOT EXISTS
        (SELECT 1 FROM project_roots r WHERE r.project_id=p.id AND instr(replace(r.path,char(92),'/'),'/.chatgpt-projects/')>0)")?;
    let expected = query
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut times = Vec::new();
    for _ in 0..10 {
        let start = std::time::Instant::now();
        let (rows, paused, links) = host.sidebar_projects()?;
        times.push(start.elapsed().as_micros());
        if times.len() == 1 {
            let mut ids = std::collections::HashSet::<&str>::new();
            for id in rows
                .iter()
                .map(|p| p.id.as_ref())
                .chain(paused.iter().map(|p| p.id.as_ref()))
            {
                assert!(ids.insert(id), "duplicate local project");
            }
            let present = expected
                .iter()
                .filter(|id| ids.contains(id.as_str()))
                .count();
            println!(
                "rows={} paused={} assignments={} indexed={}/{}",
                rows.len(),
                paused.len(),
                links.assignments.len(),
                present,
                expected.len()
            );
            assert_eq!(present, expected.len(), "missing local projects");
        }
    }
    times.sort();
    println!("10 reads median {} us", times[5]);
    Ok(())
}

#[test]
fn opt_in_keeps_a_live_registry_unchanged_and_batches_new_projects() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path();
    let desktop = Connection::open(home.join(".codex-global-state.sqlite"))?;
    desktop.execute_batch("CREATE TABLE settings(scope TEXT NOT NULL,key TEXT NOT NULL,value TEXT NOT NULL,PRIMARY KEY(scope,key)) WITHOUT ROWID")?;
    let scope = format!("local:{}/", home.to_string_lossy().replace('\\', "/"));
    for (key, value) in [
        (
            "app-server-project-id-by-legacy-project-id-by-host",
            json!({scope.clone():{"old":"server"}}),
        ),
        (
            "local-projects",
            json!({"old":{"id":"old","name":"Main","rootPaths":["C:/main"],"createdAt":1,"updatedAt":2}}),
        ),
        ("project-order", json!(["old"])),
    ] {
        desktop.execute(
            "INSERT INTO settings VALUES('global',?1,?2)",
            [key, &value.to_string()],
        )?;
    }
    let mut settings = app::host_settings::Settings::default();
    let host = LocalHost::new(home).with_settings(Some(settings.clone()));
    let new_project =
        json!({"id":"new","name":"New","roots":[{"path":"C:/other"}],"createdAt":3,"updatedAt":3});
    let queue = home.join(".codex-lite-project-queue.json");
    host.record_project_change("create", "new", &json!({"project":new_project}))?;
    assert!(!queue.exists());
    settings.write("lite-project-desktop-sync", json!(true))?;
    host.record_project_change("create", "new", &json!({"project":new_project}))?;
    host.record_project_change("assign", "new", &json!({"thread":"qa"}))?;
    host.record_project_change("move", "new", &json!({"before":null}))?;
    let mut edited = new_project.clone();
    edited["name"] = json!("Edited");
    host.record_project_change("edit", "new", &json!({"base":new_project,"project":edited}))?;
    let (_, _, membership) = host.sidebar_projects()?;
    use ui::screens::sidebar::projects::ProjectSync;
    assert_eq!(membership.sync_state, ProjectSync::Waiting);
    assert!(membership.sync_notice.unwrap().contains("保留"));
    let saved = fs::read(&queue)?;
    settings.write("lite-project-desktop-sync", json!(false))?;
    assert_eq!(host.sidebar_projects()?.2.sync_state, ProjectSync::Disabled);
    assert_eq!(fs::read(&queue)?, saved);
    settings.write("lite-project-desktop-sync", json!(true))?;
    let plan: serde_json::Value = serde_json::from_slice(&fs::read(&queue)?)?;
    assert_eq!(plan["project-order"]["after"], json!(["old", "new"]));
    assert_eq!(
        plan["thread-project-assignments"]["after"]["qa"]["projectId"],
        "new"
    );
    assert_eq!(plan["local-projects"]["after"]["new"]["name"], "Edited");
    let registry: String = desktop.query_row(
        "SELECT value FROM settings WHERE key='local-projects'",
        [],
        |r| r.get(0),
    )?;
    assert!(!registry.contains("Edited"));
    let other = Connection::open(home.join(".codex-global-state.sqlite"))?;
    other.execute(
        "UPDATE settings SET value=?1 WHERE key='project-order'",
        [r#"["external","old"]"#],
    )?;
    let before = fs::read(&queue)?;
    assert!(
        host.record_project_change("move", "server", &json!({"before":null}))
            .is_err()
    );
    assert_eq!(fs::read(queue)?, before);
    Ok(())
}

#[test]
fn older_or_changed_cli_index_keeps_the_desktop_visible() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let desktop = json!({"local-projects":{"d":{"id":"d","name":"Desktop","rootPaths":["C:/missing",tmp.path()],"createdAt":1,"updatedAt":2}}});
    fs::write(
        tmp.path().join(".codex-global-state.json"),
        desktop.to_string(),
    )?;
    let db = Connection::open(tmp.path().join("state_5.sqlite"))?;
    db.execute_batch("CREATE TABLE projects(id TEXT);CREATE TABLE project_roots(project_id TEXT)")?;
    let (rows, _, _) = LocalHost::new(tmp.path()).sidebar_projects()?;
    assert_eq!(rows[0].label.as_ref(), "Desktop");
    assert_eq!(rows[0].root.as_deref(), tmp.path().to_str());
    assert!(!rows[0].missing);
    Ok(())
}

#[test]
fn review_follows_live_multi_root_assignments_and_explicitly_unassigned_threads()
-> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let home = tmp.path();
    let roots = [home.join("first"), home.join("second"), home.join("cwd")];
    for repo in &roots {
        assert!(
            std::process::Command::new("git")
                .args(["init", "-q"])
                .arg(repo)
                .status()?
                .success()
        );
    }
    let desktop = Connection::open(home.join(".codex-global-state.sqlite"))?;
    desktop.execute_batch("CREATE TABLE settings(scope TEXT,key TEXT,value TEXT)")?;
    for (key, value) in [
        (
            "local-projects",
            json!({"a":{"id":"a","name":"A","rootPaths":roots,"createdAt":0,"updatedAt":1}}),
        ),
        (
            "thread-project-assignments",
            json!({"moved":{"projectKind":"local","projectId":"a"},"cloud":{"projectKind":"other","projectId":"other"}}),
        ),
        ("projectless-thread-ids", json!(["unassigned"])),
    ] {
        desktop.execute(
            "INSERT INTO settings VALUES('global',?1,?2)",
            [key, &value.to_string()],
        )?;
    }
    let host = LocalHost::new(home);
    let cwd = roots[2].to_string_lossy();
    assert_eq!(host.review_repositories("moved", &cwd)?.len(), 3);
    assert_eq!(host.review_repositories("inferred", &cwd)?.len(), 3);
    for thread in ["cloud", "unassigned"] {
        let choices = host.review_repositories(thread, &cwd)?;
        assert_eq!(choices.len(), 1);
        assert_eq!(
            std::path::Path::new(&choices[0].root),
            roots[2].canonicalize()?
        );
    }
    Ok(())
}
