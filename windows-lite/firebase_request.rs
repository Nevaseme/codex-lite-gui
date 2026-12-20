//! Explicit prefix on the first user message. The same test applies to a
//! resumed conversation's preview. No draft text is sent to the broker.
pub(crate) fn requests_firebase(message: &str) -> bool {
    let Some(first) = message.split_whitespace().next() else {
        return false;
    };
    first.eq_ignore_ascii_case("@firebase")
        || first.starts_with("Firebase：")
        || first.starts_with("Firebase:")
        || first.starts_with("$firebase-")
        || first.starts_with("$firebase:")
        || first.starts_with("[$firebase:")
}

#[test]
fn requires_intent_at_the_start_of_the_request() {
    for msg in [
        "@Firebase 構成を確認",
        "  Firebase：構成を確認",
        "Firebase: configure",
        "$firebase-basics",
        "[$firebase:firebase-basics](file)",
    ] {
        assert!(requests_firebase(msg));
    }
    for msg in [
        "",
        "Firebaseとは？",
        "説明に @firebase と書く",
        "a@firebase",
        "@firebase-test",
        "/shell firebase deploy",
        "$firebase",
    ] {
        assert!(!requests_firebase(msg));
    }
}

/// Only explicit tokens at the beginning of a request can opt into a plugin.
/// Never forward message text or a command to the session manager.
pub(crate) fn requested<'a>(
    message: &str,
    modes: impl Iterator<Item = (&'a str, &'a str)>,
) -> Vec<String> {
    let demand: Vec<&str> = modes
        .filter_map(|(id, mode)| (mode == "demand").then_some(id))
        .collect();
    let mut picked: Vec<String> = Vec::new();
    for token in message.split_whitespace().take(32) {
        let matches: Vec<_> = demand
            .iter()
            .copied()
            .filter(|id| {
                let name = id.split_once('@').map_or(*id, |(name, _)| name);
                let tag = token.strip_prefix('@').unwrap_or("");
                let skill = token
                    .trim_start_matches('[')
                    .strip_prefix('$')
                    .and_then(|t| t.split_once(':'))
                    .map(|v| v.0);
                tag.eq_ignore_ascii_case(id)
                    || tag.eq_ignore_ascii_case(name)
                    || skill.is_some_and(|s| s.eq_ignore_ascii_case(name))
                    || token
                        .split_once("](plugin://")
                        .is_some_and(|(_, link)| link.strip_suffix(')') == Some(*id))
                    || (*id == "firebase@openai-curated-remote" && requests_firebase(token))
            })
            .collect();
        if matches.len() != 1 {
            break;
        }
        if !picked.iter().any(|id| id == matches[0]) {
            picked.push(matches[0].to_owned());
        }
    }
    picked
}

#[test]
fn explicit_plugin_tokens_are_bounded_and_scoped() {
    fn pick(text: &str) -> Vec<String> {
        requested(
            text,
            [
                ("one@market", "demand"),
                ("two@market", "demand"),
                ("both@a", "demand"),
                ("both@b", "demand"),
                ("stop@market", "off"),
                ("firebase@openai-curated-remote", "demand"),
            ]
            .into_iter(),
        )
    }
    assert_eq!(pick("@ONE @two @one 作業"), ["one@market", "two@market"]);
    assert_eq!(pick("[$two:skill](file)"), ["two@market"]);
    assert_eq!(pick("[@One](plugin://one@market)"), ["one@market"]);
    assert_eq!(pick("Firebase：確認"), ["firebase@openai-curated-remote"]);
    assert_eq!(pick("@both@a"), ["both@a"]);
    for text in ["@both", "文中 @one", "@one-more", "@stop", ""] {
        assert!(pick(text).is_empty());
    }
}
