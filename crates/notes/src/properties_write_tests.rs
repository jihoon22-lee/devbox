use crate::frontmatter;
use crate::properties::*;
use crate::properties_write::*;
use devbox_documents::{decode_text, encode_text};

const AWKWARD: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/awkward");

#[derive(serde::Deserialize)]
struct Fixture {
    write: Vec<(String, String)>,
    edit: Vec<(String, String, Change, After)>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Change {
    Text(String),
    Bare(String),
    List(Vec<String>),
    Clear,
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum After {
    Text(String),
    Refused { refused: u32 },
}

fn fixture() -> Fixture {
    serde_json::from_str(include_str!("../tests/fixtures/properties.json")).expect("fixture")
}

fn t(text: &str) -> Put {
    Put::Text(text.into())
}

fn bare(text: &str) -> Put {
    Put::Bare(text.into())
}

fn list(items: &[&str]) -> Put {
    Put::List(items.iter().map(|item| item.to_string()).collect())
}

fn front(lines: &[&str]) -> String {
    let lines: String = lines.iter().map(|line| format!("{line}\n")).collect();
    format!("---\n{lines}---\n본문\n")
}

fn aside(line: &str) -> bool {
    let line = line.trim_start_matches(' ');
    line.is_empty() || line.starts_with('#')
}

/// The text before, in and after the lines of `key`, or around the place where a
/// new key goes.
fn cut<'a>(text: &'a str, key: &str) -> (&'a str, &'a str, &'a str) {
    let Front::Closed(block) = read_front(text) else {
        return ("", "", text);
    };
    let Some(line) = block.get(key).map(|entry| entry.line) else {
        return (&text[..block.close], "", &text[block.close..]);
    };
    let first = line as usize - 2;
    let next = block.entries().map(|entry| entry.line as usize - 2);
    let next = next.filter(|&at| at > first).min();
    let last = (first..next.unwrap_or(block.lines.len()))
        .rfind(|&at| !aside(&text[block.lines[at].start..block.lines[at].end]))
        .expect("the key line");
    let start = block.lines[first].start;
    let end = block
        .lines
        .get(last + 1)
        .map_or(block.close, |line| line.start);
    (&text[..start], &text[start..end], &text[end..])
}

type Other = (String, Form, Option<CellValue>, String);

/// The value of `key`, where an empty text and an empty list are no value, and
/// every other entry. A list is sorted and holds nothing twice.
fn read(text: &str, key: &str) -> (Option<CellValue>, Vec<Other>) {
    let Front::Closed(block) = read_front(text) else {
        return (None, Vec::new());
    };
    let others = block.entries().filter(|entry| entry.key != key);
    let others = others.map(|e| (e.key.clone(), e.form, e.value.clone(), e.raw.clone()));
    let value = block.get(key).and_then(|entry| entry.value.clone());
    (value.and_then(settled), others.collect())
}

fn settled(value: CellValue) -> Option<CellValue> {
    match value {
        CellValue::Text(text) => (!text.is_empty()).then_some(CellValue::Text(text)),
        CellValue::List(mut items) => {
            items.sort();
            items.dedup();
            (!items.is_empty()).then_some(CellValue::List(items))
        }
    }
}

fn wanted(put: &Put) -> Option<CellValue> {
    match put {
        Put::Text(text) | Put::Bare(text) => settled(CellValue::Text(text.clone())),
        Put::List(items) => settled(CellValue::List(items.clone())),
        Put::Clear => None,
    }
}

/// Calls `set` and checks what holds for every note it does not refuse.
fn checked(text: &str, key: &str, put: &Put) -> Result<String, Refused> {
    let new = set(text, key, put)?;
    let what = || format!("{text:?} {key} {put:?} -> {new:?}");
    let (before, old_lines, after) = cut(text, key);
    assert!(new.len() >= before.len() + after.len(), "{}", what());
    assert!(
        new.starts_with(before) && new.ends_with(after),
        "{}",
        what()
    );
    // Comments and blank lines between the items stay too.
    let new_lines = &new[before.len()..new.len() - after.len()];
    if !old_lines.is_empty() {
        let kept = |lines: &str| -> Vec<String> {
            let lines = lines.split_inclusive('\n').filter(|line| {
                let line = line.trim_end_matches(['\n', '\r']);
                aside(line)
            });
            lines.map(str::to_owned).collect()
        };
        // Removed items can add standalone comments. Existing ones stay in order.
        let mut now = kept(new_lines).into_iter();
        for old in kept(old_lines) {
            assert!(now.any(|line| line == old), "{}", what());
        }
    }
    let (old_value, old_others) = read(text, key);
    let (value, others) = read(&new, key);
    assert_eq!(others, old_others, "{}", what());
    assert_eq!(value, wanted(put), "{}", what());
    if old_value == wanted(put) {
        assert_eq!(new, text, "{}", what());
    }
    assert_eq!(set(&new, key, put).as_ref(), Ok(&new), "{}", what());
    Ok(new)
}

#[test]
fn a_text_is_written_as_listed() {
    let fixture = fixture();
    assert_eq!(fixture.write.len(), 83);
    for (text, written) in &fixture.write {
        assert_eq!(&scalar(text), written, "{text:?}");
        let put = t(text);
        let new = checked(&front(&["a: x # 주석"]), "a", &put).expect("on its line");
        assert_eq!(new, front(&[&format!("a: {written} # 주석")]));
        let both = list(&["x", text]);
        let new = checked(&front(&["a: [x]"]), "a", &both).expect("in brackets");
        assert_eq!(new, front(&[&format!("a: [x, {written}]")]));
        let new = checked(&front(&["a:", "  - x"]), "a", &both).expect("as an item");
        assert_eq!(new, front(&["a:", "  - x", &format!("  - {written}")]));
        // Today's reader of the title gives the same text.
        let new = checked("본문", "title", &put).expect("title");
        assert_eq!(new, format!("---\ntitle: {written}\n---\n본문"));
        let title = frontmatter::parse(&new).0.title;
        assert_eq!(title.as_deref(), Some(text.as_str()));
    }
}

#[test]
fn an_edit_changes_only_its_value() {
    for (before, key, change, after) in fixture().edit {
        let put = match change {
            Change::Text(text) => Put::Text(text),
            Change::Bare(text) => Put::Bare(text),
            Change::List(items) => Put::List(items),
            Change::Clear => Put::Clear,
        };
        let expected = match after {
            After::Text(text) => Ok(text),
            After::Refused { refused } => Err(Refused::NotProperties { line: refused }),
        };
        assert_eq!(checked(&before, &key, &put), expected, "{before:?}");
    }
    let clear = || Put::Clear;
    for (before, put, after) in [
        // Another form is written on the key line, and the lines of the items go.
        (
            &["a: # c", "  # 앞", "  - x # v", "", "  - z", "# 뒤"][..],
            t("글"),
            &["a: 글 # c", "  # 앞", "  # v", "", "# 뒤"][..],
        ),
        (&["a:   ", "- x"], bare("1"), &["a: 1"]),
        (&["a: [x, v] # c"], t("글"), &["a: 글 # c"]),
        (&["a: \"x\"   # c"], list(&["x"]), &["a: [x]   # c"]),
        (&["a: # c"], list(&["x", "1"]), &["a: [x, \"1\"] # c"]),
        (&["a:", "  - x", "  # c"], clear(), &["a:", "  # c"]),
        (&["a:  "], bare("1"), &["a: 1"]),
        (&["a: x  "], bare("1"), &["a: 1  "]),
        (&["a: x  "], clear(), &["a:"]),
        (&["'a' :  'x' # c"], clear(), &["'a' :   # c"]),
        (&["a: ~ # c"], bare("1"), &["a: 1 # c"]),
        // Both go when one of two equal items does. A null item is no value: it stays.
        (&["a: [x, v, 'x']"], list(&["v"]), &["a: [v]"]),
        (&["a: [x, 'x']"], list(&["x", "v"]), &["a: [x, 'x', v]"]),
        (&["a: [~, x,]"], list(&["v"]), &["a: [~, v]"]),
        (&["a:", " -", " - x"], list(&["v"]), &["a:", " -", " - v"]),
        (&["a:", "  - ~"], clear(), &["a:", "  - ~"]),
        // A new item is written once.
        (&["b: 1"], list(&["x", "v", "x"]), &["b: 1", "a: [x, v]"]),
        (&["a: [v]"], list(&["x", "x", "v"]), &["a: [v, x]"]),
        (
            &["a:", "- v"],
            list(&["x", "v", "x"]),
            &["a:", "- v", "- x"],
        ),
        // The value is there already, whatever its form and order.
        (&["a: ~"], clear(), &["a: ~"]),
        (&["a: '' # c"], clear(), &["a: '' # c"]),
        (&["a: [ ]"], list(&[]), &["a: [ ]"]),
        (&["a: 'x'"], t("x"), &["a: 'x'"]),
        (&["a: [v,x,  v]"], list(&["x", "v"]), &["a: [v,x,  v]"]),
        (&["b: 1"], clear(), &["b: 1"]),
        (&["b: 1"], t(""), &["b: 1"]),
        (&["- b"], list(&[]), &["- b"]),
        // What is not read stops neither its neighbours nor a new key.
        (
            &["b: |", "  a: 0", "a: x"],
            t("v"),
            &["b: |", "  a: 0", "a: v"],
        ),
        (&["b: |", "  a: 0"], t("v"), &["b: |", "  a: 0", "a: v"]),
        (&["b:", "  k: 1"], t("v"), &["b:", "  k: 1", "a: v"]),
        (&["b: 1", "{b: 1}"], t("v"), &["b: 1", "{b: 1}", "a: v"]),
        // A key that is there is changed where none could be added.
        (&["{b: 1}", "a: x"], t("v"), &["{b: 1}", "a: v"]),
        (&["a: x", "b: 1", "..."], t("v"), &["a: v", "b: 1", "..."]),
    ] {
        let result = checked(&front(before), "a", &put);
        assert_eq!(result, Ok(front(after)), "{before:?}");
    }
    // A new name says itself, whatever is in it.
    for (key, line) in [("devbox-row", "devbox-row: x"), ("a: #", "\"a: #\": x")] {
        let new = checked(&front(&["b: 1"]), key, &t("x"));
        assert_eq!(new, Ok(front(&["b: 1", line])));
        assert_eq!(checked("", key, &t("x")), Ok(format!("---\n{line}\n---\n")));
    }
}

#[test]
fn what_is_not_certain_is_refused() {
    let unsupported = |line| Err(Refused::Unsupported { line });
    let not_properties = |line| Err(Refused::NotProperties { line });
    for (lines, expected) in [
        (&["b: 1", "a: |", "  글"][..], unsupported(3)),
        (&["b: \"x", "a: v\""], unsupported(3)),
        (&["a: x", "이름 없는 글"], unsupported(2)),
        (&["a: x", "..."], unsupported(2)),
        // A new key would stand in the open value above it, for us or for YAML.
        (&["b: \"x"], not_properties(2)),
        (&["c: 1", "b: [", "  x", "]", "# c"], not_properties(3)),
        (&["b:", "  - c: [1"], not_properties(2)),
        (&["c: 1", "# x\rb: 1"], not_properties(3)),
        // The document ends here, or YAML may read a key `a` here that we do not.
        (&["b: 1", "... # c", "c: 1"], not_properties(3)),
        (&["b: 1", "--- "], not_properties(3)),
        (&["b: 1", "? a", ": 2"], not_properties(3)),
        (&["b: 1", "?", "  a", ": 2"], not_properties(3)),
        (&["b: 1", "!!str a: 2"], not_properties(3)),
        (&["b: 1", "&n a: 2"], not_properties(3)),
        (&["b: &n a", "*n : 2"], not_properties(3)),
        (&["", "a:b: 1", "c: 1"], not_properties(3)),
        // npm refuses the tab once a key follows it.
        (&["title: 가", "due:", "\t"], not_properties(4)),
        // A reader that breaks the line there sees the key, or a list.
        (&["b: 1", "a:\r v"], not_properties(3)),
        (&["b: 1", "a:\u{2028} v"], not_properties(3)),
        (&["b: 1", "a:\u{85} v"], not_properties(3)),
        (&["# 메모\r- x"], not_properties(2)),
    ] {
        assert_eq!(checked(&front(lines), "a", &t("v")), expected, "{lines:?}");
    }
    let twice = front(&["status: a", "x: 1", "status: b"]);
    for (key, put) in [("status", t("c")), ("x", t("c")), ("due", Put::Clear)] {
        let (first, second) = (2, 4);
        let key_twice = "status".to_owned();
        let expected = Err(Refused::Twice {
            key: key_twice,
            first,
            second,
        });
        assert_eq!(set(&twice, key, &put), expected);
    }
    // No line of a value that is written as it is given becomes a line of the note.
    for value in ["x\nb: 1", "x\n---", "x # v", "[x]", "null", " x", "|"] {
        for text in [front(&["a: 1"]), front(&[]), "본문".to_owned()] {
            let result = checked(&text, "a", &bare(value));
            assert_eq!(result, Err(Refused::BadBare), "{value:?}");
        }
    }
    // The note would lose all its properties if the front matter grew over the limit.
    let long = "글".repeat(20_000);
    let too_long = "가\n".repeat(16 * 1024);
    let full = format!("---\n#{}\n---\n", "x".repeat(MAX_FRONT - 2));
    for text in [front(&["a: 1"]), front(&["b: 1"]), "본문".to_owned()] {
        let new = checked(&text, "a", &t(&long)).expect("60,000 bytes");
        assert!(new.contains(&long));
        assert_eq!(checked(&text, "a", &t(&too_long)), Err(Refused::TooLarge));
    }
    assert_eq!(set(&full, "a", &t("1")), Err(Refused::TooLarge));
    let over = full.replacen('#', "#x", 1);
    assert_eq!(set(&over, "a", &Put::Clear), Err(Refused::TooLarge));
}

struct Random(u64);

impl Random {
    fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % end as u64) as usize
    }

    fn pick<'a>(&mut self, from: &[&'a str]) -> &'a str {
        from[self.below(from.len())]
    }

    fn some(&mut self, most: usize, from: &[&str]) -> Vec<String> {
        let count = self.below(most + 1);
        (0..count).map(|_| self.pick(from).to_owned()).collect()
    }
}

/// The lines of a property in one of the forms that are read.
fn property(random: &mut Random, key: &str) -> Vec<String> {
    const ITEMS: [&str; 9] = [
        "a",
        "'a'",
        "b",
        "'it''s'",
        "\"#c, d\"",
        "가 나",
        "null",
        "\"\"",
        "\"\\u00e9\\n\"",
    ];
    let colon = random.pick(&[":", ":", ":", " :"]);
    let name = random.pick(&["", "", "", "\"", "'"]);
    let name = format!("{name}{key}{name}{colon}");
    let tail = random.pick(&["", "", " # 주석", "   # it's [ \"", "  "]);
    let space = random.pick(&[" ", " ", "   "]);
    let value = match random.below(6) {
        0 | 1 => random.pick(&[
            "doing",
            "2026-12-30",
            "a b#c",
            "https://a.b/c?d#e",
            "null",
            "~",
            "진행 중",
        ]),
        2 => random.pick(&["\"#657\"", "\"\\\"x\\\" # y\"", "'it''s # x'", "''", "\"\""]),
        3 => return vec![format!("{name}{tail}")],
        4 => {
            let items = random
                .some(4, &ITEMS)
                .join(random.pick(&[", ", ",", "  ,  "]));
            return vec![format!("{name}{space}[{items}]{tail}")];
        }
        _ => {
            let indent = random.pick(&["", "  ", "    "]);
            let mut lines = vec![format!("{name}{tail}")];
            for item in random.some(4, &ITEMS) {
                lines.extend(random.some(1, &["", "# 사이", "      # 사이", "   "]));
                lines.push(format!("{indent}- {item}{}", random.pick(&["", " # 첫째"])));
            }
            return lines;
        }
    };
    vec![format!("{name}{space}{value}{tail}")]
}

const KEYS: [&str; 5] = ["status", "due", "담당", "area", "memo-2"];
/// Values that are not read and leave their neighbours certain.
const UNREAD: [&[&str]; 5] = [
    &["글: |", "  status: 가짜", "", "  \"open ["],
    &["길게: 지난주에 정리한", "  [긴급] 항목"],
    &["링크: [제목](https://a.b)"],
    &["닻: &x 1"],
    &["접은: \"한 줄", "  두 줄\""],
];
/// Lines after which not everything is certain.
const ODD: [&[&str]; 3] = [&["이름 없는 글"], &["{a: 1}"], &["  들여: 1"]];
/// Where one of these stands, no key is added. The last only where no key is above it.
const BARRING: [&[&str]; 10] = [
    &["? status", ": 1"],
    &["..."],
    &["겹친:", "  k: [1"],
    &["열린: \"x"],
    &["열린: [x,", "y]"],
    &["# c\u{2028}status: 1"],
    &["빈:", "\t"],
    &["status:\r x"],
    &["due:\u{2028} x"],
    &["# c\r- x"],
];

fn random_put(random: &mut Random) -> Put {
    const TEXTS: [&str; 17] = [
        "진행 중",
        "a, b",
        "yes",
        "null",
        "#657",
        "a: b",
        "---",
        "...",
        "- a",
        "]",
        "\\",
        "\"a' ",
        "줄\n---\r\n바꿈\t",
        "👨‍👩‍👧 배포",
        "\u{202e}거꾸로\u{2066} a",
        "\u{0}\u{85}\u{2028}\u{feff}",
        "",
    ];
    match random.below(8) {
        0 => Put::Clear,
        1 => bare(random.pick(&["done", "true", "-3.50", "2026-12-31", "ops/점검-1"])),
        2..4 => Put::Text(random.some(4, &TEXTS).concat()),
        4 => t(random.pick(&TEXTS)),
        _ => Put::List(random.some(5, &["a", "b", "it's", "#c, d", "é\n", "", "새것", "[x]"])),
    }
}

#[test]
fn random_edits_leave_other_bytes_alone() {
    const ASIDES: [&str; 5] = ["", "# 주석: x", "   # 들여 쓴", "  ", "#"];
    const BODIES: [&str; 6] = [
        "",
        "\n",
        "\n본문",
        "\n---\n본문\n",
        "\n\n둘\r셋\n",
        "\na: 1\n---\n",
    ];
    let random = &mut Random(0x0152);
    let (mut written, mut survived) = (0, 0);
    for _ in 0..2_000 {
        // Whether it is the target, and its lines.
        let mut pieces: Vec<(bool, Vec<String>)> = Vec::new();
        let target = KEYS[random.below(KEYS.len())];
        let there = random.below(4) > 0;
        for key in KEYS {
            if if key == target {
                there
            } else {
                random.below(2) == 0
            } {
                pieces.push((key == target, property(random, key)));
            }
        }
        let of = |lines: &[&str]| lines.iter().map(|line| line.to_string()).collect();
        for lines in UNREAD {
            if random.below(6) == 0 {
                pieces.push((false, of(lines)));
            }
        }
        let barring = BARRING.get(random.below(5 * BARRING.len()));
        let odd = barring.or(ODD.get(random.below(8 * ODD.len())));
        if let Some(lines) = odd {
            pieces.push((false, of(lines)));
        }
        for at in (1..pieces.len()).rev() {
            pieces.swap(at, random.below(at + 1));
        }
        let comment = barring.is_some_and(|lines| *lines == BARRING[BARRING.len() - 1]);
        let barred = barring.is_some() && (!comment || pieces[0].1[0].starts_with('#'));

        let eol = random.pick(&["\n", "\r\n"]);
        let bom = random.pick(&["", "\u{feff}"]);
        let body = random.pick(&BODIES).replace('\n', eol);
        // The bytes of the file before and after the lines of the target.
        let (mut before, mut lines, mut after) = (format!("{bom}---{eol}"), String::new(), None);
        for (is_target, piece) in &pieces {
            let mut asides = String::new();
            for line in random.some(2, &ASIDES) {
                asides += &format!("{line}{eol}");
            }
            let piece: String = piece.iter().map(|line| format!("{line}{eol}")).collect();
            match &mut after {
                None if *is_target => {
                    before += &asides;
                    lines = piece;
                    after = Some(String::new());
                }
                None => before += &(asides + &piece),
                Some(after) => *after += &(asides + &piece),
            }
        }
        let after = after.unwrap_or_default() + "---" + &body;
        let file = format!("{before}{lines}{after}");

        let (text, ending, has_bom) = decode_text(&file).expect("text");
        let put = random_put(random);
        match checked(&text, target, &put) {
            Ok(new) => {
                assert!(there || !barred || new == text, "{file:?} {new:?}");
                let new = String::from_utf8(encode_text(&new, ending, has_bom)).expect("text");
                assert!(new.len() >= before.len() + after.len(), "{file:?} {new:?}");
                assert!(new.starts_with(&before), "{file:?} {new:?}");
                assert!(new.ends_with(&after), "{file:?} {new:?}");
                written += 1;
            }
            Err(refused) => assert!(odd.is_some(), "{file:?} {target} {put:?}: {refused:?}"),
        }

        // Any other text: either it is refused, or the same holds.
        let mut chars: Vec<char> = text.chars().collect();
        for _ in 0..random.below(4) + 1 {
            let at = random.below(chars.len().min(120));
            let marks = "\"'[]{}-:#,&*!|>?\\ \t\r\n.~x\u{2028}";
            let mark = marks.chars().nth(random.below(marks.chars().count()));
            match (random.below(3), mark) {
                (0, _) => drop(chars.remove(at)),
                (1, Some(mark)) => chars[at] = mark,
                (_, mark) => chars.splice(at..at, mark).for_each(drop),
            }
            if chars.is_empty() {
                break;
            }
        }
        let changed: String = chars.into_iter().collect();
        survived += usize::from(checked(&changed, target, &put).is_ok());
    }
    assert!(written > 1_600 && survived > 800, "{written} {survived}");
}

#[test]
fn awkward_files_change_only_as_listed() {
    const LINE: &str = "due: 2026-12-30";
    let mut seen = 0;
    for file in std::fs::read_dir(AWKWARD).expect("fixtures") {
        let path = file.expect("fixture").path();
        let raw = std::fs::read_to_string(&path).expect("fixture");
        let name = path.file_name().and_then(|name| name.to_str());
        let expected = match name.expect("name") {
            "front-open.md" => Err(Refused::Open),
            "front.md" => Ok(raw.replacen("\n---\n", &format!("\n{LINE}\n---\n"), 1)),
            "bom-no-newline.md" => {
                assert!(raw.starts_with('\u{feff}') && !raw.ends_with('\n'));
                Ok(raw.replacen("\r\n---\r\n", &format!("\r\n{LINE}\r\n---\r\n"), 1))
            }
            "crlf.md" => Ok(format!("---\r\n{LINE}\r\n---\r\n{raw}")),
            // Its many LF win, as in every save of a note. The lone CR stays.
            "mixed-eol.md" => {
                assert!(raw.contains("\r\n") && raw.replace("\r\n", "\n").contains('\r'));
                Ok(format!("---\n{LINE}\n---\n{}", raw.replace("\r\n", "\n")))
            }
            _ => Ok(format!("---\n{LINE}\n---\n{raw}")),
        };
        let (text, eol, bom) = decode_text(&raw).expect("text");
        let new = checked(&text, "due", &bare("2026-12-30"));
        let new = new.map(|new| String::from_utf8(encode_text(&new, eol, bom)).expect("text"));
        assert_eq!(new, expected, "{}", path.display());
        seen += 1;
    }
    assert!(seen >= 17, "{seen}");
}

#[test]
fn review_comments_stay_when_items_leave() {
    let old = front(&[
        "teams:",
        "  - 'op#s' # ask Mina",
        "  - # pending",
        "  - dev",
    ]);
    for (put, lines) in [
        (
            list(&["dev"]),
            &["teams:", "  # ask Mina", "  - # pending", "  - dev"][..],
        ),
        (Put::Clear, &["teams:", "  # ask Mina", "  # pending"]),
        (t("one"), &["teams: one", "  # ask Mina", "  # pending"]),
    ] {
        assert_eq!(set(&old, "teams", &put), Ok(front(lines)));
    }
}
