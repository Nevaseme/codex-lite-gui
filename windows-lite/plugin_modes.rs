//! Stored only in the current Windows user's Lite host settings.
//! Plugin IDs are data, never raw TOML or arbitrary command fragments.
use serde_json::Value;

pub const KEY: &str = "lite-plugin-modes";

pub fn valid_id(id: &str) -> bool {
    let Some((name, source)) = id.split_once('@') else {
        return false;
    };
    [name, source].iter().all(|part| {
        !part.is_empty()
            && part.len() <= 160
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    })
}

pub fn valid_mode(mode: &str) -> bool {
    matches!(mode, "always" | "demand" | "off")
}

pub fn entries(value: &Value) -> impl Iterator<Item = (&str, &str)> {
    value
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(id, value)| {
            let mode = value.as_str()?;
            (valid_id(id) && valid_mode(mode)).then_some((id.as_str(), mode))
        })
}

#[test]
fn reject_policy_injection_and_bad_values() {
    let value = serde_json::json!({
        "foo@source":"off","bar@source":"always","baz@source":"demand",
        "foo@source.enabled":"always","a=b@local":"always","a@b@c":"off",
        "a@":"always","a@b":"sometimes","other":"off","@b":"demand"
    });
    assert_eq!(entries(&value).count(), 3);
    assert_eq!(entries(&Value::Null).count(), 0);
}
