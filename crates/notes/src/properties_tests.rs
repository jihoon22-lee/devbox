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
        // A comment may start right after an opener, a comma or a closer.
        &["a: [#x]", "b: y]"],
        &["a: [x,#y]", "b: z]"],
        &["a: {#x}", "b: y}"],
        &["a: [[x]#]", "b: y]"],
        &["a: [\"x\"#]", "b: y]"],
        &["a: [x, # ]", "b: y]"],
        // A quote behind an anchor or a `?` in brackets hides the bracket after it.
        &["a: [&n \"]\",", "b: y]"],
        &["a: [? \"]\",", "b: y]"],
        // Closed with more behind it.
        &["a: \"x", "  y\" \"z", "b: w\""],
        // `\"bar` goes on the plain `foo`: the quote that seems to close opens one.
        &["a:", "  p: foo", "    \"bar", "  q: [x, \"", "b: y\"]"],
        // `foo` goes on over every line deeper than `p`, not only deeper than itself.
        &[
            "a:",
            "  p:",
            "      foo",
            "    \"bar",
            "  q: [x, \"",
            "b: y\"]",
        ],
        &[
            "a:",
            "  p:",
            "      foo",
            "    - \"bar",
            "  q: [x, \"",
            "b: y\"]",
        ],
        // The colon ends a comment, not a name.
        &[
            "a:",
            "  p: | # note:",
            "    \"bar",
            "  q: [x, \"",
            "b: y\"]",
        ],
        // In brackets a `:` that starts a token marks a value, and a quote opens after it.
        &["a: [? :\"]", "b: x\" ]"],
        &["a: [&n:\"]", "b: x\" ]"],
        &["a: [? k # c", "  :\"]", "b: x\"]"],
        // `''` leaves the quote open.
        &["a: '인용''z", "b: y'"],
    ] {
        assert!(unreadable(open, "b"), "{open:?}");
    }
    // `"bar` is more of the plain `foo`, so `b` stands by itself, as PyYAML reads it.
    assert_eq!(
        value_of(&["a: foo", "  \"bar", "  \"", "b: y\""], "b"),
        text("y\"")
    );
    // A value that closes on its own indented lines ends there.
    for folded in [
        &["memo: \"long text", "  goes on\""][..],
        &["memo: '재시작 후 로그 점검: …", "  것이 많다 …'"],
        &["tags: [a,", "  b]"],
        &["tags:", "  [", "    aaa,", "    bbb,", "  ]"],
        &["refs:", "  - \"a", "    b\""],
        &["refs:", "- 'a", "", "  # b'", "- c"],
        &["tags: [a, # ]", "  b] # c"],
        &["tags:", "  {a: 1,", "# c", "  b: 2}"],
        &["refs:", "  - a b", "  - [x, y] # c", "  -", "  - 'z'"],
    ] {
        let lines = [folded, &["status: todo", "due: 2026-12-30"]].concat();
        let key = folded[0].split(':').next().expect("name");
        assert_eq!(value_of(&lines, "status"), text("todo"), "{folded:?}");
        assert_eq!(value_of(&lines, "due"), text("2026-12-30"), "{folded:?}");
        assert!(unreadable(&lines, key), "{folded:?}");
    }
    // Other shapes that are certain: the keys after them are read.
    for certain in [
        &["m:", "  k: 1"][..],
        &["people:", "  - name: x"],
        &["m:", "  - \"x\": y"],
        &["m: |-", "  \"open", "  [x: y"][..],
        &["m: >2 # note:", "  text:"],
        &["m: first", "  second ? line", "", "  - third"],
        &["m:", "  first", "  second"],
        &["m:", "- a long", "  text", "- b"],
        &["tags: [왜?, 할일]"],
        &["refs: [https://a.b/c?d=1]"],
        &["m: {u: https://a.b/c?d=1}"],
        // In a plain text that goes on, quotes, brackets and `#` open nothing.
        &["memo: I think that", "  it's fine"],
        &["memo: 지난주에 정리한", "  [긴급] 항목"],
        &["memo: 지난주에 정리한", "  C# 코드"],
        &["m:", "- I think that", "  it's fine", "- b"],
        &["m:", "  - 지난주에 정리한", "    [긴급] \"항목 C# {x"],
        &["m:", "  - a", "   \"b"],
        &["m:", "- a", "", "  it's b"],
        &["m: first", "  # c", "  second #"],
    ] {
        let lines = [certain, &["status: todo"]].concat();
        assert_eq!(value_of(&lines, "status"), text("todo"), "{certain:?}");
    }
    // Text after a value that closed on its line spoils that key only.
    for titled in [
        &["title: [긴급] 서버 점검"][..],
        &["title: \"인용\" 뒤의 글"],
        &["source: [제목](https://a.b)"],
        &["title: {{title}} 회의"],
        &["refs:", "  - [긴급] 점검"],
        &["refs:", "- \"인용\" 뒤", "- b"],
        &["refs:", "  [긴급] 점검"],
    ] {
        let lines = [titled, &["status: todo"]].concat();
        let key = titled[0].split(':').next().expect("name");
        assert_eq!(value_of(&lines, "status"), text("todo"), "{titled:?}");
        assert!(unreadable(&lines, key), "{titled:?}");
    }
    // An unclosed or unrecognized shape still leaves later keys unread.
    for uncertain in [
        &["m: first", "- second"][..],
        &["m: first", "  it's: x"],
        &["m: first", "  more:"],
        &["m:", "  - first", "    it's: x"],
        &["m:", "  - first", "    more:"],
        // A colon after the closer makes it a name.
        &["m: \"x\" : y"],
        &["m: [x]:y"],
        &["m: \"x\"", "  y"],
        &["m: &n |", "  x"],
        &["m:", "  -", "   b"],
        &["m:", "  - \"a", "  b\""],
        &["m: [a,", "b]"],
    ] {
        let lines = [uncertain, &["status: todo"]].concat();
        assert!(unreadable(&lines, "status"), "{uncertain:?}");
    }
    // PyYAML breaks a line at these, so a comment can hide a key.
    for hidden in ['\r', '\u{85}', '\u{2028}', '\u{2029}'] {
        let comment = format!("# c{hidden}a: 2");
        assert!(unreadable(&["a: 1", &comment], "a"), "{hidden:?}");
        // What follows can be no key, fence or opener: only its own property suffers.
        let memo = format!("memo: a{hidden}b");
        let lines = [memo.as_str(), "status: todo"];
        assert!(unreadable(&lines, "memo"), "{hidden:?}");
        assert_eq!(value_of(&lines, "status"), text("todo"), "{hidden:?}");
        // A comment can hide a list item of the key above it.
        let item = format!("# c{hidden}- x");
        let lines = ["b: 2", "a:", &item];
        assert!(unreadable(&lines, "a"), "{hidden:?}");
        assert_eq!(value_of(&lines, "b"), text("2"), "{hidden:?}");
        for dangerous in ["\"x", "[x", "--- x", "? x", "c:"] {
            let line = format!("m: 1{hidden}{dangerous}");
            assert!(unreadable(&["a: 1", &line], "a"), "{hidden:?} {dangerous}");
        }
        // A comment after the break hides the bracket that seems to close.
        let line = format!("a: [x,{hidden}#y]");
        assert!(unreadable(&[&line, "b: z]"], "b"), "{hidden:?}");
    }
    // A tab before the colon is not part of the name.
    assert!(unreadable(&["status\t: x"], "status"));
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
            .map(|e| {
                let answer = (form_name(&e.form), e.value.clone());
                (e.key.as_str(), e.line, e.raw.as_str(), answer)
            })
            .collect();
        let list = Some(CellValue::List(vec!["x".into()]));
        assert_eq!(
            found,
            [
                ("a", 3, "1", ("plain", text("1"))),
                ("b", 5, "  - x", ("block_list", list)),
                ("a", 7, "\"2\"", ("double", text("2"))),
                ("b", 8, "3", ("plain", text("3"))),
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

    // The writer cuts the text at these positions.
    let middle = ["키: 값 😀", "# 주석", "", "b:", "  - 글"];
    for eol in ["\n", "\r\n"] {
        let source = ["---", &middle.join(eol), "---", "본문"].join(eol);
        let block = closed(&source);
        let lines: Vec<&str> = block
            .lines
            .iter()
            .map(|line| &block.text[line.start..line.end])
            .collect();
        assert_eq!(lines, middle, "{eol:?}");
        assert_eq!(
            &block.text[block.close..],
            ["---", "본문"].join(eol),
            "{eol:?}"
        );
    }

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
    // The reader also comes back from long runs of openers.
    for run in ["- ", "a: ", "? ", "[", "\"", "'", "&a "] {
        let line = format!("a: 1\n{}", run.repeat(30_000 / run.len()));
        read_front(&front(&[&line]));
    }
}

#[test]
fn row_key_spellings() {
    let cases: Vec<(String, bool)> =
        serde_json::from_str(include_str!("../tests/fixtures/row-keys.json"))
            .expect("row key spellings");
    for (line, expected) in cases {
        let text = front(&[&line]);
        assert_eq!(
            closed(&text).get("devbox-row").is_some(),
            expected,
            "{line}"
        );
    }
}
