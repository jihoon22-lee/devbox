use crate::{
    SecretsError, SecretsService, SetSecret,
    crypto::Key,
    mask::{MASK, forms},
    store_tests::fixture,
};
use devbox_protocol::Fail;

const BEGIN: &str = "-----BEGIN OPENSSH PRIVATE KEY-----";
const END: &str = "-----END OPENSSH PRIVATE KEY-----";

struct Store {
    _home: tempfile::TempDir,
    open: SecretsService,
    /// The same store in a daemon that was not given the key.
    locked: SecretsService,
}
async fn store(values: &[&str]) -> Store {
    let (home, db, paths) = fixture();
    let locked = SecretsService::new(db.clone(), paths.clone());
    let open = SecretsService::with_key(db, paths, Key::from_bytes([5; 32]))
        .await
        .expect("fixture key");
    for (at, value) in values.iter().enumerate() {
        let name = format!("VALUE_{at}");
        let value = (*value).to_owned();
        open.set(SetSecret { name, value })
            .await
            .expect("fixture value");
    }
    Store {
        _home: home,
        open,
        locked,
    }
}
async fn mask(service: &SecretsService, text: &str) -> (String, u32) {
    let masked = service.mask_known(text).await.expect("masked text");
    (masked.text, masked.count)
}

#[tokio::test]
async fn a_stored_value_is_masked_in_all_three_forms() {
    let raw = "ow\"n\\ed\nx\u{1}";
    let json = serde_json::to_string(raw).expect("json");
    let debug = format!("{raw:?}");
    assert_ne!(json, debug);
    let store = store(&[raw]).await;
    for (text, expected) in [
        (format!("t={raw};"), format!("t={MASK};")),
        (format!("{{\"t\":{json}}}"), format!("{{\"t\":\"{MASK}\"}}")),
        (format!("Some({debug})"), format!("Some(\"{MASK}\")")),
    ] {
        assert_eq!(mask(&store.open, &text).await, (expected, 1));
    }
}

#[test]
fn a_form_that_is_the_value_itself_is_not_repeated() {
    let all = |value: &[u8]| forms(value).iter().map(|f| f.to_vec()).collect::<Vec<_>>();
    assert_eq!(all(b"plain"), [b"plain"]);
    assert_eq!(all("a\nb".as_bytes()), [&b"a\nb"[..], b"a\\nb", b"a\\nb"]);
    assert_eq!(all(b"\xff\n"), [b"\xff\n"]);
    assert!(all(b"").is_empty());
}

#[tokio::test]
async fn one_line_of_a_multi_line_value_is_masked() {
    let store = store(&["first-line-of-it\r\n  12345678\n1234567\nq\"uoted-line\n"]).await;
    for (text, expected, count) in [
        ("web | first-line-of-it", "web | [REDACTED]", 1),
        ("a 12345678 b", "a [REDACTED] b", 1),
        ("a 1234567 b", "a 1234567 b", 0),
        (r#"{"t":"q\"uoted-line"}"#, r#"{"t":"[REDACTED]"}"#, 1),
    ] {
        assert_eq!(mask(&store.open, text).await, (expected.into(), count));
    }
}

#[tokio::test]
async fn overlapping_and_touching_values_are_one_mask() {
    let store = store(&["abcd", "cdef", "touching"]).await;
    let text = "xabcdefy abcdtouching";
    assert_eq!(
        mask(&store.open, text).await,
        ("x[REDACTED]y [REDACTED]".into(), 2)
    );
    let found = store.open.find_known(text).await.ok();
    assert_eq!(found, Some(vec![1..7, 9..21]));
}

#[tokio::test]
async fn a_private_key_is_one_mask() {
    let store = store(&[]).await;
    let header = "-----BEGIN PRIVATE KEY-----";
    for (text, expected, count) in [
        (
            format!("before\n{BEGIN}\nAAAA\n{END}\nafter"),
            "before\n[REDACTED]\nafter",
            1,
        ),
        (
            format!("before\n{BEGIN}\nAAAA\nBBBB"),
            "before\n[REDACTED]",
            1,
        ),
        (format!("AAAA\n{END}\nafter"), "[REDACTED]\nafter", 1),
        // Two keys, and a second one whose first line was filtered out of the log.
        (
            format!("{BEGIN}\nA\n{END}\nmiddle\n{BEGIN}\nB\n{END}\nafter"),
            "[REDACTED]\nmiddle\n[REDACTED]\nafter",
            2,
        ),
        (
            format!("a\n{BEGIN}\nA\n{END}\nBBBB\n{END}\nafter"),
            "a\n[REDACTED]\nafter",
            1,
        ),
        // On one line of JSON, and right behind a token that takes the dashes of the header.
        (
            format!(r#"{{"k":"{header}\nAAAA\n{END}\n"}}"#),
            r#"{"k":"[REDACTED]\n"}"#,
            1,
        ),
        (
            format!("ghp_abcdefghijklmnop{BEGIN}\nAAAA"),
            "[REDACTED]",
            1,
        ),
    ] {
        assert_eq!(mask(&store.open, &text).await, (expected.into(), count));
    }
}

#[tokio::test]
async fn a_locked_store_with_values_masks_nothing_and_fails() {
    let store = store(&["owned-value"]).await;
    let text = "owned-value and ghp_abcdefghijklmnop";
    let failed = |error| matches!(error, Some(Fail::Domain(SecretsError::Locked)));
    assert!(failed(store.locked.mask_known(text).await.err()));
    assert!(failed(store.locked.find_known(text).await.err()));
}

#[tokio::test]
async fn a_locked_store_without_values_still_masks_tokens() {
    let store = store(&[]).await;
    assert_eq!(
        mask(&store.locked, "key ghp_abcdefghijklmnop.").await,
        ("key [REDACTED]".into(), 1)
    );
    assert_eq!(mask(&store.locked, "").await, (String::new(), 0));
}

#[tokio::test]
async fn an_empty_value_and_a_name_without_one_are_passed_over() {
    let store = store(&["", "gone-value"]).await;
    let name = "VALUE_1".to_owned();
    store
        .open
        .delete(crate::Name { name })
        .await
        .expect("name without a value");
    assert_eq!(
        mask(&store.open, "gone-value").await,
        ("gone-value".into(), 0)
    );
}

#[tokio::test]
async fn a_masked_text_stays_as_it_is() {
    let jwt = "aaaaaaaaaa.bbbbbbbbbb.cccccccccc";
    // Parts of the mask itself, one that ends at its edge, and values that touch or cut a token.
    let store = store(&[
        "RED",
        "ACTED",
        "] tail",
        "[",
        "zz.",
        "secret",
        "multi\nline-of-it",
    ])
    .await;
    for text in [
        "[REDACTED] tail RED and ACTED".to_owned(),
        "REDACTED [[REDACTED]] [REDACTED".to_owned(),
        format!("zz.{jwt} zz.sk-abcdefghijklmnop"),
        "{{secret:sk_abcdefghijklmnop}}".to_owned(),
        format!("line-of-it\n{BEGIN}\nRED\n{END}\n{jwt}"),
        format!("{END} {BEGIN}"),
        "한글 RED 한글".to_owned(),
    ] {
        let (once, count) = mask(&store.open, &text).await;
        assert!(count > 0, "{text}");
        assert_eq!(mask(&store.open, &once).await, (once.clone(), 0), "{text}");
        assert!(!once.contains("sk_abc") && !once.contains(jwt), "{once}");
    }
    assert_eq!(
        mask(&store.open, "a [REDACTED] b").await,
        ("a [REDACTED] b".into(), 0)
    );
}

#[tokio::test]
async fn more_values_than_a_run_may_have_are_not_searched() {
    let large = "v".repeat(256 * 1024);
    let store = store(&[&large, &large, &large, &large]).await;
    assert_eq!(mask(&store.open, "plain").await, ("plain".into(), 0));
    let value = "w".to_owned();
    store
        .open
        .set(SetSecret {
            name: "ONE_MORE".into(),
            value,
        })
        .await
        .expect("fixture value");
    let error = store.open.mask_known("plain").await.err();
    let Some(Fail::Internal(message)) = error else {
        panic!("too many values must be an internal failure");
    };
    assert_eq!(message, "search a text for stored secrets");
}
