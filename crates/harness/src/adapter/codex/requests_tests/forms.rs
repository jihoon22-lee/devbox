//! Forms, URLs and the questions of Codex.

use super::*;

#[test]
fn a_form_has_a_field_per_property_and_its_values_go_back_typed() {
    let mut drive = drive();
    let params = form(json!({
        "a": {"type": "string", "enum": ["x", "y"], "enumNames": ["X", "Y"], "default": "y"},
        "b": {"type": "string", "oneOf": [{"const": "1", "title": "One"}]},
        "c": {"type": "array", "items": {"type": "string", "enum": ["m", "n"]}},
        "d": {"type": "integer"},
        "e": {"type": "boolean", "default": false},
        "f": {"type": "string", "format": "date"},
        "g": {"type": "string", "title": "Name", "description": "Yours"},
        "h": {"type": "string"},
    }));
    let request = card(&ask(&mut drive, 0, ELICITATION, params));
    let ChatAsk::Question {
        asker,
        text,
        fields,
    } = &request.ask
    else {
        panic!("{request:?}");
    };
    assert_eq!(asker.as_deref(), Some("s"));
    assert_eq!(text, "Fill in");
    let kinds: Vec<FieldKind> = fields.iter().map(|field| field.kind).collect();
    use FieldKind::{Date, Many, Number, One, Text};
    assert_eq!(kinds, [One, One, Many, Number, One, Date, Text, Text]);
    assert!(fields[0].required && !fields[1].required);
    assert_eq!(fields[0].preset, ["y"]);
    assert_eq!(fields[0].options[0].label, "X");
    assert_eq!(fields[1].options[0].value, "1");
    assert_eq!(fields[4].preset, ["false"]);
    let yes: Vec<(&str, &str)> = fields[4]
        .options
        .iter()
        .map(|option| (option.value.as_str(), option.label.as_str()))
        .collect();
    assert_eq!(yes, [("true", "예"), ("false", "아니요")]);
    assert_eq!(fields[6].label, "Name\nYours");
    assert_eq!(request.answers, [ChatChoice::Refuse]);
    assert!(request.complete);

    let values: &[(&str, &[&str])] = &[
        ("a", &["x"]),
        ("c", &["m", "n"]),
        ("d", &["3"]),
        ("e", &["true"]),
        ("f", &["2026-12-24"]),
        ("g", &["me"]),
        ("h", &[""]),
    ];
    fill(&mut drive, "g1-0", values);
    let content = json!({"a": "x", "c": ["m", "n"], "d": 3, "e": true,
        "f": "2026-12-24", "g": "me"});
    let result = json!({"action": "accept", "content": content, "_meta": null});
    assert_eq!(sent(&drive), &json!({"id": 0, "result": result}));
}

#[test]
fn a_form_without_fields_and_a_url_are_confirmed_or_refused() {
    let url = json!({"serverName": "s", "mode": "url", "message": "Sign in",
        "url": "https://x", "elicitationId": "e", "_meta": null});
    let empty = form(json!({}));
    for (params, text, content) in [
        (url, "주소: https://x\nSign in", Value::Null),
        (empty, "Fill in", json!({})),
    ] {
        for (choice, result) in [
            (
                ChatChoice::Accept,
                json!({"action": "accept", "content": content, "_meta": null}),
            ),
            (
                ChatChoice::Refuse,
                json!({"action": "decline", "content": null, "_meta": null}),
            ),
        ] {
            let mut drive = drive();
            let request = card(&ask(&mut drive, 0, ELICITATION, params.clone()));
            assert_eq!(
                request.ask,
                ChatAsk::Question {
                    asker: Some("s".into()),
                    text: text.into(),
                    fields: Vec::new()
                }
            );
            assert_eq!(request.answers, [ChatChoice::Accept, ChatChoice::Refuse]);
            choose(&mut drive, "g1-0", choice);
            assert_eq!(sent(&drive), &json!({"id": 0, "result": result}));
        }
    }
}

#[test]
fn questions_are_fields_and_a_secret_is_not_saved() {
    let mut drive = drive();
    let request = card(&ask(&mut drive, 0, INPUT, input()));
    let ChatAsk::Question { asker, fields, .. } = &request.ask else {
        panic!("{request:?}");
    };
    assert_eq!(*asker, None, "the tool itself asks");
    assert_eq!(
        fields[0],
        ChatField {
            name: "q1".into(),
            label: "Pick\nRed or blue?".into(),
            kind: FieldKind::One,
            options: vec![FieldOption {
                value: "Red".into(),
                label: "Red".into(),
                description: Some("r".into()),
            }],
            other: true,
            ..ChatField::default()
        }
    );
    assert_eq!(fields[1].kind, FieldKind::Text);
    assert!(fields[1].secret);

    // The write is left unconfirmed, so the state still holds what it keeps of it.
    let answer = ChatAnswer::Fields {
        fields: vec![
            FieldAnswer {
                name: "q1".into(),
                values: vec!["Red".into()],
            },
            FieldAnswer {
                name: "q2".into(),
                values: vec!["hunter2".into()],
            },
        ],
    };
    drive.unconfirmed(Input::Do(Command::Answer {
        request: "g1-0".into(),
        answer,
    }));
    assert!(!drive.adapter.save().state.contains("hunter2"));
    let answers = json!({"q1": {"answers": ["Red"]}, "q2": {"answers": ["hunter2"]}});
    assert_eq!(
        sent(&drive),
        &json!({"id": 0, "result": {"answers": answers}})
    );
}

#[test]
fn a_refused_question_sends_no_answers() {
    let mut drive = drive();
    ask(&mut drive, 0, INPUT, input());
    choose(&mut drive, "g1-0", ChatChoice::Refuse);
    assert_eq!(sent(&drive), &json!({"id": 0, "result": {"answers": {}}}));
}
