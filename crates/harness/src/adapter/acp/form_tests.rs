//! Questions, against the recorded traces and made-up lines.

use super::Part;
use super::open_tests::Talk;
use super::plain::Plain;
use super::replay::{ANTIGRAVITY, OPENCODE, Traced, replay};
use super::turn_tests::{asked, ended, update};
use crate::adapter::antigravity::Antigravity;
use crate::adapter::opencode::OpenCode;
use crate::adapter::*;
use crate::model::{
    ChatAnswer, ChatAsk, ChatChoice, ChatField, ChatItemBody, ChatRequest, FieldAnswer, FieldKind,
    FieldOption, ItemStatus,
};
use serde_json::{Value, json};

use ChatChoice::{Accept, Refuse, RefuseAndStop};
use FieldKind::{Date, Many, Number, One, Text};

/// An `elicitation/create` of the conversation with the properties written as `properties`.
fn form(id: u64, properties: &str, required: &str) -> String {
    format!(
        r#"{{"id":{id},"method":"elicitation/create","params":{{"mode":"form","sessionId":"n1","toolCallId":"c","message":"Q","requestedSchema":{{"type":"object","properties":{properties},"required":{required}}}}}}}"#
    )
}

fn card(events: &[Event]) -> ChatRequest {
    let mut cards = events.iter().filter_map(|event| match event {
        Event::Item(item) => match &item.body {
            ChatItemBody::Request(request) => Some(request.as_ref().clone()),
            _ => None,
        },
        _ => None,
    });
    let card = cards.next().expect("a card");
    assert_eq!(cards.next(), None, "{events:?}");
    card
}

/// Asks the form and returns its card.
fn ask(talk: &mut Talk, properties: &str) -> ChatRequest {
    card(&talk.raw(form(0, properties, "[]").as_bytes()).events)
}

fn fields(card: &ChatRequest) -> &[ChatField] {
    match &card.ask {
        ChatAsk::Question { fields, .. } => fields,
        ask => panic!("a question: {ask:?}"),
    }
}

/// Name, kind and whether a value may be typed.
fn shapes(card: &ChatRequest) -> Vec<(&str, FieldKind, bool)> {
    let fields = fields(card).iter();
    fields
        .map(|field| (field.name.as_str(), field.kind, field.other))
        .collect()
}

fn given(values: &[(&str, &[&str])]) -> ChatAnswer {
    let fields = values.iter().map(|(name, values)| FieldAnswer {
        name: (*name).into(),
        values: values.iter().map(|value| (*value).into()).collect(),
    });
    ChatAnswer::Fields {
        fields: fields.collect(),
    }
}

fn answer(talk: &mut Talk, answer: ChatAnswer) -> Step {
    talk.feed(Input::Do(Command::Answer {
        request: "g1-r1".into(),
        answer,
    }))
}

fn choose(talk: &mut Talk, choice: ChatChoice) -> Step {
    answer(talk, ChatAnswer::Choice { choice })
}

/// The `result` of the one line a step wrote.
fn result(step: &Step) -> Value {
    let written = super::replay::written(step);
    assert_eq!(written.len(), 1, "{step:?}");
    written[0]["result"].clone()
}

fn accept(content: Value) -> Value {
    json!({"action": "accept", "content": content})
}

fn option(value: &str, label: &str, description: Option<&str>) -> FieldOption {
    FieldOption {
        value: value.into(),
        label: label.into(),
        description: description.map(str::to_owned),
    }
}

/// The line of the question, the fields' names and kinds, and the line and content of the
/// answer.
type Recorded = (usize, &'static [(&'static str, FieldKind)], usize);

#[test]
fn every_recorded_question_gives_its_events() {
    const OPENCODE_FORM: &[(&str, FieldKind)] = &[("q0", One), ("q1", Many)];
    const ANTIGRAVITY_FORM: &[(&str, FieldKind)] = &[("q1", One), ("q2", Many)];
    let rows: [(&Traced, &str, &str, Vec<Recorded>); 5] = [
        (
            &OPENCODE,
            "05-question-form",
            "Questions",
            vec![(10, &[("q0", One)], 11)],
        ),
        (
            &OPENCODE,
            "15-form-partial",
            "Questions",
            vec![
                (14, OPENCODE_FORM, 15),
                (23, OPENCODE_FORM, 24),
                (32, OPENCODE_FORM, 33),
                (41, OPENCODE_FORM, 42),
            ],
        ),
        (
            &ANTIGRAVITY,
            "05-question-form",
            "The agent has 2 questions.",
            vec![(10, ANTIGRAVITY_FORM, 11)],
        ),
        (
            &ANTIGRAVITY,
            "05-question-decline",
            "The agent has 2 questions.",
            vec![(11, ANTIGRAVITY_FORM, 12)],
        ),
        (
            &ANTIGRAVITY,
            "15-form-partial",
            "The agent has 2 questions.",
            vec![
                (15, ANTIGRAVITY_FORM, 16),
                (25, ANTIGRAVITY_FORM, 26),
                (35, ANTIGRAVITY_FORM, 36),
                (45, ANTIGRAVITY_FORM, 46),
            ],
        ),
    ];
    for (traced, name, message, questions) in rows {
        let lines = traced.lines(name);
        let replayed = replay(traced, name);
        for (at, (asked, expected, answered)) in questions.into_iter().enumerate() {
            let card = card(&replayed.events[&asked]);
            assert_eq!(card.id, format!("g1-r{}", at + 1), "{name}:{asked}");
            assert!(card.complete && card.about.is_some(), "{name}:{asked}");
            let ChatAsk::Question { text, .. } = &card.ask else {
                panic!("a question");
            };
            assert_eq!(text, message);
            let shown: Vec<_> = expected
                .iter()
                .map(|&(name, kind)| (name, kind, true))
                .collect();
            assert_eq!(shapes(&card), shown, "{name}:{asked}");
            let refusal = if std::ptr::eq(traced, &OPENCODE) {
                RefuseAndStop
            } else {
                Refuse
            };
            assert_eq!(card.answers, [refusal], "{name}:{asked}");
            let written = &replayed.sent[&answered];
            assert_eq!(written.len(), 1, "{name}:{answered}");
            assert_eq!(written[0]["id"], lines[answered - 1]["msg"]["id"]);
            assert_eq!(
                written[0]["result"],
                lines[answered - 1]["msg"]["result"],
                "{name}:{answered}"
            );
            let closed = Event::RequestClosed { request: card.id };
            assert!(replayed.events[&answered].contains(&closed));
            // Antigravity takes no second prompt while it waits for an answer.
            if std::ptr::eq(traced, &ANTIGRAVITY) {
                let steers = |line: usize| {
                    let mut events = replayed.events[&line].iter();
                    events.find_map(|event| match event {
                        Event::Features(features) => Some(features.steer),
                        _ => None,
                    })
                };
                assert_eq!(steers(asked), Some(false), "{name}:{asked}");
                assert_eq!(steers(answered), Some(true), "{name}:{answered}");
            }
        }
    }

    let first = card(&replay(&OPENCODE, "05-question-form").events[&10]);
    let fields = fields(&first);
    assert_eq!(fields[0].label, "Pick: Which one?");
    assert_eq!(
        fields[0].options,
        [
            option("bun", "bun", Some("b")),
            option("npm", "npm", Some("n"))
        ]
    );
    let second = card(&replay(&ANTIGRAVITY, "05-question-form").events[&10]);
    let labels: Vec<&str> = self::fields(&second)
        .iter()
        .map(|field| field.label.as_str())
        .collect();
    assert_eq!(labels, ["Which one?", "Which many?"]);
    for (traced, name, line, end) in [
        (&OPENCODE, "05-question-form", 15, TurnEnd::Completed),
        (&ANTIGRAVITY, "05-question-form", 16, TurnEnd::Completed),
        (&ANTIGRAVITY, "05-question-decline", 17, TurnEnd::Completed),
    ] {
        let replayed = replay(traced, name);
        assert!(
            replayed.events[&line].contains(&ended("g1-t1", end)),
            "{name}"
        );
    }
    let tokens = Event::Tokens(TokenCount {
        input: 1001,
        output: 20,
        cache_read: 400,
        cache_write: 0,
    });
    assert!(replay(&ANTIGRAVITY, "15-form-partial").events[&10].contains(&tokens));
    let running = |events: &[Event]| {
        events.iter().any(|event| {
            matches!(event, Event::Item(item)
                if matches!(item.body, ChatItemBody::Tool { status: ItemStatus::Running, .. }))
        })
    };
    assert!(running(&replay(&OPENCODE, "05-question-form").events[&9]));
    assert!(running(
        &replay(&ANTIGRAVITY, "05-question-form").events[&9]
    ));
    for (traced, name, line) in [
        (&OPENCODE, "05-question-form", 12),
        (&ANTIGRAVITY, "05-question-form", 13),
        (&ANTIGRAVITY, "05-question-decline", 14),
    ] {
        let replayed = replay(traced, name);
        let done = replayed.events[&line].iter().any(|event| {
            matches!(event, Event::Item(item)
                if matches!(item.body, ChatItemBody::Tool { status: ItemStatus::Done, .. }))
        });
        assert!(done, "{name}:{line}");
    }
}

#[test]
fn each_kind_of_field() {
    let properties = r#"{
        "o": {"type": "string", "title": "T", "description": "D\u202e",
              "oneOf": [{"const": "a", "title": "A", "description": "d"}, {"const": "b\u0007"}]},
        "a": {"type": "string", "anyOf": [{"const": "x", "title": "X"}], "default": "x"},
        "e": {"type": "string", "enum": ["y", "z"]},
        "m": {"type": "array", "description": "many", "items": {"enum": ["1", "2"]},
              "default": ["1"]},
        "b": {"type": "boolean", "default": false},
        "n": {"type": "number", "title": "N"},
        "i": {"type": "integer", "default": 3},
        "d": {"type": "string", "format": "date"},
        "t": {"type": "string", "default": "p\u001b"}
    }"#;
    let mut talk = asked(&Plain);
    let card = card(&talk.raw(form(0, properties, r#"["b"]"#).as_bytes()).events);
    assert!(card.complete);
    assert_eq!(card.answers, [Refuse]);
    let fields = fields(&card);
    let kinds: Vec<_> = fields.iter().map(|field| field.kind).collect();
    assert_eq!(
        kinds,
        [One, One, One, Many, One, Number, Number, Date, Text]
    );
    let labels: Vec<_> = fields.iter().map(|field| field.label.as_str()).collect();
    assert_eq!(
        labels,
        ["T: D\\u{202e}", "a", "e", "many", "b", "N", "i", "d", "t"]
    );
    assert_eq!(
        fields[0].options,
        [
            option("A", "A", Some("d")),
            option("b\u{7}", "b\\u{7}", None)
        ]
    );
    assert_eq!(
        fields[4].options,
        [option("예", "예", None), option("아니요", "아니요", None)]
    );
    let presets: Vec<_> = fields.iter().map(|field| field.preset.join(",")).collect();
    assert_eq!(
        presets,
        ["", "X", "", "1", "아니요", "", "3", "", "p\\u{1b}"]
    );
    let required: Vec<_> = fields.iter().map(|field| field.required).collect();
    assert_eq!(required.iter().filter(|required| **required).count(), 1);
    assert!(required[4]);
    let step = answer(
        &mut talk,
        given(&[
            ("b", &["예"]),
            ("n", &["7"]),
            ("d", &["2026-12-24"]),
            ("t", &[""]),
            ("e", &["y"]),
        ]),
    );
    let content = json!({"b": true, "n": 7, "d": "2026-12-24", "e": "y"});
    assert_eq!(result(&step), accept(content));
}

#[test]
fn fields_keep_their_order() {
    let text = r#"{"type":"string"}"#;
    let properties = format!(r#"{{"q2":{text},"q10":{text},"q1":{text}}}"#);
    let card = ask(&mut asked(&Plain), &properties);
    let names: Vec<_> = fields(&card).iter().map(|field| &field.name).collect();
    assert_eq!(names, ["q2", "q10", "q1"]);
}

#[test]
fn an_unknown_field_can_only_be_refused() {
    let rows = [
        r#"{"a":{"type":"string"},"b":{"type":"object"}}"#,
        r#"{"a":{}}"#,
        r#"{"a":5}"#,
        r#"{"a":{"type":"array","items":{"type":"string"}}}"#,
        r#"{"a":{"type":"string","enum":[1]}}"#,
        r#"{"a":{"type":"string","oneOf":[{"title":"x"}]}}"#,
        r#"{"a":{"type":"string","title":5}}"#,
        r#"{"a":{"type":"string","title":"\ud83d"}}"#,
        r#"{"a":{"type":"string"},"a":{"type":"string"}}"#,
        "5",
    ];
    for properties in rows {
        let mut talk = asked(&OpenCode);
        let card = ask(&mut talk, properties);
        assert!(!card.complete, "{properties}");
        assert_eq!(card.answers, [RefuseAndStop], "{properties}");
        assert_eq!(fields(&card), [], "{properties}");
        let step = choose(&mut talk, Accept);
        assert!(step.writes.is_empty(), "{properties}");
        let step = answer(&mut talk, given(&[]));
        assert!(step.writes.is_empty(), "{properties}");
        let step = choose(&mut talk, Refuse);
        assert_eq!(result(&step), json!({"action": "decline"}));
    }
}

#[test]
fn a_form_without_fields() {
    let mut talk = asked(&OpenCode);
    let card = ask(&mut talk, "{}");
    assert!(card.complete);
    assert_eq!(card.answers, [Accept, RefuseAndStop]);
    let step = answer(&mut talk, given(&[]));
    assert!(step.writes.is_empty());
    let step = choose(&mut talk, Accept);
    assert_eq!(result(&step), accept(json!({})));
}

#[test]
fn an_answer_has_to_fit_the_form() {
    let properties = r#"{
        "i": {"type": "integer"},
        "n": {"type": "number"},
        "d": {"type": "string", "format": "date"},
        "e": {"type": "string", "enum": ["y", "z"]}
    }"#;
    let failed = Event::AnswerFailed {
        request: "g1-r1".into(),
    };
    let mut talk = asked(&Plain);
    ask(&mut talk, properties);
    let rows = [
        given(&[("x", &["1"])]),
        given(&[("i", &["x"])]),
        given(&[("i", &["1.5"])]),
        given(&[("i", &["1", "2"])]),
        given(&[("n", &[" 1"])]),
        given(&[("d", &["2026-13-01"])]),
        given(&[("e", &["w"])]),
        given(&[("e", &["y", "z"])]),
        given(&[("i", &["1"]), ("i", &["2"])]),
        ChatAnswer::Choice { choice: Accept },
        ChatAnswer::Choice {
            choice: ChatChoice::AllowOnce,
        },
    ];
    for wrong in rows {
        let step = answer(&mut talk, wrong.clone());
        assert_eq!(step.events, std::slice::from_ref(&failed), "{wrong:?}");
        assert!(step.writes.is_empty(), "{wrong:?}");
    }
    let step = answer(&mut talk, given(&[("n", &["-1.5"])]));
    assert_eq!(result(&step), accept(json!({"n": -1.5})));
}

#[test]
fn a_typed_answer_goes_to_its_own_field() {
    let parts: [(&dyn Part, &str); 2] = [(&OpenCode, "custom"), (&Antigravity, "other")];
    for (part, suffix) in parts {
        let list = r#"{"type":"array","items":{"enum":["x","y"]}}"#;
        let text = r#"{"type":"string"}"#;
        let properties = format!(
            r#"{{"q1":{list},"q1_{suffix}":{text},"t":{text},"t_{suffix}":{text},"z_{suffix}":{text}}}"#
        );
        let mut talk = asked(part);
        let card = ask(&mut talk, &properties);
        let (t, z) = (format!("t_{suffix}"), format!("z_{suffix}"));
        let expected = [
            ("q1", Many, true),
            ("t", Text, false),
            (t.as_str(), Text, false),
            (z.as_str(), Text, false),
        ];
        assert_eq!(shapes(&card), expected, "{suffix}");
        let step = answer(&mut talk, given(&[("q1", &["x", "more", "again"])]));
        let mut content = json!({"q1": ["x"]});
        content[format!("q1_{suffix}")] = json!("more, again");
        assert_eq!(result(&step), accept(content), "{suffix}");
    }
}

/// Antigravity's values are ordinals: "2" must not mean the second option when it is typed.
#[test]
fn an_answer_is_told_by_the_words_on_the_card() {
    let listed = r#"[{"const":"1","title":"three"},{"const":"2","title":"five"},{"const":"3"}]"#;
    let rows = [
        (
            format!(r#"{{"type":"string","oneOf":{listed},"default":"2"}}"#),
            vec![
                (&["2"][..], json!({"q1_other": "2"})),
                (&["five"], json!({"q1": "2"})),
                (&["3"], json!({"q1": "3"})),
            ],
        ),
        (
            format!(r#"{{"type":"array","items":{{"anyOf":{listed}}},"default":["2"]}}"#),
            vec![(&["three", "2"][..], json!({"q1": ["1"], "q1_other": "2"}))],
        ),
    ];
    for (property, answers) in rows {
        for (values, content) in answers {
            let properties = format!(r#"{{"q1":{property},"q1_other":{{"type":"string"}}}}"#);
            let mut talk = asked(&Antigravity);
            let card = ask(&mut talk, &properties);
            let shown: Vec<_> = fields(&card)[0]
                .options
                .iter()
                .map(|option| option.value.as_str())
                .collect();
            assert_eq!(shown, ["three", "five", "3"]);
            assert_eq!(fields(&card)[0].preset, ["five"]);
            let step = answer(&mut talk, given(&[("q1", values)]));
            assert_eq!(result(&step), accept(content), "{values:?}");
        }
    }
    let alike = [
        r#"[{"const":"a","title":"x"},{"const":"b","title":"x"}]"#,
        r#"[{"const":"a","title":"x\u202e"},{"const":"b","title":"x\\u{202e}"}]"#,
        r#"[{"const":"five"},{"const":"2","title":"five"}]"#,
    ];
    for listed in alike {
        let properties = format!(r#"{{"q":{{"type":"string","oneOf":{listed}}}}}"#);
        let card = ask(&mut asked(&Antigravity), &properties);
        assert!(!card.complete, "{listed}");
        assert_eq!(card.answers, [Refuse], "{listed}");
    }
}

#[test]
fn a_refused_question_ends_only_opencodes_turn() {
    let parts: [(&dyn Part, ChatChoice, TurnEnd); 2] = [
        (&OpenCode, RefuseAndStop, TurnEnd::Interrupted),
        (&Antigravity, Refuse, TurnEnd::Completed),
    ];
    for (part, choice, end) in parts {
        let mut talk = asked(part);
        assert_eq!(ask(&mut talk, "{}").answers, [Accept, choice]);
        talk.raw(form(1, "{}", "[]").as_bytes());
        let step = choose(&mut talk, choice);
        let written = super::replay::written(&step);
        assert_eq!(written[0]["result"], json!({"action": "decline"}));
        // OpenCode drops the other question of the turn.
        let others = written[1..].iter().map(|line| line["result"].clone());
        let cancelled = json!({"action": "cancel"});
        let expected = if end == TurnEnd::Interrupted {
            vec![cancelled]
        } else {
            Vec::new()
        };
        assert_eq!(others.collect::<Vec<_>>(), expected);
        talk.reply(json!({"stopReason": "end_turn"}));
        assert!(talk.events.contains(&ended("g1-t1", end)));
    }
}

#[test]
fn a_withdrawn_question_is_cancelled() {
    let mut talk = asked(&Plain);
    update(
        &mut talk,
        json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "c",
            "name": "question",
            "status": "in_progress",
            "rawInput": {"a": 1},
        }),
    );
    assert_eq!(ask(&mut talk, "{}").about.as_deref(), Some("g1-t1/1"));
    let step = talk.line(&json!({"method": "$/cancel_request", "params": {"requestId": 0}}));
    assert_eq!(result(&step), json!({"action": "cancel"}));
    let closed = Event::RequestClosed {
        request: "g1-r1".into(),
    };
    assert_eq!(step.events, [closed]);
}

#[test]
fn only_forms_are_questions() {
    let mut talk = asked(&OpenCode);
    let params = json!({"sessionId": "n1", "mode": "url", "message": "Q", "url": "http://x"});
    let step = talk.line(&json!({"id": 0, "method": "elicitation/create", "params": params}));
    let written = super::replay::written(&step);
    assert_eq!(written[0]["error"]["code"], -32601);
    assert!(matches!(
        &step.events[..],
        [Event::Item(item)] if matches!(&item.body, ChatItemBody::Notice { text, .. }
            if text == "elicitation/create")
    ));
    let long = "a".repeat(300);
    let line = json!({"id": long, "method": "elicitation/create",
        "params": {"sessionId": "n1", "mode": "form"}});
    let step = talk.line(&line);
    assert_eq!(super::replay::written(&step)[0]["error"]["code"], -32601);
}

#[test]
fn password_and_write_only_answers_have_no_preset() {
    let mut talk = asked(&Antigravity);
    let card = ask(
        &mut talk,
        r#"{
        "key":{"type":"string","format":"password","default":"hidden"},
        "q1":{"type":"string","enum":["a"],"default":"a"},
        "q1_other":{"type":"string","writeOnly":true,"default":"hidden"}
    }"#,
    );
    assert_eq!(fields(&card).len(), 2);
    assert!(
        fields(&card)
            .iter()
            .all(|field| field.secret && field.preset.is_empty())
    );
    assert!(fields(&card)[1].other);
    assert!(!talk.save().contains("hidden"));
}

#[test]
fn an_unreadable_or_incomplete_schema_cannot_be_accepted() {
    for line in [
        form(1, "null", "[]"),
        form(1, "{}", r#"["unknown"]"#),
        form(1, "{}", "[]").replace(r#""properties":{},"#, ""),
    ] {
        let mut talk = asked(&OpenCode);
        let card = card(&talk.raw(line.as_bytes()).events);
        assert!(!card.complete);
        assert_eq!(card.answers, [RefuseAndStop]);
    }
}
