use crate::cell_types::{Typed, accept, typed};
use crate::database_index::{IndexedRow, StoredValue, read_row};
use crate::database_model::{Cell, CellIssue};
use crate::database_query::{TypedRow, arrange, passes};
use crate::database_view::type_row;
use crate::definition::{Field, Page, read_page};
use crate::properties::{CellValue, Form};
use crate::properties_write::Put;
use crate::*;

/// The choices `cell-values.json` is written against.
const CHOICES: &str = r#"[{"value":"todo","name":"할 일"},{"value":"doing","name":"진행 중"},{"value":"done","name":"완료"}]"#;

fn definition(body: &str) -> Definition {
    let page = format!("```devbox-db\n{{\"version\":1,\"id\":\"ops\",{body}}}\n```\n");
    match read_page(&page) {
        Page::Ready { definition, .. } => definition,
        Page::Problem { problem, .. } => panic!("{problem:?}"),
        Page::None => panic!("no block"),
    }
}

fn field(kind: &str) -> Field {
    let options = match kind {
        "select" | "status" | "multi" => format!(",\"options\":{CHOICES}"),
        _ => String::new(),
    };
    let fields = format!(
        "\"fields\":[{{\"key\":\"k\",\"type\":\"{kind}\",\"name\":\"칸\"{options}}}],\"views\":[]"
    );
    definition(&fields).fields.remove(0)
}

fn one(value: &str) -> CellValue {
    CellValue::Text(value.into())
}
fn many(values: &[&str]) -> CellValue {
    CellValue::List(values.iter().map(|v| (*v).to_owned()).collect())
}

fn stored(value: CellValue) -> StoredValue {
    let form = match value {
        CellValue::Text(_) => Form::Double,
        CellValue::List(_) => Form::FlowList,
    };
    StoredValue {
        form,
        value: Some(value),
        raw: None,
        line: 2,
    }
}

fn shown(kind: &str, value: CellValue) -> (Cell, Option<Typed>) {
    typed(&field(kind), &stored(value))
}

#[test]
fn every_type_takes_its_values_and_no_others() {
    let table: Vec<(String, CellValue, Option<bool>)> =
        serde_json::from_str(include_str!("../tests/fixtures/cell-values.json")).expect("table");
    for (kind, value, fits) in table {
        let case = format!("{kind} {value:?}");
        let (cell, compared) = shown(&kind, value.clone());
        let accepted = accept(&field(&kind), Some(&value), None);
        match fits {
            Some(true) => {
                assert_eq!(cell.issue, None, "{case}");
                assert!(cell.value.is_some() && compared.is_some(), "{case}");
                assert!(accepted.is_ok(), "{case}: {accepted:?}");
            }
            Some(false) => {
                assert!(cell.issue.is_some(), "{case}");
                // A list that has a choice still compares by the choices it has.
                let partly = kind == "multi" && matches!(value, CellValue::List(_));
                assert_eq!(compared.is_some(), partly, "{case}");
                assert!(accepted.is_err(), "{case}: {accepted:?}");
            }
            None => {
                assert_eq!(
                    (cell.value, cell.issue, compared),
                    (None, None, None),
                    "{case}"
                );
                assert_eq!(accepted, Ok(Put::Clear), "{case}");
            }
        }
    }
}

#[test]
fn a_value_that_does_not_fit_comes_as_written_with_its_reason() {
    // The four ways a file writes no value, from the text on.
    for kind in ["text", "number", "checkbox", "select", "multi"] {
        for written in ["\"\"", "''", "[]", "[null]"] {
            let row =
                read_row(&format!("---\ndevbox-row: ops/a\nk: {written}\n---\n")).expect("row");
            let (cell, compared) = typed(&field(kind), &row.values[0].1);
            assert_eq!(
                (cell.value, cell.issue, compared),
                (None, None, None),
                "{kind} {written}"
            );
        }
    }
    let unread = read_row("---\ndevbox-row: ops/a\nk: {x: 1}\n---\n").expect("row");
    let (cell, compared) = typed(&field("text"), &unread.values[0].1);
    let raw = "{x: 1}".to_owned();
    assert_eq!(
        (cell.value, cell.issue),
        (None, Some(CellIssue::Unread { raw, line: 3 }))
    );
    assert_eq!(compared, None);

    let fits = "가".repeat(1000);
    assert_eq!(shown("text", one(&fits)).0.issue, None);
    assert_eq!(
        accept(&field("text"), Some(&one(&fits)), None),
        Ok(Put::Text(fits.clone()))
    );
    let long = format!("{fits}나");
    let (cell, compared) = shown("text", one(&long));
    assert_eq!(
        (cell.value, cell.issue),
        (Some(one(&"가".repeat(200))), Some(CellIssue::Long))
    );
    assert_eq!(compared, None);
    assert_eq!(
        accept(&field("url"), Some(&one(&long)), None),
        Err(ValueProblem::Long)
    );
    // However it is long, it is cut.
    let (cell, _) = shown("multi", many(&[&long]));
    assert_eq!(
        (cell.value, cell.issue),
        (Some(many(&[&"가".repeat(200)])), Some(CellIssue::Long))
    );

    let unknown = |items: &[&str], suggest: Option<&str>| {
        Some(CellIssue::Unknown {
            items: items.iter().map(|v| (*v).to_owned()).collect(),
            suggest: suggest.map(Into::into),
        })
    };
    let (cell, _) = shown("status", one("완료"));
    assert_eq!(
        (cell.value, cell.issue),
        (Some(one("완료")), unknown(&["완료"], Some("done")))
    );
    let (cell, compared) = shown("multi", many(&["done", "later", "할 일", "todo", "done"]));
    assert_eq!(cell.value, Some(many(&["done", "later", "할 일", "todo"])));
    assert_eq!(cell.issue, unknown(&["later", "할 일"], Some("todo")));
    assert_eq!(compared, Some(Typed::Choices(vec![0, 2])));
    // A line of text is one item.
    assert_eq!(shown("multi", one("doing")).0.value, Some(many(&["doing"])));
}

#[test]
fn a_new_value_is_written_as_its_type_and_keeps_only_old_unknown_items() {
    let take = |kind: &str, new: CellValue, old: Option<CellValue>| {
        accept(&field(kind), Some(&new), old.as_ref())
    };
    let bare = |v: &str| Ok(Put::Bare(v.into()));
    assert_eq!(take("number", one("1.50"), None), bare("1.50"));
    assert_eq!(take("date", one("2026-12-30"), None), bare("2026-12-30"));
    assert_eq!(take("checkbox", one("false"), None), bare("false"));
    assert_eq!(take("select", one("done"), None), bare("done"));
    assert_eq!(take("number", one("017"), None), Err(ValueProblem::Number));
    assert_eq!(
        take("date", one("2026-02-30"), None),
        Err(ValueProblem::Date)
    );
    assert_eq!(
        take("checkbox", one("yes"), None),
        Err(ValueProblem::Checkbox)
    );
    assert_eq!(take("text", many(&["a"]), None), Err(ValueProblem::Shape));
    assert_eq!(
        take("select", many(&["done"]), None),
        Err(ValueProblem::Shape)
    );
    let option = |v: &str| Err(ValueProblem::Option { value: v.into() });
    assert_eq!(
        take("select", one("later"), Some(one("gone"))),
        option("later")
    );
    // What was there may stay, written so that it is read back.
    assert_eq!(
        take("select", one("1: x"), Some(one("1: x"))),
        Ok(Put::Text("1: x".into()))
    );
    assert_eq!(
        take(
            "multi",
            many(&["later", "done", "done"]),
            Some(many(&["later"]))
        ),
        Ok(Put::List(vec!["later".into(), "done".into()]))
    );
    assert_eq!(
        take("multi", many(&["later", "new"]), Some(one("later"))),
        option("new")
    );
    assert_eq!(
        accept(&field("text"), None, Some(&one("a"))),
        Ok(Put::Clear)
    );
}

/// Properties of every type, a table and a board.
const FIELDS: &str = r#""fields":[
 {"key":"note","type":"text","name":"메모"},
 {"key":"link","type":"url","name":"주소"},
 {"key":"num","type":"number","name":"수"},
 {"key":"d","type":"date","name":"날"},
 {"key":"c","type":"checkbox","name":"끝"},
 {"key":"s","type":"select","name":"고름","options":[{"value":"z","name":"Z"},{"value":"a","name":"A"},{"value":"b","name":"B"}]},
 {"key":"m","type":"multi","name":"여럿","options":[{"value":"p","name":"P"},{"value":"q","name":"Q"}]}]"#;

/// A row by its name, which is its title unless `front` says otherwise.
fn row(definition: &Definition, path: &str, title: &str, front: &str) -> TypedRow {
    let text = format!("---\ndevbox-row: ops{front}\n---\n");
    let indexed = IndexedRow {
        hash: String::new(),
        path: path.into(),
        title: title.into(),
        record: read_row(&text).expect("row"),
    };
    let fields: Vec<&Field> = definition.fields.iter().collect();
    type_row(&fields, indexed)
}

fn four(definition: &Definition) -> Vec<TypedRow> {
    vec![
        row(
            definition,
            "1.md",
            "One",
            "/r1\nnote: Alpha\nlink: https://a.example\nnum: 1.50\nd: 2026-01-10\nc: true\ns: a\nm: [p]",
        ),
        row(
            definition,
            "2.md",
            "two",
            "/r2\nnote: beta\nnum: 10\nd: 2026-02-01\nc: false\ns: b\nm: [q, zz, p]",
        ),
        row(definition, "3.md", "Three", "/r3\nnote: ''\nm: []"),
        row(
            definition,
            "4.md",
            "four",
            "/r4\nnote: [list]\nlink: {x: 1}\nnum: abc\nd: 2026-13-01\nc: yes\ns: nope\nm: zz",
        ),
    ]
}

fn titles(rows: &[TypedRow]) -> Vec<&str> {
    rows.iter().map(|r| r.title.as_str()).collect()
}

fn table(sort: &str, filters: &str) -> (Definition, View) {
    let views = format!(
        r#""views":[{{"id":"v","name":"표","type":"table","columns":[],"filters":{filters},"sort":{sort}}}]"#
    );
    let definition = definition(&format!("{FIELDS},{views}"));
    let view = definition.views[0].clone();
    (definition, view)
}

#[test]
fn filters_keep_what_the_table_says() {
    let cases: &[(&str, &str, Option<&str>, &[&str])] = &[
        ("title", "contains", Some(r#""O""#), &["One", "two", "four"]),
        ("title", "is", Some(r#""two""#), &["two"]),
        ("title", "is", Some(r#""Two""#), &[]),
        ("title", "empty", None, &[]),
        ("title", "filled", None, &["One", "two", "Three", "four"]),
        ("note", "contains", Some(r#""ALPH""#), &["One"]),
        ("note", "is", Some(r#""Alpha""#), &["One"]),
        ("note", "is", Some(r#""alpha""#), &[]),
        ("note", "empty", None, &["Three"]),
        ("note", "filled", None, &["One", "two", "four"]),
        ("link", "contains", Some(r#""A.EXAMPLE""#), &["One"]),
        ("link", "is", Some(r#""https://a.example""#), &["One"]),
        ("link", "empty", None, &["two", "Three"]),
        ("link", "filled", None, &["One", "four"]),
        ("num", "is", Some(r#""1.5""#), &["One"]),
        ("num", "before", Some(r#""10""#), &["One"]),
        ("num", "after", Some(r#""1.5""#), &["two"]),
        ("num", "between", Some(r#"["1.5","10"]"#), &["One", "two"]),
        ("num", "between", Some(r#"["10","1.5"]"#), &[]),
        ("num", "empty", None, &["Three"]),
        ("num", "filled", None, &["One", "two", "four"]),
        ("d", "is", Some(r#""2026-02-01""#), &["two"]),
        ("d", "before", Some(r#""2026-02-01""#), &["One"]),
        ("d", "after", Some(r#""2026-01-10""#), &["two"]),
        (
            "d",
            "between",
            Some(r#"["2026-01-10","2026-02-01"]"#),
            &["One", "two"],
        ),
        ("d", "empty", None, &["Three"]),
        ("d", "filled", None, &["One", "two", "four"]),
        ("c", "is", Some(r#""true""#), &["One"]),
        ("c", "is", Some(r#""false""#), &["two"]),
        ("c", "empty", None, &["Three"]),
        ("c", "filled", None, &["One", "two", "four"]),
        ("s", "is", Some(r#""a""#), &["One"]),
        ("s", "empty", None, &["Three"]),
        ("s", "filled", None, &["One", "two", "four"]),
        ("m", "any", Some(r#"["p","q"]"#), &["One", "two"]),
        ("m", "all", Some(r#"["p","q"]"#), &["two"]),
        ("m", "empty", None, &["Three"]),
        ("m", "filled", None, &["One", "two", "four"]),
    ];
    for (key, op, value, kept) in cases {
        let value = value.map_or(String::new(), |v| format!(",\"value\":{v}"));
        let filters = format!(r#"[{{"key":"{key}","op":"{op}"{value}}}]"#);
        let (definition, view) = table("[]", &filters);
        let rows = four(&definition)
            .into_iter()
            .filter(|r| passes(r, &view.filters).is_ok());
        assert_eq!(&titles(&rows.collect::<Vec<_>>()), kept, "{filters}");
    }
    // All of them hold; the first that does not is named.
    let filters = r#"[{"key":"num","op":"filled"},{"key":"c","op":"is","value":"true"},{"key":"title","op":"is","value":"x"}]"#;
    let (definition, view) = table("[]", filters);
    let failed: Vec<_> = four(&definition)
        .iter()
        .map(|r| passes(r, &view.filters))
        .collect();
    assert_eq!(failed, [Err(2), Err(1), Err(0), Err(1)]);
}

#[test]
fn rows_are_sorted_by_every_level_and_then_by_id() {
    let sorted = |sort: &str, rows: &dyn Fn(&Definition) -> Vec<TypedRow>| -> Vec<String> {
        let (definition, view) = table(sort, "[]");
        let mut groups = arrange(&definition, &view, rows(&definition));
        assert_eq!(groups.len(), 1);
        groups.remove(0).1.into_iter().map(|r| r.title).collect()
    };
    let by = |key: &str, dir: &str| format!(r#"[{{"key":"{key}","dir":"{dir}"}}]"#);
    // The written value of each row is its title. Fits, does not fit, has none: in that
    // order both ways.
    let cases: &[(&str, &[&str], &[&str])] = &[
        ("note", &["b", "a", "A"], &["A", "a", "b"]),
        ("link", &["b", "B2", "a"], &["a", "b", "B2"]),
        ("num", &["10", "-1", "2.5"], &["-1", "2.5", "10"]),
        (
            "d",
            &["2026-02-01", "0001-01-01", "2026-01-31"],
            &["0001-01-01", "2026-01-31", "2026-02-01"],
        ),
        ("c", &["true", "false"], &["false", "true"]),
        ("s", &["b", "z", "a"], &["z", "a", "b"]),
        (
            "m",
            &["[q]", "[p, zz, q]", "[p]"],
            &["[p]", "[p, zz, q]", "[q]"],
        ),
    ];
    for (key, written, ascending) in cases {
        let rows = |definition: &Definition| -> Vec<TypedRow> {
            let invalid = if *key == "note" || *key == "link" {
                "{x: 1}"
            } else {
                "[zz]"
            };
            let all = written.iter().copied().map(|v| (v, v));
            let all = all.chain([("none", "''"), ("bad", invalid)]);
            all.enumerate()
                .map(|(i, (title, value))| {
                    let front = format!("/r{i}\n{key}: {value}");
                    row(definition, &format!("{i}.md"), title, &front)
                })
                .collect()
        };
        let mut expected: Vec<&str> = ascending.to_vec();
        expected.extend(["bad", "none"]);
        assert_eq!(sorted(&by(key, "asc"), &rows), expected, "{key} asc");
        let mut expected: Vec<&str> = ascending.iter().rev().copied().collect();
        expected.extend(["bad", "none"]);
        assert_eq!(sorted(&by(key, "desc"), &rows), expected, "{key} desc");
    }

    // Four levels, the title last. `z` comes before `a` in the definition.
    let rows = |definition: &Definition| -> Vec<TypedRow> {
        [
            ("e", "a", "1", "2026-01-01"),
            ("d", "a", "1", "2026-01-02"),
            ("c", "a", "2", "2026-01-02"),
            ("b", "z", "1", "2026-01-01"),
            ("A", "a", "1", "2026-01-02"),
        ]
        .into_iter()
        .map(|(title, s, n, d)| {
            let front = format!("/{title}\ns: {s}\nnum: {n}\nd: {d}");
            row(definition, &format!("{title}.md"), title, &front)
        })
        .collect()
    };
    let four_levels = r#"[{"key":"s","dir":"asc"},{"key":"num","dir":"desc"},{"key":"d","dir":"asc"},{"key":"title","dir":"asc"}]"#;
    assert_eq!(sorted(four_levels, &rows), ["b", "c", "e", "A", "d"]);

    // Equal titles fall back to the row ID, or the path without one; two rows that share
    // an ID stay in path order.
    let same = |definition: &Definition| -> Vec<TypedRow> {
        [
            ("9.md", "/b"),
            ("5.md", ""),
            ("1.md", "/c"),
            ("8.md", "/a"),
            ("7.md", "/a"),
        ]
        .into_iter()
        .map(|(path, id)| row(definition, path, "t", id))
        .collect()
    };
    let paths = |sort: &str| -> Vec<String> {
        let (definition, view) = table(sort, "[]");
        let rows = arrange(&definition, &view, same(&definition)).remove(0).1;
        rows.into_iter().map(|r| r.path).collect()
    };
    let expected = ["5.md", "7.md", "8.md", "9.md", "1.md"];
    assert_eq!(paths("[]"), expected);
    assert_eq!(paths(&by("title", "desc")), expected);
}

#[test]
fn a_board_lists_every_option_and_the_rest() {
    let views = r#""views":[{"id":"k","name":"판","type":"board","groupBy":"s","columns":[],"filters":[{"key":"title","op":"contains","value":"k"}],"sort":[{"key":"title","dir":"desc"}]}]"#;
    let definition = definition(&format!("{FIELDS},{views}"));
    let rows: Vec<TypedRow> = [
        ("k1", "s: a"),
        ("k2", "s: gone"),
        ("k3", "s: a"),
        ("k4", ""),
        ("k5", "s: b"),
        ("out", "s: a"),
    ]
    .into_iter()
    .map(|(title, value)| row(&definition, title, title, &format!("/{title}\n{value}")))
    .collect();
    let groups = arrange(&definition, &definition.views[0], rows);
    let found: Vec<(Option<&str>, Vec<&str>)> = groups
        .iter()
        .map(|(option, rows)| (option.as_deref(), titles(rows)))
        .collect();
    assert_eq!(
        found,
        [
            (Some("z"), vec![]),
            (Some("a"), vec!["k3", "k1"]),
            (Some("b"), vec!["k5"]),
            (None, vec!["k4", "k2"]),
        ]
    );
    let gone = &groups[3].1[1].cells["s"].0;
    assert!(
        matches!(gone.issue, Some(CellIssue::Unknown { .. })),
        "{gone:?}"
    );
}
