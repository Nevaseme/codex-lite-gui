//! The activity bootstrap can contain megabytes of escaped evaluations.
//! Retain just the booleans consumed by activity_access and security::load.
use anyhow::{Context, Result};
use serde::de::{self, Deserializer, IgnoredAny, MapAccess, Visitor};
use serde_json::{Value, json, value::RawValue};
use std::{collections::HashMap, fmt};

type Fields<'a> = HashMap<String, &'a RawValue>;

struct Flags<'a>(&'a str, &'a str);

impl<'de> Visitor<'de> for &Flags<'_> {
    type Value = (bool, bool);

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a feature_gates object")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
        let mut flags = (false, false);
        while let Some(name) = map.next_key::<String>()? {
            let slot = if name == self.0 {
                &mut flags.0
            } else if name == self.1 {
                &mut flags.1
            } else {
                map.next_value::<IgnoredAny>()?;
                continue;
            };
            let item: &RawValue = map.next_value()?;
            *slot = serde_json::from_str::<Fields<'_>>(item.get())
                .is_ok_and(|fields| fields.get("value").is_some_and(|v| v.get() == "true"));
        }
        Ok(flags)
    }
}

// Decode JSON-encoded payloads directly from serde's scratch buffer. Do not
// allocate another owned copy of the unescaped string.
struct Embedded<'a, F>(&'a F);

impl<T, F: Fn(&str) -> Result<T>> Visitor<'_> for Embedded<'_, F> {
    type Value = T;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON-encoded payload")
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<T, E> {
        self.0(value).map_err(E::custom)
    }
}

fn decode<T>(s: &str, parse: impl Fn(&str) -> Result<T>) -> Result<T> {
    if s.starts_with('"') {
        Ok(serde_json::Deserializer::from_str(s).deserialize_str(Embedded(&parse))?)
    } else {
        parse(s)
    }
}

pub(super) fn read(body: &str, activity: &str, security: &str) -> Result<Value> {
    let outer: Fields = serde_json::from_str(body)?;
    let flags = Flags(activity, security);
    let selected = |fields: &Fields<'_>| -> Result<(bool, bool)> {
        let raw = fields
            .get("feature_gates")
            .context("Statsig response has no feature gates")?;
        Ok(serde_json::Deserializer::from_str(raw.get()).deserialize_map(&flags)?)
    };
    let project = |fields: &Fields<'_>| -> Result<Value> {
        let (enabled, mut allowed) = selected(fields)?;
        // Access::from_evaluations gives a nested 'payload' precedence, even
        // when malformed or null. Never fall back to a more permissive flag.
        if let Some(inner) = fields.get("payload") {
            allowed =
                decode(inner.get(), |s| selected(&serde_json::from_str(s)?)).is_ok_and(|(_, v)| v);
        }
        Ok(json!({"feature_gates": {
            (activity): {"value": enabled}, (security): {"value": allowed}
        }}))
    };
    match outer.get("statsigPayload").map(|v| v.get()) {
        Some(raw) if raw.starts_with(['"', '{']) => {
            decode(raw, |s| project(&serde_json::from_str(s)?)).context("invalid Statsig payload")
        }
        _ => project(&outer),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projected_gates_match_bare_and_wrapped_bootstraps() {
        let base = json!({"feature_gates":{"a":{"value":true},"s":{"value":true},
            "unrelated":{"value":"x".repeat(50000)}},"configs":["x".repeat(50000)]});
        for body in [
            base.clone(),
            json!({"statsigPayload":base}),
            json!({"statsigPayload":base.to_string()}),
        ] {
            let out = read(&body.to_string(), "a", "s").unwrap();
            assert_eq!(
                out,
                json!({"feature_gates":{"a":{"value":true},"s":{"value":true}}})
            );
        }
    }

    #[test]
    fn invalid_or_ambiguous_values_never_grant_access() {
        for shadow in [
            Value::Null,
            json!(false),
            json!("broken"),
            json!({}),
            json!({"feature_gates":{"s":{"value":"true"}}}),
        ] {
            let body =
                json!({"feature_gates":{"a":{"value":1},"s":{"value":true}},"payload":shadow});
            let out = read(&body.to_string(), "a", "s").unwrap();
            assert_eq!(out["feature_gates"]["s"]["value"], false);
            assert_eq!(out["feature_gates"]["a"]["value"], false);
        }
        for bad in [
            r#"{}"#,
            r#"{"feature_gates":[]}"#,
            r#"{"statsigPayload":"{"}"#,
        ] {
            assert!(read(bad, "a", "s").is_err());
        }
        let body = json!({"feature_gates":{},"payload":json!({"feature_gates":{"s":{"value":true}}}).to_string()});
        assert_eq!(
            read(&body.to_string(), "a", "s").unwrap()["feature_gates"]["s"]["value"],
            true
        );
    }
}
