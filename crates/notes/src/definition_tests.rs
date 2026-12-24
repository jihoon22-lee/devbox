use std::fmt::Write as _;

use crate::definition::*;
use crate::definition_json::{Json, read_json, write_definition};
use crate::ids::{propose, valid_choice, valid_id, valid_key};
use crate::properties::CellValue;

const DEFAULT: &str = include_str!("../tests/fixtures/default-definition.txt");

/// The example of the plan: the default definition with the due date.
fn example() -> String {
    DEFAULT
        .replace(
            "    ] }\n  ],",
            "    ] },\n    { \"key\": \"due\", \"type\": \"date\", \"name\": \"기한\" }\n  ],",
        )
        .replace("[\"status\"]", "[\"status\", \"due\"]")
}

/// The definition starts on line 4.
fn page(json: &str) -> String {
    format!("# 제목\n\n```devbox-db\n{json}\n```\n")
}

fn ready(text: &str) -> (Json, Definition, std::ops::Range<usize>) {
    match read_page(text) {
        Page::Ready {
            json,
            definition,
            inside,
        } => (json, definition, inside),
        Page::None => panic!("no definition: {text:?}"),
        Page::Problem { problem, .. } => panic!("{problem:?}: {text:?}"),
    }
}

fn problem(text: &str) -> (Option<String>, DefinitionProblem) {
    match read_page(text) {
        Page::Problem { id, problem } => (id, problem),
        Page::None => panic!("no definition: {text:?}"),
        Page::Ready { .. } => panic!("no problem: {text:?}"),
    }
}

fn none(text: &str) -> bool {
    matches!(read_page(text), Page::None)
}

#[test]
fn a_block_is_found_only_at_the_top() {
    // Quoted, listed and fenced examples are text: only the first and the last count.
    let awkward = include_str!("../tests/fixtures/awkward/database.md");
    let (id, found) = problem(awkward);
    let last = awkward
        .lines()
        .enumerate()
        .filter(|(_, line)| *line == "```devbox-db")
        .last()
        .map(|(at, _)| at as u32 + 1);
    assert_eq!(found.kind, ProblemKind::TwoBlocks);
    assert_eq!((found.found.as_deref(), found.line), (Some("1"), last));
    assert_eq!(id, None);
    // Without the last block one is left.
    let one = awkward
        .strip_suffix("```devbox-db\nid: a1\n```\n")
        .expect("fixture");
    assert_eq!(problem(one).1.kind, ProblemKind::BadJson);

    let block = |open: &str, close: &str| format!("{open}\n{DEFAULT}{close}\n");
    for text in [
        block("```devbox-db", "```"),
        block("``` devbox-db extra", "```"),
        block("~~~devbox-db", "~~~"),
        block("`````devbox-db", "``````  "),
        block("  ```devbox-db", "   ```"),
    ] {
        let (_, definition, inside) = ready(&text);
        assert_eq!(definition.id, "ops", "{text}");
        assert_eq!(&text[inside], DEFAULT, "{text}");
    }
    assert!(none(&block("```devbox-dbx", "```")));
    assert!(none(&block("```json devbox-db", "```")));
    assert!(none("`devbox-db`\n"));
    assert!(none("    ```devbox-db\n    {}\n    ```\n"));

    for open in [
        "```devbox-db\n{}\n",
        "```devbox-db\n{}",
        "```devbox-db",
        "```devbox-db\n",
        "````devbox-db\n{}\n```\n",
        "```devbox-db\n{}\n~~~\n",
        "```devbox-db\n{}\n``` x\n",
    ] {
        let (_, found) = problem(open);
        assert_eq!(
            (found.kind, found.line),
            (ProblemKind::OpenFence, Some(1)),
            "{open:?}"
        );
    }

    let text = format!(
        "\u{feff}---\ntitle: 운영\n---\n# 운영\n\n{}뒤\n",
        block("```devbox-db", "```")
    )
    .replace('\n', "\r\n");
    let (_, definition, inside) = ready(&text);
    assert_eq!(&text[inside], DEFAULT.replace('\n', "\r\n"));
    assert_eq!(definition.rev, ready(&block("```devbox-db", "```")).1.rev);
    let bom = format!("\u{feff}{}", block("```devbox-db", "```"));
    assert_eq!(&bom[ready(&bom).2], DEFAULT);
}

#[derive(serde::Deserialize)]
struct Fixture {
    problems: Vec<Bad>,
}

#[derive(serde::Deserialize)]
struct Bad {
    name: String,
    /// The lines inside the fence of [`page`].
    json: Option<Vec<String>>,
    /// Or the lines of the whole page.
    page: Option<Vec<String>>,
    kind: ProblemKind,
    at: Option<String>,
    line: Option<u32>,
    found: Option<String>,
}

fn fields(count: usize) -> String {
    let fields: Vec<String> = (0..count)
        .map(|n| format!(r#"{{"key":"f{n}","type":"text","name":"n"}}"#))
        .collect();
    fields.join(",")
}

fn options(count: usize) -> String {
    let options: Vec<String> = (0..count)
        .map(|n| format!(r#"{{"value":"o{n}","name":"n"}}"#))
        .collect();
    format!(
        r#"{{"key":"s","type":"select","name":"n","options":[{}]}}"#,
        options.join(",")
    )
}

fn views(count: usize) -> String {
    let views: Vec<String> = (0..count)
        .map(|n| format!(r#"{{"id":"v{n}","name":"n","type":"table"}}"#))
        .collect();
    views.join(",")
}

fn repeated(item: &str, count: usize) -> String {
    vec![item; count].join(",")
}

fn sized(fields: &str, views: &str) -> String {
    page(&format!(
        r#"{{"version":1,"id":"ops","fields":[{fields}],"views":[{views}]}}"#
    ))
}

fn view_with(rest: &str) -> String {
    sized(
        &fields(1),
        &format!(r#"{{"id":"v","name":"n","type":"table",{rest}}}"#),
    )
}

#[test]
fn every_problem_names_its_place() {
    let fixture: Fixture =
        serde_json::from_str(include_str!("../tests/fixtures/definitions.json")).expect("fixture");
    let mut wrong = String::new();
    for bad in fixture.problems {
        let text = match (bad.json, bad.page) {
            (Some(json), None) => page(&json.join("\n")),
            (None, Some(lines)) => lines.join("\n"),
            _ => panic!("{}: json or page", bad.name),
        };
        let found = match read_page(&text) {
            Page::Problem { problem, .. } => Some(problem),
            _ => None,
        };
        let expected = DefinitionProblem {
            kind: bad.kind,
            at: bad.at,
            line: bad.line,
            found: bad.found,
            paths: Vec::new(),
        };
        if found.as_ref() != Some(&expected) {
            let _ = writeln!(wrong, "{}: {found:?}, not {expected:?}", bad.name);
        }
    }
    assert!(wrong.is_empty(), "{wrong}");

    let name = |length: usize| "가".repeat(length);
    let named = |length| {
        sized(
            &format!(r#"{{"key":"a","type":"text","name":"{}"}}"#, name(length)),
            "",
        )
    };
    let filtered = |length| {
        view_with(&format!(
            r#""filters":[{{"key":"f0","op":"is","value":"{}"}}]"#,
            name(length)
        ))
    };
    let filters = |count| {
        view_with(&format!(
            r#""filters":[{}]"#,
            repeated(r#"{"key":"title","op":"filled"}"#, count)
        ))
    };
    let sorts = |count| {
        view_with(&format!(
            r#""sort":[{}]"#,
            repeated(r#"{"key":"title","dir":"asc"}"#, count)
        ))
    };
    // The top object is the first level.
    let deep = |depth: usize| {
        let (open, close) = ("[".repeat(depth - 1), "]".repeat(depth - 1));
        page(&format!(
            r#"{{"version":1,"id":"ops","fields":[],"views":[],"x":{open}{close}}}"#
        ))
    };
    let long_id = |length| {
        page(&format!(
            r#"{{"version":1,"id":"{}","fields":[],"views":[]}}"#,
            name(length)
        ))
    };
    let check = |ok: String, over: String, at: Option<&str>, found: &str| {
        ready(&ok);
        let (_, problem) = problem(&over);
        assert_eq!(problem.kind, ProblemKind::Limit, "{at:?}");
        assert_eq!(problem.at.as_deref(), at);
        assert_eq!(problem.found.as_deref(), Some(found));
        assert!(problem.line.is_some());
    };
    check(
        sized(&fields(64), ""),
        sized(&fields(65), ""),
        Some("fields"),
        "65개(64개까지)",
    );
    check(
        sized(&options(200), ""),
        sized(&options(201), ""),
        Some("fields[0].options"),
        "201개(200개까지)",
    );
    check(
        sized("", &views(32)),
        sized("", &views(33)),
        Some("views"),
        "33개(32개까지)",
    );
    check(
        filters(16),
        filters(17),
        Some("views[0].filters"),
        "17개(16개까지)",
    );
    check(sorts(4), sorts(5), Some("views[0].sort"), "5개(4개까지)");
    check(
        named(200),
        named(201),
        Some("fields[0].name"),
        "201자(200자까지)",
    );
    check(
        filtered(1000),
        filtered(1001),
        Some("views[0].filters[0].value"),
        "1001자(1000자까지)",
    );
    check(deep(32), deep(33), None, "33겹(32겹까지)");
    ready(&long_id(64));
    assert_eq!(problem(&long_id(65)).1.kind, ProblemKind::BadName);

    // A block too large to be a definition is not even read.
    let limit = devbox_documents::NOTE_LIMIT as usize;
    // The block is the padded definition and its last newline.
    let large = |size: usize| {
        page(&format!(
            "{DEFAULT}{}",
            " ".repeat(size - DEFAULT.len() - 1)
        ))
    };
    ready(&large(limit));
    assert_eq!(problem(&large(limit + 1)).1.kind, ProblemKind::Limit);
}

#[test]
fn a_problem_keeps_the_id_it_could_read() {
    let with = |json: &str| problem(&page(json)).0;
    assert_eq!(
        with(r#"{"version":1,"id":"ops","fields":{}}"#).as_deref(),
        Some("ops")
    );
    assert_eq!(with(r#"{"version":2,"id":"ops"}"#).as_deref(), Some("ops"));
    assert_eq!(with(r#"{"version":1,"id":"a b"}"#), None);
    assert_eq!(with(r#"{"version":1,"id":"ops""#), None);
}

#[test]
fn no_cut_of_a_definition_panics() {
    let text = format!("---\ntitle: 운영\n---\n{}", page(&example())).replace('\n', "\r\n");
    for (end, _) in text.char_indices() {
        read_page(&text[..end]);
        read_page(&format!("devbox-db\n```devbox-db\n{}", &text[end..]));
    }
    for deep in ["[", "{\"a\":"] {
        let (_, found) = problem(&page(&deep.repeat(100_000)));
        assert_eq!(found.kind, ProblemKind::BadJson);
    }
    let closed = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
    assert_eq!(problem(&page(&closed)).1.kind, ProblemKind::Limit);
}

#[test]
fn a_definition_is_written_as_the_plan_shows() {
    for source in [example(), DEFAULT.to_owned()] {
        let (json, _, _) = ready(&page(&source));
        assert_eq!(write_definition(&json), source);
    }
    let (_, definition, _) = ready(&page(&example()));
    assert_eq!(definition.id, "ops");
    assert_eq!(definition.fields.len(), 2);
    assert_eq!(definition.fields[0].r#type, FieldType::Status);
    assert_eq!(
        definition.fields[0].options.as_deref().map(<[_]>::len),
        Some(3)
    );
    assert_eq!(definition.fields[1].options, None);
    assert_eq!(definition.views[0].columns, ["status", "due"]);
    assert_eq!(definition.views[1].r#type, ViewType::Board);
    assert_eq!(definition.views[1].group_by.as_deref(), Some("status"));
    assert_eq!(definition.views[1].columns, Vec::<String>::new());
    for rev in [&definition.rev, &definition.fields_rev] {
        assert_eq!(rev.len(), 16);
        assert!(rev.bytes().all(|b| b.is_ascii_hexdigit()), "{rev}");
    }

    // Only the meaning counts, not the spacing, the order or a list left out.
    let revs = |source: &str| {
        let (_, found, _) = ready(&page(source));
        (found.rev, found.fields_rev)
    };
    let compact: String = example().lines().map(str::trim).collect();
    assert_eq!(revs(&compact), revs(&example()));
    let shuffled = example()
        .replace(
            r#""key": "due", "type": "date""#,
            r#""type": "date", "key": "due""#,
        )
        .replace(r#", "filters": [], "sort": []"#, "");
    assert_eq!(revs(&shuffled), revs(&example()));
    let renamed_view = revs(&example().replace("상태별", "상태"));
    assert_ne!(renamed_view.0, revs(&example()).0);
    assert_eq!(renamed_view.1, revs(&example()).1);
    let renamed_field = revs(&example().replace("기한", "마감"));
    assert_ne!(renamed_field.1, revs(&example()).1);

    let unknown = r#"{
  "version": 1,
  "id": "ops",
  "fields": [
    { "key": "s", "type": "multi", "name": "n", "options": [
      { "value": "a", "name": "A", "color": null, "on": true }
    ], "width": 1.10 },
    { "key": "due", "type": "date", "name": "기한", "big": 12345678901234567890 },
    { "key": "e", "type": "select", "name": "빈", "options": [] }
  ],
  "views": [
    { "id": "v", "name": "n", "type": "table", "columns": ["s"], "filters": [{ "key": "due", "op": "between", "value": ["2026-12-01", "2026-12-31"], "note": "a\"b\\c\nd\u0001" }], "sort": [{ "key": "due", "dir": "desc", "x": {} }], "extra": { "z": [1, { "b": 2, "a": [] }], "y": -1.5e+3 } },
    { "id": "b", "name": "n", "type": "board", "groupBy": "e", "columns": ["due"], "filters": [{ "key": "title", "op": "contains", "value": "```" }], "sort": [] }
  ],
  "``` later": { "a": 1 }
}
"#;
    let (json, definition, _) = ready(&page(unknown));
    let written = write_definition(&json);
    assert_eq!(written, unknown);
    let again = read_json(&written).expect("reads back");
    assert_eq!(again, json);
    assert_eq!(write_definition(&again), written);
    assert_eq!(
        definition.views[0].filters[0].value,
        Some(CellValue::List(vec![
            "2026-12-01".into(),
            "2026-12-31".into()
        ]))
    );
    assert_eq!(definition.views[0].sort[0].dir, Dir::Desc);

    // The same keys before the known ones move after them, in their order.
    let early = r#"{"z":1,"views":[],"a":2,"fields":[],"id":"ops","version":1}"#;
    let (json, _, _) = ready(&page(early));
    assert_eq!(
        write_definition(&json),
        "{\n  \"version\": 1,\n  \"id\": \"ops\",\n  \"fields\": [],\n  \"views\": [],\n  \"z\": 1,\n  \"a\": 2\n}\n"
    );
}

/// Only a board groups. A view turned into a table by hand still draws.
#[test]
fn a_table_keeps_a_group_field_it_does_not_use() {
    for group_by in [r#""status""#, r#""gone""#, "1"] {
        let source = example().replace(
            r#""columns": ["status", "due"],"#,
            &format!(r#""columns": ["status", "due"], "groupBy": {group_by},"#),
        );
        let (json, definition, _) = ready(&page(&source));
        assert_eq!(definition.views[0].group_by, None);
        assert_eq!(write_definition(&json), source);
    }
}

#[test]
fn types_travel_in_these_names() {
    // The runs screens already have a `Definition` on the wire.
    let config = ts_rs::Config::new();
    assert_eq!(
        <Definition as ts_rs::TS>::name(&config),
        "DatabaseDefinition"
    );
    let (_, definition, _) = ready(&page(&example()));
    let sent = serde_json::to_value(&definition).expect("serializes");
    assert!(sent["fieldsRev"].is_string());
    assert_eq!(sent["fields"][0]["type"], "status");
    assert_eq!(sent["views"][1]["groupBy"], "status");
    assert!(sent["views"][0].get("groupBy").is_none());
    assert!(sent["fields"][1].get("options").is_none());
    let problem = serde_json::to_value(problem(&page("x")).1).expect("serializes");
    assert_eq!(
        problem,
        serde_json::json!({ "kind": "bad_json", "line": 4, "paths": [] })
    );
}

#[derive(serde::Deserialize)]
struct Proposal {
    name: String,
    id: String,
    key: String,
}

#[test]
fn names_are_proposed_as_listed() {
    let listed: Vec<Proposal> =
        serde_json::from_str(include_str!("../tests/fixtures/ids.json")).expect("fixture");
    for Proposal { name, id, key } in listed {
        assert_eq!(propose(&name, false), id, "{name:?}");
        assert_eq!(propose(&name, true), key, "{name:?}");
        assert!(id.is_empty() || valid_id(&id), "{id}");
        assert!(
            key.is_empty() || valid_key(&key) && valid_choice(&key),
            "{key}"
        );
    }
    assert!(valid_id("Yes") && !valid_key("Yes") && !valid_choice("oFf"));
    assert!(valid_choice("title") && !valid_key("title") && !valid_key("devbox-a"));
    assert!(!valid_id("-a") && !valid_id("a b") && !valid_id("²") && !valid_id(""));
}

#[test]
fn an_ordinary_note_is_not_parsed() {
    let before = PARSES.get();
    assert!(none("# 메모\n\n```db\n{}\n```\n"));
    assert_eq!(PARSES.get(), before);
    assert!(none("devbox-db\n"));
    assert_eq!(PARSES.get(), before + 1);
}
