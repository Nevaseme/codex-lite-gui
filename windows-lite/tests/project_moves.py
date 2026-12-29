"""Synthetic thread + two live local project endpoints. Only inside ProjectLayout's empty profile."""
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import uuid

home = Path(os.environ["CODEX_HOME"]).resolve()
base = Path(os.environ["USERPROFILE"]).resolve()
if home != base / "home" or not base.name.startswith("lite-layout-") or not (base / "Alpha").is_dir():
    raise RuntimeError("Only run from ProjectLayout.ps1 with -Navigation MoveChat")
thread = "01a2a1ae-dc34-7a01-abd7-55b07299c182"
index = home / "state_5.sqlite"

def rpc(method, **params):
    rid = str(uuid.uuid4())
    peer.stdin.write(json.dumps(dict(method=method, params=params, id=rid)) + "\n")
    peer.stdin.flush()
    for line in peer.stdout:
        result = json.loads(line)
        if result.get("id") == rid:
            if "error" in result:
                raise RuntimeError(result["error"])
            return result["result"]
    raise RuntimeError("Missing response")

if sys.argv[1] in ("peer-add", "peer-check"):
    assert index.exists() and (home / ".codex-global-state.sqlite").exists()
    peer=subprocess.Popen([os.environ["LITE_TEST_BUNDLED"], "app-server", "--listen", "stdio://"],
                          cwd=home, stdin=subprocess.PIPE, stdout=subprocess.PIPE, encoding="utf8",
                          creationflags=subprocess.CREATE_NO_WINDOW)
    try:
        rpc("initialize", clientInfo=dict(name="lite_qa",version="1.0"), capabilities=dict(experimentalApi=True))
        peer.stdin.write(json.dumps(dict(method="initialized"))+"\n")
        if sys.argv[1] == "peer-add":
            new = rpc("project/create", name="QA-OtherProject", roots=[dict(path=str(base / "Alpha"))],
                      idempotencyKey=str(uuid.uuid4()))["project"]["id"]
            first = rpc("project/list")["data"]
            if first[0]["id"] != new:
                rpc("project/move",projectId=new,beforeProjectId=first[0]["id"])
            # The bundled CLI writes the real index. Reproduce only the desktop's separate registration.
            with sqlite3.connect(home/".codex-global-state.sqlite") as db:
                def patch(key):
                    return json.loads(db.execute("SELECT value FROM settings WHERE scope='global' AND key=?",(key,)).fetchone()[0])
                rows=patch("local-projects")
                aliases=patch("app-server-project-id-by-legacy-project-id-by-host")
                rows["other"]=dict(id="other",name="QA-OtherProject",createdAt=1,updatedAt=1,rootPaths=[str(base/"Alpha")])
                aliases["local:"+str(home)]["other"]=new
                for k,v in [("local-projects",rows),("app-server-project-id-by-legacy-project-id-by-host",aliases),
                            ("project-order",["other",*patch("project-order")])]:
                    db.execute("UPDATE settings SET value=? WHERE key=? AND scope='global'",(json.dumps(v),k))
            print("Created a second project using Alpha via the bundled CLI")
        else:
            other=next(p for p in rpc("project/list")["data"] if p["name"]=="QA-OtherProject")
            chats=rpc("thread/list",limit=20,useStateDbOnly=True,sortKey="recency_at")["data"]
            assert next(c for c in chats if c["id"]==thread)["projectId"]==other["id"]
            queue=json.loads((home/".codex-lite-project-queue.json").read_text(encoding="utf8"))
            if queue:
                assert queue["thread-project-assignments"]["after"][thread]["projectId"]=="other"
            else:
                with sqlite3.connect((home/".codex-global-state.sqlite").as_uri()+"?mode=ro",uri=True) as db:
                    links=db.execute("SELECT value FROM settings WHERE key='thread-project-assignments'").fetchone()[0]
                    assert json.loads(links)[thread]["projectId"]=="other"
            print("Bundled CLI confirmed the GUI move after restart. Desktop mapping verified.")
    finally:
        peer.stdin.close()
        peer.wait(timeout=8)
elif sys.argv[1] == "seed":
    if index.exists():
        raise RuntimeError("Profile must be new")
    (home / "config.toml").write_text(
        'analytics.enabled = false\nmodel_provider = "fixture"\nmodel = "offline"\n'
        '[model_providers.fixture]\nname = "Offline fixture"\n'
        'base_url = "http://127.0.0.1:1/v1"\nrequires_openai_auth = false\n')
    peer = subprocess.Popen([os.environ["CODEX_BIN"], "app-server", "--listen", "stdio://"],
                            cwd=home, stdin=subprocess.PIPE, stdout=subprocess.PIPE, encoding="utf8",
                            creationflags=subprocess.CREATE_NO_WINDOW)
    try:
        rpc("initialize", clientInfo=dict(name="lite_qa",version="1.0"), capabilities=dict(experimentalApi=True))
        peer.stdin.write('{"method":"initialized"}\n')
        projects={}
        for label in ["Gamma","Beta","Alpha"]:
            row = rpc("project/create",name="QA-"+label,roots=[dict(path=str(base / label))],idempotencyKey=str(uuid.uuid4()))["project"]
            projects[label] = row["id"]
        rpc("project/move", projectId=projects["Beta"],beforeProjectId=projects["Gamma"])
        rpc("project/move", projectId=projects["Alpha"],beforeProjectId=projects["Beta"])
    finally:
        peer.stdin.close()
        peer.wait(timeout=8)
    (home / ".codex-global-state.json").write_text("{}", encoding="utf8")
    path=home/"sessions"/"2026"/"12"/"23"/f"rollout-2026-12-23T00-00-00-{thread}.jsonl"
    path.parent.mkdir(exist_ok=True,parents=True)
    path.write_text(json.dumps({"timestamp":"2026-12-23T00:00:00.000Z","type":"session_meta",
        "payload":{"id":thread,"timestamp":"2026-12-23T00:00:00.000Z","cwd":str(base/"Alpha"),
                   "originator":"lite_qa","cli_version":"0.179.0","source":"vscode","thread_source":"user","model_provider":"fixture",
                   "session_id":thread,"runtime_workspace_roots":[str(base/"Alpha")]}})+"\n")
    with path.open("a", encoding="utf8") as stream:
        stream.write(json.dumps({"timestamp":"2026-12-23T00:00:01.000Z","type":"event_msg",
            "payload":{"type":"user_message","message":"QA-MoveChat","images":[],"local_images":[],"text_elements":[]}})+"\n")
    with sqlite3.connect(index) as db:
        db.execute("""INSERT INTO threads(id,rollout_path,created_at,updated_at,source,model_provider,cwd,title,
            sandbox_policy,approval_mode,thread_source,project_id)
            VALUES(?,?,1797984000,1797984000,'vscode','fixture',?,'QA-MoveChat','read-only','never','user',?)""",
            (thread,str(path),str(base / "Alpha"),projects["Alpha"]))
        db.execute("UPDATE threads SET preview='QA-MoveChat',name='QA-MoveChat' WHERE id=?", (thread,))
    # A second chat in Alpha makes the manual-order test independent of history.
    second="01a2a1ae-dc34-7a01-abd7-55b07299c183"
    other=path.with_name(path.name.replace(thread,second))
    other.write_text(path.read_text(encoding="utf8").replace(thread,second).replace("QA-MoveChat","QA-OtherChat")
                     .replace("2026-12-23T00:00:", "2026-12-22T23:59:"),encoding="utf8")
    # Match file/rollout timestamps and index order, including after CLI read repair.
    os.utime(path, (1797984001, 1797984001))
    os.utime(other, (1797983941, 1797983941))
    with sqlite3.connect(index) as db:
        db.execute("""INSERT INTO threads(id,rollout_path,created_at,updated_at,source,model_provider,cwd,title,
            sandbox_policy,approval_mode,thread_source,project_id,preview,name)
            SELECT ?,?,created_at-60,updated_at-60,source,model_provider,cwd,'QA-OtherChat',
            sandbox_policy,approval_mode,thread_source,project_id,'QA-OtherChat','QA-OtherChat'
            FROM threads WHERE id=?""",(second,str(other),thread))
    # A database row alone is insufficient. Validate visibility through the same CLI
    # that will serve the window, before trying any mouse input.
    peer=subprocess.Popen([os.environ["CODEX_BIN"],"app-server","--listen","stdio://"],
                            cwd=home,stdin=subprocess.PIPE,stdout=subprocess.PIPE,encoding="utf8",
                            creationflags=subprocess.CREATE_NO_WINDOW)
    try:
        rpc("initialize",clientInfo=dict(name="lite_qa",version="1.0"),capabilities=dict(experimentalApi=True))
        peer.stdin.write('{"method":"initialized"}\n')
        rows=rpc("thread/list",limit=20)["data"]
        assert any(r["id"]==thread for r in rows), "CLI cannot see the synthetic conversation"
    finally:
        peer.stdin.close()
        peer.wait(timeout=8)
    # Opt in only on this disposable profile. If the real desktop is running,
    # Lite must keep the test database intact and leave a reversible queue.
    prefs=Path(os.environ["APPDATA"])/"codex-gpui"/"host-settings.json"
    opts=json.loads(prefs.read_text(encoding="utf8"))
    opts["lite-project-desktop-sync"]=True
    prefs.write_text(json.dumps(opts),encoding="utf8")
    with sqlite3.connect(home/".codex-global-state.sqlite") as db:
        db.execute("CREATE TABLE settings(scope TEXT NOT NULL,key TEXT NOT NULL,value TEXT NOT NULL,PRIMARY KEY(scope,key)) WITHOUT ROWID")
        for key,value in {
            "local-projects": {k:{"id":k,"name":"QA-"+k,"rootPaths":[str(base/k)],"createdAt":1,"updatedAt":1} for k in projects},
            "app-server-project-id-by-legacy-project-id-by-host": {"local:"+str(home):projects},
            "project-order":["Alpha","Beta","Gamma"],
            "thread-project-assignments":{thread:{"projectKind":"local","projectId":"Alpha"}}
        }.items():
            db.execute("INSERT INTO settings VALUES('global',?,?)",(key,json.dumps(value)))
    print("Isolated Codex project profile ready")
elif sys.argv[1] == "check":
    with sqlite3.connect(index.as_uri()+"?mode=ro",uri=True) as db:
        name, cwd = db.execute("SELECT p.name,t.cwd FROM threads t JOIN projects p ON p.id=t.project_id WHERE t.id=?", (thread,)).fetchone()
        assert name == "QA-Beta" and Path(cwd).samefile(base/"Alpha"), (name,cwd)
    queue = json.loads((home/".codex-lite-project-queue.json").read_text(encoding="utf8"))
    with sqlite3.connect((home/".codex-global-state.sqlite").as_uri()+"?mode=ro",uri=True) as db:
        assignment=json.loads(db.execute("SELECT value FROM settings WHERE scope='global' AND key='thread-project-assignments'").fetchone()[0])[thread]
    if queue:
        assert assignment["projectId"]=="Alpha"
        assert queue["thread-project-assignments"]["after"][thread]["projectId"]=="Beta"
        print("Desktop registry unchanged while running. Beta queued.")
    else:
        assert assignment["projectId"]=="Beta" and list((home/"lite-project-backups").glob("*.json"))
        print("Isolated desktop readback verified with backup")
    print("Conversation assigned to Beta. Original workspace remained Alpha.")
else:
    raise RuntimeError("Invalid mode")
