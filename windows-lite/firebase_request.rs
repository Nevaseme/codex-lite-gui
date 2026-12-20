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
