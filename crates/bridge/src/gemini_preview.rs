//! Decode only the two visible, version-zero text fields. Unsupported storage
//! falls through to session/load. Never read metadata or inferred reasoning.
use super::*;
use anyhow::{bail, ensure};

fn number(input: &mut &[u8]) -> Result<u64> {
    let mut n = 0;
    for shift in (0..64).step_by(7) {
        let (byte, rest) = input.split_first().context("missing varint")?;
        *input = rest;
        ensure!(shift < 63 || *byte <= 1);
        n |= u64::from(byte & 127) << shift;
        if byte & 128 == 0 {
            return Ok(n);
        }
    }
    bail!("oversize varint")
}
fn field(mut input: &[u8], id: u64) -> Result<&[u8]> {
    while !input.is_empty() {
        let tag = number(&mut input)?;
        ensure!(tag >= 8);
        let len = match tag & 7 {
            0 => {
                number(&mut input)?;
                continue;
            }
            1 => 8,
            2 => usize::try_from(number(&mut input)?)?,
            5 => 4,
            _ => bail!("unsupported wire type"),
        };
        let (bytes, rest) = input.split_at_checked(len).context("truncated field")?;
        if tag >> 3 == id && tag & 7 == 2 {
            return Ok(bytes);
        }
        input = rest;
    }
    bail!("missing text")
}
fn text(kind: i64, bytes: &[u8]) -> Result<&str> {
    let v = match kind {
        14 => field(field(bytes, 19)?, 2)?,
        15 => field(field(bytes, 20)?, 1)?,
        _ => bail!("unsupported message"),
    };
    let s = std::str::from_utf8(v)?;
    ensure!(!s.is_empty());
    Ok(s)
}
impl History {
    pub(crate) fn preview(
        &self,
        id: &str,
        cursor: Option<&str>,
        standalone: bool,
    ) -> Result<Thread> {
        let uuid = uuid::Uuid::parse_str(id)?;
        ensure!(uuid.to_string() == id);
        let cat = self.1.as_ref().context("missing catalog")?;
        let mut h = self.find(id)?.context("unknown thread")?;
        let dir = cat.root.join("conversations");
        let path = dir.join(format!("{id}.db"));
        ensure!(
            path.symlink_metadata()?.is_file()
                && path.canonicalize()?.starts_with(dir.canonicalize()?)
        );
        let mut db = crate::local::open(&path)?;
        let db = db.transaction()?;
        let end = match cursor {
            None => i64::MAX,
            Some(v) => v
                .strip_prefix("lite-agy:")
                .context("invalid cursor")?
                .parse()?,
        };
        let mut query = db.prepare(
            "SELECT idx FROM steps WHERE step_type=14 AND idx<?1 ORDER BY idx DESC LIMIT 21",
        )?;
        let ids = query
            .query_map([end], |r| r.get::<_, i64>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let start = *ids
            .iter()
            .take(crate::local::PAGE)
            .last()
            .context("empty")?;
        let more = ids.len() > crate::local::PAGE;
        let base = db.query_row(
            "SELECT count(*) FROM steps WHERE step_type=14 AND idx<?1",
            [start],
            |r| r.get::<_, i64>(0),
        )?;
        let mut query=db.prepare("SELECT step_type,step_format,step_payload FROM steps WHERE idx>=?1 AND idx<?2 AND step_type IN (14,15) ORDER BY idx")?;
        let mut rows = query.query([start, end])?;
        let mut turns = vec![];
        while let Some(row) = rows.next()? {
            ensure!(row.get::<_, i64>(1)? == 0);
            let kind = row.get::<_, i64>(0)?;
            let s = text(kind, row.get_ref(2)?.as_bytes()?)?;
            if kind == 14 {
                let tid = format!("{id}-turn-{}", base + turns.len() as i64 + 1);
                turns.push(json!({"id":tid,"items":[{"type":"userMessage","id":format!("{tid}-item-0"),"content":[{"type":"text","text":s}]}],"status":"completed"}));
            } else {
                let t = turns.last_mut().context("missing question")?;
                let key = format!(
                    "{}-item-{}",
                    t["id"].as_str().unwrap(),
                    t["items"].as_array().unwrap().len()
                );
                t["items"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"type":"agentMessage","id":key,"text":s}));
            }
        }
        ensure!(
            turns.len() == ids.len().min(crate::local::PAGE)
                && turns.iter().all(|v| v["items"][1].is_object())
        );
        h["turns"] = Value::Array(turns);
        if h["model"].is_null() {
            h["model"] = "gemini-restore".into();
        }
        if !standalone {
            prefix(&mut h["id"]);
            prefix(&mut h["model"]);
        }
        let mut t: Thread = serde_json::from_value(h)?;
        t.older_cursor = more.then(|| format!("lite-agy:{start}"));
        Ok(t)
    }
}
#[test]
fn visible_text_only() {
    assert_eq!(text(14, &[154, 1, 4, 18, 2, 65, 66]).unwrap(), "AB");
    assert_eq!(text(15, &[162, 1, 4, 10, 2, 67, 68]).unwrap(), "CD");
    assert!(text(15, &[162, 1, 4, 10, 3, 67, 68]).is_err());
    assert!(text(14, &[255; 12]).is_err());
    assert!(text(15, &[162, 1, 4, 66, 2, 67, 68]).is_err());
}
