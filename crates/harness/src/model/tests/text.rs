use crate::model::text::{clean, short_id, visible};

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
    assert_eq!(visible("한 é 😀"), "한 é 😀");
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
