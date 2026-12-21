//! Read-only local history. Use the CLI's indexed projection before touching a rollout.
//! Never migrate the upstream databases or replay a tool, request or permission.
use super::*;
use anyhow::{bail, ensure};
use rusqlite::{Connection, OpenFlags, params};
use std::{collections::VecDeque, fs, time::Duration};

pub(super) const PAGE: usize = 20;
pub(super) fn open(path: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    db.busy_timeout(Duration::from_millis(60))?;
    db.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF; PRAGMA cache_size=-512")?;
    Ok(db)
}

pub(super) fn home() -> Option<PathBuf> {
    std::env::var_os("CODEX_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(|s| PathBuf::from(s).join(".codex")))
        .filter(|p| p.is_absolute())
}

fn state(root: &Path) -> Result<Connection> {
    let db = open(&root.join("state_5.sqlite"))?;
    // Multi-account profiles must use the server's visibility rules.
    ensure!(!db.query_row("SELECT count(distinct creator_account_id)>1 OR count(distinct creator_user_id)>1 FROM threads WHERE thread_source='user'",[],|r|r.get::<_,bool>(0))?);
    Ok(db)
}
const HEAD: &str = "SELECT id, cwd, coalesce(nullif(preview,''),title,''), name,model,reasoning_effort,model_provider,created_at,updated_at,rollout_path,thread_section_id,daybreak_enabled,originator,git_sha,git_branch,git_origin_url,is_pinned FROM threads WHERE thread_source='user' AND attached_thread_parent_id IS NULL";
fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let s = |n: usize| r.get::<_, Option<String>>(n);
    let section = s(10)?.or_else(|| {
        (r.get::<_, bool>(16).ok() == Some(true))
            .then(|| "01984de2-8f74-7c91-a3b2-5c5e937cf318".into())
    });
    Ok(
        json!({"id":s(0)?,"cwd":s(1)?,"preview":s(2)?,"name":s(3)?,"model":s(4)?,"reasoningEffort":s(5)?,"modelProvider":s(6)?,"createdAt":r.get::<_,i64>(7)?,"updatedAt":r.get::<_,i64>(8)?,"path":s(9)?,"section":section.map(|id|json!({"id":id})),"daybreakEnabled":r.get::<_,Option<bool>>(11)?,"originator":s(12)?,"gitInfo":{"sha":s(13)?,"branch":s(14)?,"originUrl":s(15)?},"turns":[],"status":{"type":"notLoaded"}}),
    )
}
fn header(db: &Connection, id: &str) -> Result<Value> {
    uuid::Uuid::parse_str(id)?;
    let v = db.query_row(&format!("{HEAD} AND id=?1"), [id], row)?;
    Thread::deserialize(&v)?;
    Ok(v)
}
fn list(db: &Connection, p: &Value) -> Result<Value> {
    let offset = match p["cursor"].as_str() {
        None => 0,
        Some(v) => v
            .strip_prefix("lite-list:")
            .context("foreign cursor")?
            .parse::<usize>()?,
    };
    let n = p["limit"].as_u64().unwrap_or(50).clamp(1, 200) as usize;
    let section = p["sectionId"].as_str();
    let order = if section.is_some() {
        "section_position ASC,id"
    } else {
        "coalesce(recency_at_ms,updated_at_ms,updated_at*1000) DESC,id DESC"
    };
    let mut query=db.prepare(&format!("{HEAD} AND archived=?1 AND (?2 IS NULL OR thread_section_id=?2) AND (?3 IS NULL OR cwd=?3) ORDER BY {order} LIMIT ?4 OFFSET ?5"))?;
    let mut rows = query
        .query_map(
            params![
                p["archived"] == true,
                section,
                p["cwd"].as_str(),
                (n + 1) as i64,
                i64::try_from(offset)?
            ],
            row,
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let cursor = (rows.len() > n).then(|| format!("lite-list:{}", offset + n));
    rows.truncate(n);
    Ok(json!({"data":rows,"nextCursor":cursor}))
}

fn indexed(root: &Path, id: &str, before: i64) -> Result<Value> {
    let mut db = open(&root.join("thread_history_1.sqlite"))?;
    let db = db.transaction()?;
    ensure!(db.query_row("SELECT next_rollout_byte_offset=items_revision_byte_offset FROM thread_history_projection_state WHERE thread_id=?1",[id],|r|r.get::<_,bool>(0))?);
    let mut query=db.prepare("SELECT turn_id,rollout_ordinal,status,started_at,completed_at,duration_ms,error_json FROM thread_turns WHERE thread_id=?1 AND rollout_ordinal<?2 ORDER BY rollout_ordinal DESC LIMIT 21")?;
    let mut items=db.prepare("SELECT item_json FROM thread_items WHERE thread_id=?1 AND turn_id=?2 ORDER BY rollout_ordinal")?;
    let mut out = vec![];
    let mut cursor = None;
    let mut last = before;
    let mut rows = query.query(params![id, before])?;
    while let Some(r) = rows.next()? {
        if out.len() == PAGE {
            cursor = Some(format!("lite-db:{last}"));
            break;
        }
        let tid: String = r.get(0)?;
        last = r.get(1)?;
        let status: String = r.get(2)?;
        ensure!(status != "inProgress", "live turn");
        let mut payload = vec![];
        let mut all = items.query(params![id, tid])?;
        while let Some(item) = all.next()? {
            let mut value: Value = serde_json::from_slice(item.get_ref(0)?.as_bytes()?)?;
            if value["type"] == "reasoning" {
                value["content"] = json!([]);
            }
            payload.push(value);
        }
        let error = r
            .get::<_, Option<String>>(6)?
            .map(|s| serde_json::from_str::<Value>(&s))
            .transpose()?;
        let mut turn = json!({"id":tid,"status":status,"startedAt":r.get::<_,Option<i64>>(3)?,"completedAt":r.get::<_,Option<i64>>(4)?,"durationMs":r.get::<_,Option<i64>>(5)?,"error":error});
        turn["items"] = Value::Array(payload);
        out.push(turn);
    }
    ensure!(!out.is_empty());
    Ok(page(out, cursor))
}
pub(super) fn page(out: Vec<Value>, cursor: Option<String>) -> Value {
    let mut v = json!({"nextCursor":cursor});
    v["data"] = Value::Array(out);
    v
}
fn stream(root: &Path, h: &Value, before: i64) -> Result<Value> {
    let id = h["id"].as_str().context("id")?;
    let mut path = PathBuf::from(h["path"].as_str().context("path")?);
    if !path.is_file() {
        path.set_extension("jsonl.zst");
    }
    let path = path.canonicalize()?;
    ensure!(["sessions", "archived_sessions"].iter().any(|dir| {
        root.join(dir)
            .canonicalize()
            .is_ok_and(|base| path.starts_with(base))
    }));
    let name = path.file_name().and_then(|s| s.to_str()).context("name")?;
    ensure!(
        name.starts_with("rollout-")
            && name
                .trim_end_matches(".zst")
                .ends_with(&format!("-{id}.jsonl"))
    );
    let f = fs::File::open(&path)?;
    if name.ends_with(".zst") {
        let mut d = zstd::stream::read::Decoder::new(f)?;
        d.window_log_max(27)?;
        rollout(d, before)
    } else {
        rollout(f, before)
    }
}
fn rollout(input: impl Read, before: i64) -> Result<Value> {
    let mut reader = BufReader::with_capacity(64 * 1024, input);
    let mut line = vec![];
    let mut turns = VecDeque::new();
    let mut count = 0i64;
    let mut turn = Value::Null;
    while count < before {
        line.clear();
        if reader
            .by_ref()
            .take(16 * 1024 * 1024 + 1)
            .read_until(b'\n', &mut line)?
            == 0
        {
            break;
        }
        ensure!(line.len() <= 16 * 1024 * 1024);
        if !line.windows(9).take(160).any(|w| w == b"event_msg") {
            continue;
        }
        let mut event: Value = serde_json::from_slice(&line)?;
        if event["type"] != "event_msg" {
            continue;
        }
        let p = &mut event["payload"];
        match p["type"].as_str().unwrap_or_default() {
            "task_started" => {
                ensure!(turn.is_null() && p["turn_id"].is_string());
                turn = json!({"id":p["turn_id"],"startedAt":p["started_at"],"items":[]});
            }
            "item_completed" | "user_message" | "agent_message" if !turn.is_null() => {
                let mut i = p["item"].take();
                let kind = i["type"]
                    .as_str()
                    .unwrap_or_else(|| p["type"].as_str().unwrap_or(""))
                    .to_string();
                let items = turn["items"].as_array_mut().unwrap();
                let key = i["id"]
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("{}-{}", count, items.len()));
                let item = match kind.as_str() {
                    "UserMessage" => {
                        for c in i["content"].as_array_mut().context("content")? {
                            if c["type"] == "Text" {
                                c["type"] = "text".into();
                            }
                        }
                        i["type"] = "userMessage".into();
                        i
                    }
                    "user_message" => {
                        json!({"type":"userMessage","id":key,"content":[{"type":"text","text":p["message"]}]})
                    }
                    "agent_message" => {
                        json!({"type":"agentMessage","id":key,"text":p["message"],"phase":p["phase"]})
                    }
                    "AgentMessage" => {
                        let body = i["content"]
                            .as_array()
                            .context("content")?
                            .iter()
                            .filter_map(|c| c["text"].as_str())
                            .collect::<String>();
                        ensure!(!body.is_empty());
                        json!({"type":"agentMessage","id":key,"text":body,"phase":i["phase"]})
                    }
                    "Reasoning" => {
                        json!({"type":"reasoning","id":key,"summary":i["summary_text"],"content":[]})
                    }
                    "CommandExecution" => {
                        json!({"type":"commandExecution","id":key,"command":i["command"],"cwd":i["cwd"],"status":i["status"],"aggregatedOutput":i["aggregated_output"],"exitCode":i["exit_code"]})
                    }
                    "McpToolCall" => {
                        i["type"] = "mcpToolCall".into();
                        i
                    }
                    "FileChange" => {
                        i["type"] = "fileChange".into();
                        i
                    }
                    "ContextCompaction" => json!({"type":"contextCompaction","id":key}),
                    "ImageView" | "Extension" => continue,
                    _ => bail!("unrecognized rollout item"),
                };
                ThreadItem::deserialize(&item)?;
                items.push(item);
            }
            "task_complete" | "turn_aborted" if !turn.is_null() => {
                ensure!(turn["id"] == p["turn_id"]);
                turn["status"] = if p["type"] == "turn_aborted" {
                    "interrupted"
                } else {
                    "completed"
                }
                .into();
                turn["completedAt"] = p["completed_at"].take();
                turn["durationMs"] = p["duration_ms"].take();
                turns.push_front(turn.take());
                if turns.len() > PAGE {
                    turns.pop_back();
                }
                count += 1;
            }
            _ => {}
        }
    }
    ensure!(turn.is_null() && !turns.is_empty() && turns.iter().any(|t| t["items"][0].is_object()));
    Ok(page(
        turns.into(),
        (count > PAGE as i64).then(|| format!("lite-log:{}", count - PAGE as i64)),
    ))
}
fn turns(root: &Path, h: &Value, cursor: Option<&str>) -> Result<Value> {
    let id = h["id"].as_str().context("id")?;
    match cursor {
        Some(s) if s.starts_with("lite-db:") => indexed(root, id, s[8..].parse()?),
        Some(s) if s.starts_with("lite-log:") => stream(root, h, s[9..].parse()?),
        None => indexed(root, id, i64::MAX).or_else(|_| stream(root, h, i64::MAX)),
        _ => bail!("foreign cursor"),
    }
}

pub(super) fn read(root: &Path, method: &str, p: &Value) -> Result<Value> {
    let db = state(root)?;
    let id = p["threadId"].as_str().unwrap_or("");
    match method {
        "thread/list" => list(&db, p),
        "threadSection/list" => {
            let mut q = db.prepare("SELECT id,name FROM thread_sections")?;
            let data = q
                .query_map([], |r| {
                    Ok(json!({"id":r.get::<_,String>(0)?,"name":r.get::<_,String>(1)?}))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(page(data, None))
        }
        "thread/read" if p["includeTurns"] != true => Ok(json!({"thread":header(&db,id)?})),
        "thread/turns/list" => turns(root, &header(&db, id)?, p["cursor"].as_str()),
        "thread/goal/get" => {
            let path = root.join("goals_1.sqlite");
            if !path.exists() {
                return Ok(json!({"goal":null}));
            }
            use rusqlite::OptionalExtension;
            let goal=open(&path)?.query_row("SELECT goal_id,objective,status,token_budget,tokens_used,time_used_seconds,created_at_ms,updated_at_ms FROM thread_goals WHERE thread_id=?1",[id],|r|Ok(json!({
      "threadId":id,"goalId":r.get::<_,String>(0)?,"objective":r.get::<_,String>(1)?,"status":r.get::<_,String>(2)?,
      "tokenBudget":r.get::<_,Option<i64>>(3)?,"tokensUsed":r.get::<_,i64>(4)?,"timeUsedSeconds":r.get::<_,i64>(5)?,
      "createdAt":r.get::<_,i64>(6)?/1000,"updatedAt":r.get::<_,i64>(7)?/1000
    }))).optional()?;
            Ok(json!({"goal":goal}))
        }
        "thread/queue/list" => {
            let path = root.join("queue_1.sqlite");
            if path.exists() {
                ensure!(!open(&path)?.query_row(
                    "SELECT EXISTS(SELECT 1 FROM queued_items WHERE thread_id=?1)",
                    [id],
                    |r| r.get::<_, bool>(0)
                )?);
            }
            Ok(page(vec![], None))
        }
        "thread/search" | "thread/searchOccurrences" => {
            let query = p["searchTerm"].as_str().context("query")?.to_lowercase();
            let limit = p["limit"].as_u64().unwrap_or(9).min(250) as usize;
            let index = open(&root.join("thread_history_1.sqlite"))?;
            let mut q=index.prepare("SELECT turn_id,item_json FROM thread_items WHERE thread_id=?1 AND item_type IN ('userMessage','agentMessage') ORDER BY rollout_ordinal DESC")?;
            let mut found = vec![];
            let mut threads = if method == "thread/search" {
                db.prepare(&format!(
                    "{HEAD} AND archived=0 ORDER BY recency_at_ms DESC"
                ))?
                .query_map([], row)?
                .collect::<rusqlite::Result<Vec<_>>>()?
            } else {
                vec![header(&db, id)?]
            };
            for h in &mut threads {
                let mut rows = q.query([h["id"].as_str().context("thread")?])?;
                while let Some(row) = rows.next()? {
                    let item: Value = serde_json::from_slice(row.get_ref(1)?.as_bytes()?)?;
                    let Some(body) = item["text"]
                        .as_str()
                        .or_else(|| item["content"][0]["text"].as_str())
                    else {
                        continue;
                    };
                    let lower = body.to_lowercase();
                    if let Some(hit) = lower.find(&query) {
                        if method == "thread/search" {
                            let start = lower[..hit].chars().count().saturating_sub(40);
                            let snippet = body.chars().skip(start).take(180).collect::<String>();
                            found.push(json!({"thread":h.take(),"snippet":snippet}));
                            break;
                        }
                        found.push(json!({"turnId":row.get::<_,String>(0)?}));
                        if found.len() >= limit {
                            break;
                        }
                    }
                }
                if found.len() >= limit {
                    break;
                }
            }
            Ok(page(found, None))
        }
        _ => bail!("not local"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn streaming_pages_exclude_private_fields_and_live_turns() {
        let mut bytes = vec![];
        for i in 0..23 {
            let id = i.to_string();
            for v in [
                json!({"type":"task_started","turn_id":id}),
                json!({"type":"item_completed","item":{"id":id,"type":"AgentMessage","content":[{"type":"Text","text":"answer"}]}}),
                json!({"type":"task_complete","turn_id":id}),
            ] {
                writeln!(bytes, "{}", json!({"type":"event_msg","payload":v})).unwrap();
            }
        }
        let packed = zstd::stream::encode_all(&bytes[..], 1).unwrap();
        let v = rollout(
            zstd::stream::read::Decoder::new(&packed[..]).unwrap(),
            i64::MAX,
        )
        .unwrap();
        assert_eq!(v["data"][0]["id"], "22");
        assert_eq!(v["data"][19]["id"], "3");
        assert_eq!(v["nextCursor"], "lite-log:3");
        let v = rollout(&bytes[..], 3).unwrap();
        assert_eq!(v["data"][2]["id"], "0");
        assert!(v["nextCursor"].is_null());
        assert!(rollout(&bytes[..bytes.len() - 10], i64::MAX).is_err());
    }

    #[test]
    fn projected_history_is_keyset_paged_and_searchable_without_a_rollout() -> Result<()> {
        let root = std::env::temp_dir().join(format!("lite-index-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root)?;
        let id = uuid::Uuid::new_v4().to_string();
        let db = Connection::open(root.join("state_5.sqlite"))?;
        db.execute_batch("CREATE TABLE threads(id,cwd,preview,title,name,model,reasoning_effort,model_provider,created_at,updated_at,rollout_path,thread_section_id,daybreak_enabled,originator,git_sha,git_branch,git_origin_url,is_pinned,thread_source,attached_thread_parent_id,creator_account_id,creator_user_id,archived,recency_at_ms,updated_at_ms);")?;
        db.execute("INSERT INTO threads(id,cwd,preview,model_provider,created_at,updated_at,thread_source,archived) VALUES(?1,'C:/','sample','test',1,2,'user',0)",[&id])?;
        drop(db);
        let db = Connection::open(root.join("thread_history_1.sqlite"))?;
        db.execute_batch("CREATE TABLE thread_history_projection_state(thread_id,next_rollout_byte_offset,items_revision_byte_offset);
         CREATE TABLE thread_turns(thread_id,turn_id,rollout_ordinal,status,started_at,completed_at,duration_ms,error_json);
         CREATE TABLE thread_items(thread_id,turn_id,rollout_ordinal,item_json,item_type);")?;
        db.execute(
            "INSERT INTO thread_history_projection_state VALUES(?1,1,1)",
            [&id],
        )?;
        for n in 0..21i64 {
            let tid = n.to_string();
            db.execute(
                "INSERT INTO thread_turns VALUES(?1,?2,?3,'completed',1,2,1000,NULL)",
                params![id, tid, n],
            )?;
            let item = json!({"type":"agentMessage","id":tid,"text":format!("回答{n}")});
            db.execute(
                "INSERT INTO thread_items VALUES(?1,?2,?3,?4,'agentMessage')",
                params![id, tid, n, item.to_string()],
            )?;
        }
        drop(db);
        let v = read(&root, "thread/list", &json!({}))?;
        assert_eq!(v["data"][0]["id"], id);
        let recent = read(&root, "thread/turns/list", &json!({"threadId":id}))?;
        assert_eq!(recent["data"][0]["id"], "20");
        assert_eq!(recent["data"][19]["id"], "1");
        let older = read(
            &root,
            "thread/turns/list",
            &json!({"threadId":id,"cursor":recent["nextCursor"]}),
        )?;
        assert_eq!(older["data"][0]["id"], "0");
        assert!(older["nextCursor"].is_null());
        let hit = read(
            &root,
            "thread/searchOccurrences",
            &json!({"threadId":id,"searchTerm":"回答0"}),
        )?;
        assert_eq!(hit["data"][0]["turnId"], "0");
        assert!(read(&root, "thread/resume", &json!({"threadId":id})).is_err());
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
