use crate::model::text::{Cleaner, clean, mend_surrogates, patch, short_id, visible};
use std::borrow::Cow;

#[test]
fn terminal_sequences_are_cleaned_away() {
    let table = [
        ("\u{1b}[31mred\u{1b}[0m\r\nok\u{7}", "red\nok"),
        ("10%\r20%\r30%\n", "30%\n"),
        ("a\nold\rnew", "a\nnew"),
        ("a\r\r\nb", "a\nb"),
        ("\u{1b}]0;title\u{7}x\u{1b}]8;;u\u{1b}\\y", "xy"),
        ("\u{1b}Pq#0\u{1b}\\z\u{9b}1mw", "zw"),
        ("\u{1b}(Bk\u{1b}7l\u{85}m\tn", "klm\tn"),
        ("cut\u{1b}[3", "cut"),
        ("cut\u{1b}]0;never ends\nmore", "cut"),
        ("cut\u{1b}", "cut"),
        ("\u{1b}[1\nkept", "\nkept"),
        // A CR removes only what is then written over.
        ("done\r", "done"),
        ("text\r\u{1b}[0m\n", "text\n"),
        ("text\r\u{7}\r\nnext", "text\nnext"),
        ("old\r\u{1b}[2Knew", "new"),
        ("old\r\tx", "\tx"),
    ];
    for (input, expected) in table {
        assert_eq!(clean(input), expected, "{input:?}");
    }
}

#[test]
fn what_a_request_shows_hides_nothing() {
    assert_eq!(visible("rm\u{202e}x"), "rm\\u{202e}x");
    assert_eq!(visible("a\u{1b}[0m\r\n\tb"), "a\\u{1b}[0m\\u{d}\n\tb");
    for hidden in [
        '\u{200e}', '\u{200f}', '\u{202a}', '\u{2066}', '\u{2069}', '\u{200b}', '\u{feff}',
        '\u{9b}', '\u{0}',
    ] {
        assert_eq!(
            visible(&hidden.to_string()),
            format!("\\u{{{:x}}}", hidden as u32)
        );
    }
    let blank = [
        0x115f, 0x1160, 0x17b4, 0x17b5, 0x180b, 0x180f, 0x206a, 0x206f, 0x2800, 0x3164, 0xfe00,
        0xfe0f, 0xffa0, 0xfff0, 0xfffb, 0x1bca0, 0x1bca3, 0x1d173, 0x1d17a, 0xe0000, 0xe0100,
        0xe0fff,
    ];
    for hidden in blank.map(|code| char::from_u32(code).expect("a character")) {
        let shown = format!("a\\u{{{:x}}}b", hidden as u32);
        assert_eq!(visible(&format!("a{hidden}b")), shown);
    }
    assert_eq!(visible("한 é 😀"), "한 é 😀");
    // The selector stays where it only picks how an emoji is drawn.
    for emoji in [
        "⚠\u{fe0f}",
        "❤\u{fe0f}",
        "©\u{fe0f}",
        "🖥\u{fe0f}",
        "⬆\u{fe0f}",
    ] {
        assert_eq!(visible(emoji), emoji);
    }
    assert_eq!(visible("⚠\u{fe0f}\u{fe0f}"), "⚠\u{fe0f}\\u{fe0f}");
    assert_eq!(visible("\u{fe0f}"), "\\u{fe0f}");
}

#[test]
fn long_ids_become_their_digest() {
    assert_eq!(short_id(&"a".repeat(256)), "a".repeat(256));
    let short = short_id(&"a".repeat(257));
    assert_eq!(short.len(), 64);
    assert!(
        short
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    );
    assert_ne!(short, short_id(&"b".repeat(257)));
}

fn pieces(texts: &[&str]) -> Vec<String> {
    let mut cleaner = Cleaner::default();
    texts.iter().map(|text| cleaner.push(text)).collect()
}

#[test]
fn a_text_split_anywhere_cleans_the_same() {
    let texts = [
        "\u{1b}[31mred\u{1b}[0m plain",
        "a\u{1b}]0;title\u{7}b",
        "a\u{1b}]8;;u\u{1b}\\b\u{1b}Pq\u{1b}\\c",
        "one\r\ntwo\r\n",
        "\r10%\r\n",
        "done\r",
        "text\r\u{1b}[0m\nmore",
        "한글 😀 \u{1b}(B끝",
        "a\u{9b}1mb\u{9d}x\u{9c}c",
        "cut\u{1b}]0;never ends",
    ];
    for text in texts {
        for (at, _) in text.char_indices() {
            let (first, second) = text.split_at(at);
            // The daemon may restart between any two pieces.
            let mut cleaner = Cleaner::default();
            let mut joined = cleaner.push(first);
            let saved = serde_json::to_string(&cleaner).expect("save");
            let mut loaded: Cleaner = serde_json::from_str(&saved).expect("load");
            assert_eq!(loaded, cleaner);
            joined.push_str(&loaded.push(second));
            assert_eq!(joined, clean(text), "{first:?} {second:?}");
        }
    }
}

#[test]
fn a_piece_cannot_take_back_what_was_given_out() {
    assert_eq!(pieces(&["10%", "\r20%"]), ["10%", "\n20%"]);
    assert_eq!(pieces(&["10%\r", "20%"]), ["10%", "\n20%"]);
    assert_eq!(pieces(&["a\r", "\nb"]), ["a", "\nb"]);
    assert_eq!(pieces(&["a\n", "b\rc"]), ["a\n", "c"]);
    assert_eq!(pieces(&["a", "b\rc", "\rd"]), ["a", "\nc", "\nd"]);
    // An unfinished sequence is not text while it is within its limit.
    let long = "x".repeat(4_000);
    assert_eq!(pieces(&["a\u{1b}]", &long, "\u{7}b"]), ["a", "", "b"]);
}

#[test]
fn a_string_sequence_without_an_end_is_over_after_its_limit() {
    let starts = [
        "\u{1b}]", "\u{1b}P", "\u{1b}X", "\u{1b}^", "\u{1b}_", "\u{90}", "\u{98}", "\u{9d}",
        "\u{9e}", "\u{9f}",
    ];
    for start in starts {
        let text = format!("a{start}{}b", "x".repeat(4096));
        assert_eq!(clean(&text), "ab", "{start:?}");
        let around = (1..6).chain(text.len() - 6..text.len());
        for at in around.filter(|at| text.is_char_boundary(*at)) {
            let (first, second) = text.split_at(at);
            assert_eq!(pieces(&[first, second]).concat(), "ab", "{start:?} {at}");
        }
    }
    let one_more = format!("a\u{1b}]{}b", "x".repeat(4097));
    assert_eq!(clean(&one_more), "axb");
    for (length, end) in [(4095, "\u{7}"), (4000, "\u{1b}\\"), (4095, "\u{1b}\\")] {
        let text = format!("a\u{1b}]{}{end}b", "x".repeat(length));
        assert_eq!(clean(&text), "ab", "{length} {end:?}");
    }
}

#[test]
fn can_and_sub_end_any_sequence() {
    for stop in ['\u{18}', '\u{1a}'] {
        for start in [
            "\u{1b}",
            "\u{1b}(",
            "\u{1b}[1;",
            "\u{1b}]xx",
            "\u{1b}Pxx\u{1b}",
        ] {
            let text = format!("a{start}{stop}b");
            assert_eq!(clean(&text), "ab", "{text:?}");
        }
    }
}

#[test]
fn a_saved_cleaner_leaves_out_what_is_default() {
    let mut cleaner = Cleaner::default();
    let saved = |cleaner: &Cleaner| serde_json::to_value(cleaner).expect("save");
    assert_eq!(saved(&cleaner), serde_json::json!({}));
    cleaner.push("a\r\u{1b}]xy");
    let all = serde_json::json!({"state": "str", "returned": true, "given": true, "taken": 2});
    assert_eq!(saved(&cleaner), all);
}

#[test]
fn a_diff_keeps_every_character_that_was_written() {
    let table = [
        ("a\r\nb\r\n", "a\nb\n"),
        ("+rm x\rsafe\n", "+rm x\\u{d}safe\n"),
        (
            "+a\u{1b}]0;never ends\n+b\n",
            "+a\\u{1b}]0;never ends\n+b\n",
        ),
        ("done\r", "done\\u{d}"),
        // A change of nothing but the line ending must not look like none.
        ("-a\r\n+a\n", "-a\\u{d}\n+a\n"),
        // The diff's own lines say nothing of how the file's lines end.
        ("@@ -1 +1 @@\n-a\r\n+b\r\n", "@@ -1 +1 @@\n-a\n+b\n"),
    ];
    for (input, expected) in table {
        assert_eq!(patch(input), expected, "{input:?}");
    }
}

#[test]
fn a_surrogate_without_its_other_half_is_replaced() {
    let table = [
        (r#""a\ud83d""#, r#""a\ufffd""#),
        (r#""\udc00b""#, r#""\ufffdb""#),
        (r#""\uD83D\uD83D\uDE00""#, r#""\ufffd\uD83D\uDE00""#),
        (r#""\ud83dA\\\udfff""#, r#""\ufffdA\\\ufffd""#),
    ];
    for (input, expected) in table {
        let mended = mend_surrogates(input.as_bytes());
        assert_eq!(mended.as_ref(), expected.as_bytes(), "{input}");
    }
    // Pairs, an escaped backslash and a cut line stay, and nothing is copied.
    for kept in [
        r#""\ud83d\ude00""#,
        r#""\\ud83d\n""#,
        r#""\u00e9\"#,
        r#""\ud8"#,
    ] {
        let mended = mend_surrogates(kept.as_bytes());
        assert!(matches!(mended, Cow::Borrowed(_)), "{kept}");
    }
}
