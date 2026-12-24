use crate::frontmatter;
use crate::properties::*;

const AWKWARD: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/awkward");

#[derive(serde::Deserialize)]
struct Fixture {
    read: Vec<(Vec<String>, String, Option<CellValue>)>,
}

fn closed(text: &str) -> Block<'_> {
    match read_front(text) {
        Front::Closed(block) => block,
        _ => panic!("no closed front matter: {text:?}"),
    }
}

fn front(lines: &[&str]) -> String {
    format!("---\n{}\n---\n", lines.join("\n"))
}

fn form_name(form: &Form) -> &'static str {
    match form {
        Form::Plain => "plain",
        Form::Double => "double",
        Form::Single => "single",
        Form::FlowList => "flow_list",
        Form::BlockList => "block_list",
        Form::Empty => "empty",
        Form::Unsupported => "unsupported",
    }
}

fn text(value: &str) -> Option<CellValue> {
    Some(CellValue::Text(value.into()))
}

/// The value of `key`, or `None` when it has none or the key is not there.
fn value_of(lines: &[&str], key: &str) -> Option<CellValue> {
    closed(&front(lines)).get(key).and_then(|e| e.value.clone())
}

fn unreadable(lines: &[&str], key: &str) -> bool {
    let source = front(lines);
    let block = closed(&source);
    matches!(block.get(key), Some(e) if e.form == Form::Unsupported && e.value.is_none())
}

#[test]
fn every_listed_form_is_read_as_listed() {
    let fixture: Fixture =
        serde_json::from_str(include_str!("../tests/fixtures/properties.json")).expect("fixture");
    assert!(fixture.read.len() > 100, "{}", fixture.read.len());
    let mut wrong = Vec::new();
    for (lines, form, value) in fixture.read {
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        let source = front(&lines);
        let block = closed(&source);
        let found = block
            .entries()
            .next()
            .map(|e| (e.key.as_str(), form_name(&e.form), e.value.clone()));
        let expected = Some(("a", form.as_str(), value));
        if found != expected {
            wrong.push(format!("{lines:?}: {found:?}, not {expected:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn other_lines_do_not_leak_into_a_value() {
    assert_eq!(value_of(&["a:", "  status: x"], "status"), None);
    assert_eq!(value_of(&["memo: |", "  status: 가짜"], "status"), None);
    assert_eq!(value_of(&["\"status\": a"], "status"), text("a"));
    assert_eq!(value_of(&["'it''s' : a"], "it's"), text("a"));
    assert_eq!(value_of(&["\"a: b\": c"], "a: b"), text("c"));
    assert_eq!(value_of(&["? a", "b: 1"], "b"), text("1"));
    assert_eq!(value_of(&["a: 1", "? b", "c: 2"], "c"), text("2"));
    assert!(unreadable(&["a: 1", "? b", "c: 2"], "a"));
    // A memo may hold quotes: they swallow nothing.
    assert_eq!(value_of(&["memo: |", "  \"open", "b: 1"], "b"), text("1"));
    // PyYAML lets a quote or a bracket run over unindented lines: nothing after it is certain.
    for open in [
        &["a: \"x", "b: y\""][..],
        &["a: 'x", "b: y'"],
        &["a: [x,", "b: y]"],
        &["a: {x: 1,", "b: y}"],
        &["a:", "  - 'x", "b: y'"],
        &["a:", "  c: \"x", "b: y\""],
        &["a: &n \"x", "b: y\""],
        &["? \"x", "b: y\""],
        &["? *n 'x", "b: y'"],
    ] {
        assert!(unreadable(open, "b"), "{open:?}");
    }
    // PyYAML breaks a line at these, so a comment can hide a key.
    for hidden in ['\r', '\u{85}', '\u{2028}', '\u{2029}'] {
        let comment = format!("# c{hidden}a: 2");
        assert!(unreadable(&["a: 1", &comment], "a"), "{hidden:?}");
    }
}

#[test]
fn line_numbers_and_borders_match_todays_reader() {
    let mut seen = 0;
    for file in std::fs::read_dir(AWKWARD).expect("fixtures") {
        let path = file.expect("fixture").path();
        let raw = std::fs::read_to_string(&path).expect("fixture");
        let source = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
        let taken = frontmatter::parse(source).1.len() != source.len();
        let found = matches!(read_front(source), Front::Closed(_));
        assert_eq!(found, taken, "{}", path.display());
        seen += 1;
    }
    assert!(seen >= 17, "{seen}");

    let lf = "---\n# c\na: 1\n\nb:\n  - x\na: \"2\"\nb: 3\n---\nbody\n";
    let crlf = lf.replace('\n', "\r\n");
    for source in [lf, &crlf] {
        let block = closed(source);
        let found: Vec<_> = block
            .entries()
            .map(|e| (e.key.as_str(), e.line, e.raw.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                ("a", 3, "1"),
                ("b", 5, "  - x"),
                ("a", 7, "\"2\""),
                ("b", 8, "3")
            ]
        );
        assert_eq!(block.get("a").map(|e| e.line), Some(3));
        assert_eq!(block.twice(), Some(("a", 3, 7)));
    }
    assert_eq!(closed("---\na: 1\n---").twice(), None);

    let open = std::fs::read_to_string(format!("{AWKWARD}/front-open.md")).expect("fixture");
    assert!(matches!(read_front(&open), Front::Open));
    for none in ["", "---", "a: 1\n", " ---\n---\n", "--- \n---\n"] {
        assert!(matches!(read_front(none), Front::None), "{none:?}");
    }
    let sized = |bytes: usize| format!("---\n#{}\n---\n", "x".repeat(bytes - 2));
    assert!(matches!(read_front(&sized(MAX_FRONT)), Front::Closed(_)));
    assert!(matches!(read_front(&sized(MAX_FRONT + 1)), Front::TooLarge));

    // The text of a value is cut at 200 characters, not bytes.
    let long = front(&[&format!("a: {}", "글".repeat(300))]);
    let block = closed(&long);
    assert_eq!(block.get("a").expect("a").raw, "글".repeat(200));
}

#[test]
fn no_cut_or_changed_input_stops_the_reader() {
    let source = "---\r\n\"키\\u00e9\": \"\\ud83d\\ude80 \\x41\" # c\r\n'q''': ['a', \"b\", c]\r\n\
                  목록:\r\n  - 'x'\r\n  - y\r\n? z\r\n---\r\nbody";
    let marks = [
        "", "\"", "'", "\\", "[", "]", "{", "-", ":", " ", "#", "\t", "\r", "\n", "?", "&", "|",
        "\u{2028}", "글",
    ];
    let cuts: Vec<usize> = source.char_indices().map(|(at, _)| at).collect();
    for &at in &cuts {
        let next = at + source[at..].chars().next().map_or(0, char::len_utf8);
        read_front(&source[..at]);
        for mark in marks {
            read_front(&format!("{}{mark}{}", &source[..at], &source[at..]));
            read_front(&format!("{}{mark}{}", &source[..at], &source[next..]));
        }
    }
    // Long runs of openers are read once, not once per opener.
    for run in ["- ", "a: ", "? ", "[", "\"", "'", "&a "] {
        let line = format!("a: 1\n{}", run.repeat(30_000 / run.len()));
        read_front(&front(&[&line]));
    }
}
