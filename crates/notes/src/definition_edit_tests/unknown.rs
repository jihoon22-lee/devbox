//! What this app does not know in a definition stays through every change.
use super::*;

const UNKNOWN: &str = r#"{
  "version": 1,
  "id": "ops",
  "fields": [
    { "key": "s", "type": "status", "name": "상태", "options": [
      { "value": "a", "name": "A", "color": null, "on": true },
      { "value": "b", "name": "B", "color": 1.10 }
    ], "width": 1.10 },
    { "key": "due", "type": "date", "name": "기한", "big": 12345678901234567890 }
  ],
  "views": [
    { "id": "v", "name": "표", "type": "table", "columns": ["s", "due"], "groupBy": "due", "filters": [{ "key": "due", "op": "between", "value": ["2026-12-01", "2026-12-31"], "note": "a\"b" }, { "key": "s", "op": "is", "value": "a", "n": 1 }, { "key": "s", "op": "is", "value": "b", "n": 2 }], "sort": [{ "key": "due", "dir": "desc", "x": {} }, { "key": "title", "dir": "asc", "y": 2 }], "extra": { "z": [1, { "b": 2, "a": [] }], "y": -1.5e+3 } },
    { "id": "k", "name": "판", "type": "board", "groupBy": "s", "filters": [], "sort": [], "wide": true }
  ],
  "later": { "a": 1 }
}
"#;

#[test]
fn unknown_keys_survive_every_change() {
    let mut text = UNKNOWN.to_owned();
    let mut step = |name: &str, wanted: DatabaseChange, parts: &[(&str, &str)]| {
        let json = read_json(&text).expect(name);
        let new = change(&json, &wanted).expect(name).expect(name);
        text = replaced(&text, name, parts);
        assert_eq!(write_definition(&new), text, "{name}");
        // The definition is the wanted one now.
        assert_eq!(change(&new, &wanted).expect(name), None, "{name}");
    };
    let filter = |key: &str, op, value| Filter {
        key: key.into(),
        op,
        value,
    };
    let sort = |key: &str, dir| Sort {
        key: key.into(),
        dir,
    };
    let days = vec!["2026-12-01".to_owned(), "2026-12-31".to_owned()];
    let view = View {
        name: "새 표".into(),
        columns: vec!["due".into()],
        filters: vec![
            filter("s", Op::Is, Some(CellValue::Text("b".into()))),
            filter("title", Op::Filled, None),
            filter("due", Op::Between, Some(CellValue::List(days))),
        ],
        sort: vec![sort("title", Dir::Desc), sort("due", Dir::Desc)],
        ..table("v")
    };
    // `groupBy` is nothing a table has, so it stays like any other thing.
    step(
        "set a view",
        DatabaseChange::SetView { view },
        &[
            (r#""name": "표""#, r#""name": "새 표""#),
            (r#"["s", "due"]"#, r#"["due"]"#),
            (
                r#"[{ "key": "due", "op": "between", "value": ["2026-12-01", "2026-12-31"], "note": "a\"b" }, { "key": "s", "op": "is", "value": "a", "n": 1 }, { "key": "s", "op": "is", "value": "b", "n": 2 }]"#,
                r#"[{ "key": "s", "op": "is", "value": "b", "n": 2 }, { "key": "title", "op": "filled" }, { "key": "due", "op": "between", "value": ["2026-12-01", "2026-12-31"], "note": "a\"b" }]"#,
            ),
            (
                r#"[{ "key": "due", "dir": "desc", "x": {} }, { "key": "title", "dir": "asc", "y": 2 }]"#,
                r#"[{ "key": "title", "dir": "desc", "y": 2 }, { "key": "due", "dir": "desc", "x": {} }]"#,
            ),
        ],
    );
    let added = r#"    { "id": "n", "name": "새 표", "type": "table", "columns": [], "filters": [], "sort": [] }"#;
    step(
        "add a view",
        DatabaseChange::AddView { view: table("n") },
        &[(
            "\"wide\": true }\n",
            &format!("\"wide\": true }},\n{added}\n"),
        )],
    );
    step(
        "rename a field with choices",
        rename("s", "단계"),
        &[("상태", "단계")],
    );
    step("rename a field", rename("due", "마감"), &[("기한", "마감")]);
    step(
        "set the options",
        options("s", &[("c", "C"), ("b", "나"), ("a", "A")]),
        &[(
            "      { \"value\": \"a\", \"name\": \"A\", \"color\": null, \"on\": true },\n      { \"value\": \"b\", \"name\": \"B\", \"color\": 1.10 }\n",
            "      { \"value\": \"c\", \"name\": \"C\" },\n      { \"value\": \"b\", \"name\": \"나\", \"color\": 1.10 },\n      { \"value\": \"a\", \"name\": \"A\", \"color\": null, \"on\": true }\n",
        )],
    );
    step(
        "add a field",
        DatabaseChange::AddField {
            field: text_field("memo"),
            view: Some("v".into()),
        },
        &[
            (
                "\"big\": 12345678901234567890 }\n",
                "\"big\": 12345678901234567890 },\n    { \"key\": \"memo\", \"type\": \"text\", \"name\": \"새 속성\" }\n",
            ),
            (r#"["due"]"#, r#"["due", "memo"]"#),
        ],
    );
    step(
        "leave out an option",
        options("s", &[("c", "C"), ("a", "A")]),
        &[
            (
                "      { \"value\": \"b\", \"name\": \"나\", \"color\": 1.10 },\n",
                "",
            ),
            (r#"{ "key": "s", "op": "is", "value": "b", "n": 2 }, "#, ""),
        ],
    );
    // The table's own `groupBy` names it and is still not used.
    step(
        "remove a field",
        remove_field("due"),
        &[
            (
                "    { \"key\": \"due\", \"type\": \"date\", \"name\": \"마감\", \"big\": 12345678901234567890 },\n",
                "",
            ),
            (r#"["due", "memo"]"#, r#"["memo"]"#),
            (
                r#", { "key": "due", "op": "between", "value": ["2026-12-01", "2026-12-31"], "note": "a\"b" }"#,
                "",
            ),
            (r#", { "key": "due", "dir": "desc", "x": {} }"#, ""),
        ],
    );
    step(
        "remove a view",
        remove_view("k"),
        &[(
            "    { \"id\": \"k\", \"name\": \"판\", \"type\": \"board\", \"groupBy\": \"s\", \"filters\": [], \"sort\": [], \"wide\": true },\n",
            "",
        )],
    );
    step(
        "remove a field that grouped",
        remove_field("s"),
        &[(
            "    { \"key\": \"s\", \"type\": \"status\", \"name\": \"단계\", \"options\": [\n      { \"value\": \"c\", \"name\": \"C\" },\n      { \"value\": \"a\", \"name\": \"A\", \"color\": null, \"on\": true }\n    ], \"width\": 1.10 },\n",
            "",
        )],
    );
    step(
        "remove the new view",
        remove_view("n"),
        &[(&format!(" }},\n{added}\n"), " }\n")],
    );
    assert!(text.contains(r#""groupBy": "due""#) && text.contains(r#""later": { "a": 1 }"#));
}
