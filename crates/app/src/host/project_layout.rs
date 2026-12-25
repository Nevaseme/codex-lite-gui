//! Lite's project layout only contains IDs. Never move folders or change threads.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

pub(super) const KEY: &str = "lite-paused-project-ids";

fn ids(value: &Value) -> impl Iterator<Item = &str> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

// Detach these records before project_rows checks the filesystem. Keep enough
// metadata to distinguish projects with identical names without touching a root.
pub(super) fn split(state: &mut Value) -> Vec<(String, String, Option<String>)> {
    let ranks: HashMap<String, usize> = ids(&state[KEY])
        .enumerate()
        .map(|(rank, id)| (id.to_owned(), rank))
        .collect();
    let mut paused = Vec::new();
    if !ranks.is_empty()
        && let Some(projects) = state["local-projects"].as_object_mut()
    {
        projects.retain(|_, row| {
            let Some(id) = row["id"].as_str().filter(|id| ranks.contains_key(*id)) else {
                return true;
            };
            let name = row["name"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(id);
            let root = row["rootPaths"][0].as_str().map(str::to_owned);
            paused.push((id.to_owned(), name.to_owned(), root));
            false
        });
        paused.sort_by_key(|(id, _, _)| ranks[id]);
    }
    paused
}

pub(super) fn arrange(
    state: &mut Value,
    id: &str,
    pause: bool,
    target: Option<&str>,
) -> Result<bool> {
    let projects = state["local-projects"]
        .as_object()
        .context("No registered projects")?;
    let mut all: Vec<_> = projects
        .values()
        .filter_map(|row| row["id"].as_str())
        .collect();
    let known: HashSet<_> = all.iter().copied().collect();
    ensure!(
        known.len() == all.len() && known.contains(id),
        "Project list changed"
    );
    ensure!(
        state[KEY].is_null() || state[KEY].is_array(),
        "Invalid paused project list"
    );
    let mut paused: Vec<_> = ids(&state[KEY]).filter(|p| known.contains(p)).collect();
    let was_paused = paused.contains(&id);
    if target == Some(id) || (target.is_none() && was_paused == pause) {
        return Ok(false);
    }
    if let Some(to) = target {
        ensure!(
            known.contains(to) && paused.contains(&to) == pause,
            "Project list changed"
        );
    }

    if let Some(to) = target.filter(|_| !pause) {
        let pinned = |key: &str| ids(&state["pinned-project-ids"]).any(|p| p == key);
        ensure!(
            pinned(id) == pinned(to),
            "固定した項目は常に先頭に表示されます。同じグループ内で移動するか、先に固定を解除してください。"
        );
    }
    let mut order = None;
    if let Some(to) = target.filter(|_| !pause) {
        let ranks: HashMap<_, _> = ids(&state["project-order"])
            .enumerate()
            .map(|(i, id)| (id, i))
            .collect();
        // Match the sidebar's stable order. An unranked new root comes first.
        all.sort_by_key(|p| ranks.get(p).copied());
        let index = all
            .iter()
            .position(|p| *p == to)
            .context("Target disappeared")?;
        let old = all
            .iter()
            .position(|p| *p == id)
            .context("Project disappeared")?;
        all.remove(old);
        all.insert(
            if was_paused && old < index {
                index - 1
            } else {
                index
            },
            id,
        );
        order = Some(json!(all));
    }
    let insert = target
        .filter(|_| pause)
        .and_then(|to| paused.iter().position(|p| *p == to));
    paused.retain(|p| *p != id);
    if pause {
        paused.insert(insert.unwrap_or(paused.len()).min(paused.len()), id);
    }
    let next = json!(paused);
    if let Some(order) = order {
        state["project-order"] = order;
    }
    if was_paused || pause {
        state[KEY] = next;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Value {
        json!({"local-projects":{
            "1":{"id":"a","name":"Alpha","rootPaths":["C:/Alpha"]},
            "2":{"id":"b","name":"Beta","rootPaths":["//offline/path"]},
            "3":{"id":"c","name":"Beta","rootPaths":["C:/Other"]}},
            "project-order":["a","b","c"],"pinned-project-ids":["a"],
            "thread-project-assignments":{"thread1":"b"}})
    }

    #[test]
    fn pause_restore_preserves_metadata_order_pins_and_chats() {
        let mut s = fixture();
        assert!(arrange(&mut s, "b", true, None).unwrap());
        assert!(!arrange(&mut s, "b", true, None).unwrap());
        let mut view = s.clone();
        assert_eq!(
            split(&mut view),
            [("b".into(), "Beta".into(), Some("//offline/path".into()))]
        );
        assert_eq!(view["local-projects"].as_object().unwrap().len(), 2);
        assert!(view["local-projects"].get("2").is_none());
        assert!(arrange(&mut s, "b", false, None).unwrap());
        assert!(split(&mut s.clone()).is_empty());
        s.as_object_mut().unwrap().remove(KEY);
        assert_eq!(s, fixture());
    }

    #[test]
    fn dragging_both_directions_and_between_groups() {
        let mut s = fixture();
        arrange(&mut s, "b", false, Some("c")).unwrap();
        assert_eq!(s["project-order"], json!(["a", "c", "b"]));
        arrange(&mut s, "b", false, Some("c")).unwrap();
        assert_eq!(s["project-order"], json!(["a", "b", "c"]));
        arrange(&mut s, "b", true, None).unwrap();
        arrange(&mut s, "c", true, Some("b")).unwrap();
        assert_eq!(s[KEY], json!(["c", "b"]));
        arrange(&mut s, "c", true, Some("b")).unwrap();
        assert_eq!(s[KEY], json!(["b", "c"]));
        arrange(&mut s, "c", false, None).unwrap();
        arrange(&mut s, "b", false, Some("c")).unwrap();
        assert_eq!(s["project-order"], json!(["a", "b", "c"]));
        assert_eq!(s[KEY], json!([]));
    }

    #[test]
    fn cross_pin_drop_cannot_silently_change_hidden_order() {
        for (from, to) in [("a", "b"), ("b", "a")] {
            let mut s = fixture();
            assert!(arrange(&mut s, from, false, Some(to)).is_err());
            assert_eq!(s, fixture());
        }
    }

    #[test]
    fn stale_or_invalid_drag_never_alters_storage() {
        let mut s = fixture();
        assert!(arrange(&mut s, "b", true, Some("gone")).is_err());
        assert!(arrange(&mut s, "gone", true, None).is_err());
        assert!(arrange(&mut s, "b", true, Some("a")).is_err());
        assert!(!arrange(&mut s, "b", false, Some("b")).unwrap());
        assert_eq!(s, fixture());
    }
}
