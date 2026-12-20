//! Read-only projections for frequent sidebar and window startup queries.
//! Writes must keep using the complete original state.
use anyhow::Result;
use serde_json::{Map, Value, value::RawValue};
use std::collections::HashMap;

type Fields<'a> = HashMap<String, &'a RawValue>;

pub(super) fn select(bytes: &[u8], keys: &[&str], projects: bool) -> Result<Value> {
    let raw: Fields = serde_json::from_slice(bytes)?;
    let mut selected = Map::new();
    for &key in keys {
        if let Some(value) = raw.get(key) {
            selected.insert(key.to_owned(), serde_json::from_str(value.get())?);
        }
    }
    if projects && let Some(atoms) = raw.get("electron-persisted-atom-state") {
        let mut expansion = Map::new();
        if atoms.get().starts_with('{') {
            for (key, value) in serde_json::from_str::<Fields>(atoms.get())? {
                if key.starts_with("sidebar-project-expanded-v1-codex:") {
                    expansion.insert(key, serde_json::from_str(value.get())?);
                }
            }
        }
        selected.insert("electron-persisted-atom-state".into(), expansion.into());
    }
    Ok(Value::Object(selected))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unrelated_state_is_skipped_without_changing_project_order_or_expansion() {
        let saved = json!({
            "local-projects":{"b":{"name":"二"},"a":{"name":"一"}},
            "project-order":["b","a"],
            "electron-persisted-atom-state":{
                "sidebar-project-expanded-v1-codex:b":false, "other":"long".repeat(10000)
            },
            "absent":null,"other": ["unused"]
        });
        let bytes = serde_json::to_vec(&saved).unwrap();
        let reduced = select(&bytes, &["local-projects", "project-order"], true).unwrap();
        assert_eq!(reduced["project-order"], saved["project-order"]);
        assert_eq!(
            reduced["local-projects"].to_string(),
            saved["local-projects"].to_string()
        );
        assert_eq!(
            reduced["electron-persisted-atom-state"],
            json!({"sidebar-project-expanded-v1-codex:b":false})
        );
        assert_eq!(
            select(&bytes, &["absent", "unknown"], false).unwrap(),
            json!({"absent":null})
        );
        assert_eq!(
            select(&bytes, &["electron-persisted-atom-state"], false).unwrap()["electron-persisted-atom-state"],
            saved["electron-persisted-atom-state"]
        );
        assert!(select(b"[]", &[], false).is_err());
    }
}
