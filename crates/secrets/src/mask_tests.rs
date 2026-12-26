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
async fn a_log_ellipsis_does_not_turn_a_prefix_into_a_stored_value() {
    let store = store(&["owned stored value", "left[REDACTED]right"]).await;
    let known = store.open.known().await.expect("stored values");
    let text = "left[REDACTED]right owned st…";
    assert_eq!(known.find(text).as_slice(), std::slice::from_ref(&(0..19)));
    let masked = known.mask(text);
    assert_eq!(masked.text, "[REDACTED] owned st…");
    assert_eq!(masked.count, 1);
    assert_eq!(known.with_cut_titles().find(text), [0..19, 20..28]);
}

#[tokio::test]
async fn a_value_cut_in_its_middle_is_masked_before_the_sign_of_the_cut() {
    let store = store(&["owned stored value", "k\"ey of/the vault\nsecond line"]).await;
    let known = store
        .open
        .known()
        .await
        .expect("stored values")
        .with_cut_titles();
    for (text, expected) in [
        ("log in with owned stored v…", "log in with [REDACTED]…"),
        ("log in with owned st…", "log in with [REDACTED]…"),
        ("owned stored value…", "[REDACTED]…"),
        // Escaped, and a line of a longer value.
        ("?q=owned%20stored%20v…", "?q=[REDACTED]…"),
        (r#"{"t":"k\"ey of\/the…"#, r#"{"t":"[REDACTED]…"#),
        ("then second li…", "then [REDACTED]…"),
    ] {
        let masked = known.mask(text);
        assert_eq!((masked.text, masked.count), (expected.into(), 1));
        let again = known.mask(expected);
        assert_eq!((again.text, again.count), (expected.into(), 0));
    }
}

#[tokio::test]
async fn a_value_cut_inside_an_escape_is_masked_up_to_the_sign_of_the_cut() {
    let store = store(&["pass \"word\"/한🔑 end"]).await;
    let known = store
        .open
        .known()
        .await
        .expect("stored values")
        .with_cut_titles();
    // Letter by letter, as three writers escape the value.
    for letters in [
        r#"p a s s \u0020 \" w o r d \" \/ \ud55c \ud83d\udd11 \u0020 e \u006e d"#,
        "p a %73 s %20 %22 w o r d %22 %2F %ED%95%9C %F0%9F%94%91 %20 e %6e d",
        r#"p \u0061 s %73 + \" w %6F r d %22 \/ 한 \uD83D\uDD11 + e n %64"#,
    ] {
        let letters: Vec<&str> = letters.split(' ').collect();
        let written = letters.concat();
        // The first eight are one byte each: as much as is worth hiding.
        let enough = letters[..8].concat().len();
        for (at, _) in written.char_indices().chain([(written.len(), ' ')]) {
            let text = format!("log in with {}…", &written[..at]);
            let expected = match at >= enough {
                true => format!("log in with {MASK}…"),
                false => text.clone(),
            };
            assert_eq!(known.mask(&text).text, expected, "{text}");
            assert_eq!(known.mask(&expected).text, expected, "{text}");
        }
    }
}

#[tokio::test]
async fn an_ordinary_cut_text_stays_as_it_is() {
    let store = store(&["owned stored value", "hunter2"]).await;
    let known = store
        .open
        .known()
        .await
        .expect("stored values")
        .with_cut_titles();
    for text in [
        "fix the storage of the vault that is owned by the other te…",
        // Seven letters and fewer are too often an ordinary word.
        "log in with owned s…",
        "log in with hunt…",
        // Not cut there.
        "log in with owned stored v",
        "log in with owned stored v… and more",
        "…",
    ] {
        let masked = known.mask(text);
        assert_eq!((masked.text, masked.count), (text.into(), 0));
    }
}

#[tokio::test]
async fn a_short_value_counts_in_a_name_only_as_a_whole_part_of_it() {
    // In a name: `hunter2`, `pass-12`, `ab-1`, `ab1` and `a`.
    let store = store(&["Hunter2", "Pass_12!", "Ab+1", "Ab1", "비밀 A!"]).await;
    let known = store.open.known().await.expect("stored values");
    for (name, held) in [
        ("agent/log-in-with-hunter2-now", true),
        ("agent/hunter2", true),
        ("agent/hunter2-2", true),
        ("hunter2/fix", true),
        ("hunter2", true),
        ("agent/log-in-with-pass-12", true),
        ("agent/ab-1-again", true),
        ("agent/chunter2x", false),
        ("agent/log-in-with-hunter22", false),
        ("agent/my-xhunter2", false),
        ("agent/bypass-12", false),
        ("agent/pass/12", false),
        // Not the whole value.
        ("agent/log-in-with-hunter", false),
        // Three letters and fewer.
        ("agent/ab1", false),
        ("agent/a-plan", false),
    ] {
        assert_eq!(known.in_name(name), held, "{name}");
    }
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

#[tokio::test]
async fn a_value_with_other_escapes_is_masked() {
    let store = store(&[
        "p@ss/w&rd",
        "pä55wörd",
        "my key+1",
        "key-🔑-end",
        "say \"no\"\\\n/",
        "50%41/half",
        "dir\\new one",
    ])
    .await;
    for text in [
        // A URL and JSON, in both cases of the digits.
        "p%40ss%2Fw%26rd",
        "p%40ss%2fw%26rd",
        r"p@ss\/w\u0026rd",
        r"\u0070@ss\u002Fw\u0026r\u0064",
        r"p\u00e455w\u00F6rd",
        "p%C3%A455w%c3%b6rd",
        // Letters of each kind in one value, as a URL inside JSON has them.
        r"p%40ss\/w\u0026rd",
        r"p\u00e455w%C3%B6rd",
        "pä55w%C3%B6rd",
        // A space is `+` in a query, where a plus sign is escaped, and `%20` in a path.
        "my+key%2B1",
        "my%20key+1",
        r"my key\u002b1",
        // Beyond 16 bits a letter is two escapes.
        r"key-\ud83d\udd11-end",
        r"key-\uD83D\uDD11\u002dend",
        "key-%F0%9F%94%91-end",
        r#"say \"no\"\\\n\/"#,
        "say+%22no%22%5C%0A%2F",
        // What looks like an escape of the other kind belongs to the value.
        r"50%41\/half",
        "50%2541%2Fhalf",
        r"dir\new%20one",
        r"dir\\new\u0020one",
    ] {
        let whole = format!("a={text}&b");
        assert_eq!(
            mask(&store.open, &whole).await,
            (format!("a={MASK}&b"), 1),
            "{text}"
        );
    }
    for text in [
        r"p%4ss \u00e \u%41 100% \ud83d %",
        r"p%40ss%2Fw%27rd C:\path",
    ] {
        assert_eq!(mask(&store.open, text).await, (text.into(), 0));
    }
}

/// Every letter of a value plain or in one of its escapes, by the bits of `seed`.
fn written(value: &str, mut seed: u64) -> String {
    let mut next = |below: u64| {
        // xorshift: the same texts in each run.
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % below
    };
    let mut text = String::new();
    for letter in value.chars() {
        let upper = next(2) == 0;
        let digits = |n: u32, width: usize| {
            if upper {
                format!("{n:0width$X}")
            } else {
                format!("{n:0width$x}")
            }
        };
        match next(4) {
            // A writer that escapes at all escapes the letters that begin an escape.
            0 | 1 if !matches!(letter, '\\' | '%' | '+') => text.push(letter),
            2 => {
                let mut units = [0; 2];
                for unit in letter.encode_utf16(&mut units) {
                    text += &format!("\\u{}", digits((*unit).into(), 4));
                }
            }
            _ => {
                for byte in letter.encode_utf8(&mut [0; 4]).bytes() {
                    text += &format!("%{}", digits(byte.into(), 2));
                }
            }
        }
    }
    text
}

#[tokio::test]
async fn every_mix_of_escaped_and_plain_letters_is_found() {
    let values = ["p@ss/w&rd", "pä55wörd 키🔑값", "a+b\\n%41\"c\nd"];
    let store = store(&values).await;
    let known = store.open.known().await.expect("stored values");
    for value in values {
        for seed in 1..400 {
            let text = written(value, seed);
            // Neighbours that are escapes themselves stay whole.
            let whole = format!(r"\\%2F{text}\u003a%zz");
            let masked = known.mask(&whole);
            assert_eq!(
                (masked.text.as_str(), masked.count),
                (r"\\%2F[REDACTED]\u003a%zz", 1),
                "{whole}"
            );
        }
    }
}

#[tokio::test]
async fn no_half_escape_stays_beside_a_mark_and_masking_twice_changes_nothing() {
    // Values that begin or end inside an escape of the text, or change how the rest reads.
    let store = store(&[
        "x\\", "0026", "2F", "Abc", "\\\\\\", "\\n", "é", "D8", "RED", "%", "u00",
    ])
    .await;
    let known = store.open.known().await.expect("stored values");
    let pieces = [
        "\\",
        "\\\\",
        "x",
        "u0041bc",
        "\\u0026",
        "%2F",
        "%",
        "2",
        "F",
        "n",
        "é",
        "%C3",
        "%A9",
        "\\u00e9",
        "bc",
        "\\uD83D",
        "\\uDD11",
        "\\u",
        "[REDACTED]",
        " ",
        "+",
        "-",
        "aaaaaaaaaa.bbbbbbbbbb.cccccccccc",
    ];
    let escapes = escape_pattern();
    let mut seed = 7u64;
    for _ in 0..3000 {
        let mut text = String::new();
        for _ in 0..8 {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            text += pieces[(seed >> 33) as usize % pieces.len()];
        }
        let places = known.find(&text);
        let mut end = None;
        for place in &places {
            assert!(end < Some(place.start) && place.start < place.end, "{text}");
            assert!(text.get(place.clone()).is_some(), "{text}");
            end = Some(place.end);
        }
        let blank = text.replace(MASK, &"\0".repeat(MASK.len()));
        for escape in escapes.find_iter(&blank) {
            for place in &places {
                let cut = |at: usize| escape.start() < at && at < escape.end();
                assert!(!cut(place.start) && !cut(place.end), "{text}: {places:?}");
            }
        }
        let once = known.mask(&text).text;
        let twice = known.mask(&once);
        assert_eq!((twice.text, twice.count), (once, 0), "{text}");
    }
}
/// The JSON and URL escapes of a text, apart from how the search reads them.
fn escape_pattern() -> regex::Regex {
    let hex = "[0-9A-Fa-f]";
    let pattern = format!(
        r#"\\u[Dd][89ABab]{hex}{{2}}\\u[Dd][C-Fc-f]{hex}{{2}}|\\u{hex}{{4}}|\\["\\/bfnrt]|%{hex}{{2}}"#
    );
    regex::Regex::new(&pattern).expect("escape pattern")
}

#[tokio::test]
async fn a_short_value_with_a_line_break_is_masked_without_it() {
    let store = store(&["hunter2\n", "\r\npin 7\r\n", "ab\r\ncd", "ef\ngh", "\n"]).await;
    for (text, expected, count) in [
        ("pw=hunter2", "pw=[REDACTED]", 1),
        ("pw=hunter2 ok", "pw=[REDACTED] ok", 1),
        ("(pin 7)", "([REDACTED])", 1),
        ("pin%207", "[REDACTED]", 1),
        ("-ab\ncd-", "-[REDACTED]-", 1),
        ("-ab\r\ncd-", "-[REDACTED]-", 1),
        (r#""ab\ncd""#, r#""[REDACTED]""#, 1),
        ("-ef\r\ngh-", "-[REDACTED]-", 1),
        ("ef%0D%0Agh", "[REDACTED]", 1),
        ("ab cd", "ab cd", 0),
    ] {
        assert_eq!(mask(&store.open, text).await, (expected.into(), count));
    }
}

#[tokio::test]
async fn one_reading_of_the_store_serves_many_texts() {
    let store = store(&["owned-value"]).await;
    let known = store.open.known().await.expect("stored values");
    let text = "owned%2Dvalue, owned-value";
    assert_eq!(known.find(text), [0..13, 15..26]);
    let masked = known.mask(text);
    assert_eq!(masked.text, "[REDACTED], [REDACTED]");
    assert_eq!(masked.count, 2);
    assert!(matches!(
        store.locked.known().await.err(),
        Some(Fail::Domain(SecretsError::Locked))
    ));
}
