use super::*;
use devbox_core::{Db, Env, Instance, Paths};
use devbox_protocol::Router;
use devbox_secrets::{SecretsMask, SetSecret, crypto::Key};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

const SECRET: &str = "owned-mask-value";

struct Store {
    _home: tempfile::TempDir,
    open: Router<SecretsService>,
    /// The same store in a daemon that was not given the key.
    locked: Router<SecretsService>,
    /// The same store in a daemon whose key is not that of the store.
    other: Router<SecretsService>,
}
async fn store(values: &[&str]) -> Store {
    struct Home(String);
    impl Env for Home {
        fn var(&self, key: &str) -> Option<String> {
            (key == "HOME").then(|| self.0.clone())
        }
        fn uid(&self) -> u32 {
            1000
        }
    }
    let home = tempfile::tempdir().expect("owned fixture home");
    let paths = Paths::resolve(
        Instance::parse("test-mask").expect("fixture instance"),
        &Home(home.path().display().to_string()),
    )
    .expect("fixture paths");
    paths.ensure_dirs().expect("fixture folders");
    let db = Db::open(
        &paths.db_path,
        &paths.backups_dir,
        "test",
        devbox_secrets::MIGRATIONS,
    )
    .expect("fixture database");
    let locked = SecretsService::new(db.clone(), paths.clone());
    let open = SecretsService::with_key(db.clone(), paths.clone(), Key::from_bytes([6; 32]))
        .await
        .expect("fixture key");
    for (at, value) in values.iter().enumerate() {
        let name = format!("VALUE_{at}");
        let value = (*value).to_owned();
        open.set(SetSecret { name, value })
            .await
            .expect("fixture value");
    }
    // There is no key where the store says that its own is.
    let other = SecretsService::new(db, paths);
    other.initialize().await.expect("look for the key");
    let routed = |secrets| {
        Router::new(Arc::new(secrets)).register::<SecretsMask, _, _>(
            |s: Arc<SecretsService>, _, p| async move { masked(&s, p).await },
        )
    };
    Store {
        _home: home,
        open: routed(open),
        locked: routed(locked),
        other: routed(other),
    }
}
/// The whole answer as it goes to the app.
async fn answer(router: &Router<SecretsService>, params: Value) -> Result<Value, Value> {
    let ctx = Ctx {
        channel: 1,
        cancel: CancellationToken::new(),
        streams: None,
    };
    let raw = serde_json::value::to_raw_value(&params).expect("params");
    match router.dispatch("secrets.mask", ctx, raw).await {
        Ok(result) => Ok(serde_json::from_str(result.get()).expect("answer")),
        Err(error) => Err(json!([error.error, error.diagnostic_id])),
    }
}
async fn mask(store: &Store, text: &str) -> (String, u64) {
    let answer = answer(&store.open, json!({ "text": text })).await;
    let answer = answer.expect("masked text");
    let text = answer["text"].as_str().expect("text").to_owned();
    (text, answer["count"].as_u64().expect("count"))
}

#[tokio::test]
async fn a_colour_code_does_not_hide_a_secret() {
    let store = store(&[SECRET]).await;
    let (head, tail) = SECRET.split_at(6);
    for inside in [
        "\x1b[1;31m",
        "\x1b[0m\x1b[38;5;9m",
        "\u{9b}31m",
        "\x1b]8;;https://example.test\x07",
        "\x1b]0;title\x1b\\",
        "\x1b(B",
        "\x1b\x1b[31m",
        "\0",
        "\r",
        "\x08\x7f",
        "\u{85}",
    ] {
        let text = format!("a\t{head}{inside}{tail}\nb");
        let expected = (format!("a\t{MASK}\nb"), 1);
        assert_eq!(mask(&store, &text).await, expected, "{inside:?}");
    }
}

#[tokio::test]
async fn what_is_taken_out_does_not_hide_a_secret() {
    let odd = "one\u{1}two-three";
    let store = store(&[SECRET, odd, "owned"]).await;
    for text in [
        // Without its own control character this value is another text.
        format!("<{odd}>"),
        // These take the first character of the value with them.
        format!("<\x1b{SECRET}>"),
        format!("<\x1b[{SECRET}>"),
        // A shorter value is in it as it came.
        SECRET.replace("owned-", "<owned-\x1b[31m") + ">",
    ] {
        let expected = (format!("<{MASK}>"), 1);
        assert_eq!(mask(&store, &text).await, expected, "{text:?}");
    }
}

#[tokio::test]
async fn an_answer_has_no_control_character_but_tabs_and_line_feeds() {
    let store = store(&[]).await;
    let text = "\x1b[1mok\x1b[0m\ta\r\nb\rc\x7f\u{85}\u{9c}\0\x1b[";
    assert_eq!(mask(&store, text).await, ("ok\ta\nbc[".into(), 0));
    assert_eq!(mask(&store, "한글 😀\n").await, ("한글 😀\n".into(), 0));
}

#[tokio::test]
async fn a_value_of_several_lines_is_found_in_both_line_endings() {
    let store = store(&["one\r\ntwo\r\nsix"]).await;
    for text in ["one\r\ntwo\r\nsix", "one\ntwo\nsix", "one\ntw\ro\nsix"] {
        let expected = (format!("<{MASK}>"), 1);
        assert_eq!(mask(&store, &format!("<{text}>")).await, expected);
    }
}

#[tokio::test]
async fn a_text_that_is_too_long_is_refused() {
    let store = store(&[SECRET]).await;
    let text = "가".repeat(MASK_BYTES / 3) + "a";
    assert_eq!(text.len(), MASK_BYTES);
    assert_eq!(mask(&store, &text).await, (text.clone(), 0));
    // Counted as it came: what is taken out counts too.
    let refused = answer(&store.open, json!({ "text": text + "\0" })).await;
    let refused = refused.expect_err("too long");
    assert_eq!(refused[0]["code"], "secrets.invalid_input");
    assert!(!refused.to_string().contains("가가"));
}

#[tokio::test]
async fn a_store_that_cannot_be_read_gives_no_text_back() {
    let store = store(&[SECRET]).await;
    let text = json!({ "text": format!("before {SECRET} behind") });
    for (router, code) in [
        (&store.locked, "secrets_locked"),
        (&store.other, "secrets.key_mismatch"),
    ] {
        let refused = answer(router, text.clone()).await.expect_err("no text");
        assert_eq!(refused[0]["code"], code);
        for part in [SECRET, "before", "behind"] {
            assert!(!refused.to_string().contains(part), "{code}: {part}");
        }
    }
    let wrong = json!({ "text": SECRET, SECRET: 1 });
    let refused = answer(&store.open, wrong).await.expect_err("wrong shape");
    assert_eq!(refused[0]["code"], "invalid_params");
    assert!(!refused.to_string().contains(SECRET));
}

#[tokio::test]
async fn a_locked_store_without_a_value_still_masks_known_tokens() {
    let store = store(&[]).await;
    let token = format!("ghp_{}", "a1".repeat(18));
    let answer = answer(&store.locked, json!({ "text": format!("t={token}") })).await;
    assert_eq!(
        answer,
        Ok(json!({ "text": format!("t={MASK}"), "count": 1 }))
    );
}

#[tokio::test]
async fn the_same_search_sees_escapes_colours_and_line_breaks() {
    let store = store(&[SECRET, "one\u{1}two-three"]).await;
    for text in [
        r"owned-\u001b[31mmask-value",
        "owned-%00mask-value",
        "owned-\nmask-value",
        "owned-\tmask-value",
        "owned-\x1bmask-value",
        "one\u{1}two-\x1b[31mthree",
        r"ow%6Eed-\u001b[31mmas\tk-%76alue",
    ] {
        assert_eq!(
            mask(&store, &format!("한 {text} 끝")).await,
            (format!("한 {MASK} 끝"), 1),
            "{text:?}"
        );
    }
    let near = r"owned-\u001b[31mmask-valux %00";
    assert_eq!(mask(&store, near).await, (near.into(), 0));
}

#[tokio::test]
async fn incomplete_sequences_lose_only_the_escape() {
    let store = store(&[]).await;
    let text = "\x1b[31m색\x1b[0m\t문자\r\n\x1b한글\x1b\n\x1b\t\x1b[3\x1b[31m끝\x1b]0;title\x1b[0m\n다음\x1b]미완성";
    let plain = "색\t문자\n한글\n\t[3끝]0;title\n다음]미완성";
    assert_eq!(mask(&store, text).await, (plain.into(), 0));
}

#[tokio::test]
async fn a_token_starts_on_the_next_visible_line() {
    let store = store(&[]).await;
    assert_eq!(
        mask(&store, "status\nsk-abcdef\rghijkl").await,
        (format!("status\n{MASK}"), 1)
    );
}

#[tokio::test]
async fn a_token_ends_at_the_visible_line_break() {
    let store = store(&[]).await;
    assert_eq!(
        mask(&store, "ghp_abcdefghijkl\nresult: ok").await,
        (format!("{MASK}\nresult: ok"), 1)
    );
}

#[tokio::test]
async fn a_value_inside_a_removed_title_still_counts() {
    let store = store(&[SECRET]).await;
    assert_eq!(
        mask(&store, &format!("ok\x1b]0;{SECRET}\x07")).await,
        (format!("ok{MASK}"), 1)
    );
}

#[tokio::test]
async fn the_whole_handover_source_is_masked_before_the_section_cut() {
    let value = "v".repeat(14 * 1024);
    let store = store(&[&value]).await;
    assert_eq!(
        mask(&store, &format!("goal {value}")).await,
        (format!("goal {MASK}"), 1)
    );
}
