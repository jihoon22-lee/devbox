//! The cards of the dialogs both tools have, and how each is answered.

use crate::adapter::rpc::asked::Asked;
use crate::adapter::rpc::dialogs::{Dialogs, card};
use crate::adapter::rpc::pipe::Pipe;
use crate::adapter::rpc::talk::Talk;
use crate::adapter::{Event, Open, Step, TurnBy};
use crate::model::*;
use serde_json::{Value, json};
use std::time::Duration;

#[derive(Default)]
struct Chat {
    dialogs: Dialogs,
    pipe: Pipe,
    talk: Talk,
}

impl Chat {
    fn new() -> Self {
        let mut chat = Self::default();
        chat.talk.place(&Open {
            generation: 1,
            ..Open::default()
        });
        chat
    }

    fn asked(&mut self, line: Value) -> Step {
        let asked: Asked = serde_json::from_value(line).expect("a request");
        let mut step = Step::default();
        let (pipe, talk) = (&mut self.pipe, &mut self.talk);
        self.dialogs
            .asked(&mut step, pipe, talk, &asked, |asked, _| card(asked));
        step
    }

    fn answer(&mut self, id: &str, answer: ChatAnswer) -> Step {
        let mut step = Step::default();
        let request = format!("g1-{id}");
        self.dialogs
            .answer(&mut step, &mut self.pipe, &self.talk, &request, &answer);
        step
    }

    fn wrote(&mut self, id: &str) -> Vec<Event> {
        let mut step = Step::default();
        self.dialogs.wrote(&mut step, &format!("g1-{id}"));
        step.events
    }

    fn woke(&mut self) -> Vec<Event> {
        let mut step = Step::default();
        self.dialogs.woke(&mut step);
        step.events
    }
}

fn lines(step: &Step) -> Vec<Value> {
    let line = |write: &crate::adapter::Write| serde_json::from_slice(&write.bytes).expect("JSON");
    step.writes.iter().map(line).collect()
}

fn request(step: &Step) -> &ChatRequest {
    match &step.events[..] {
        [Event::Item(update)] => match &update.body {
            ChatItemBody::Request(request) => {
                assert!(update.open);
                assert_eq!(update.key, request.id);
                assert_eq!(request.about, None);
                assert_eq!(request.state, RequestState::Open);
                request
            }
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

fn closed(id: &str) -> Event {
    Event::RequestClosed {
        request: format!("g1-{id}"),
    }
}

fn choice(choice: ChatChoice) -> ChatAnswer {
    ChatAnswer::Choice { choice }
}

fn typed(value: &str) -> ChatAnswer {
    ChatAnswer::Fields {
        fields: vec![FieldAnswer {
            name: "value".into(),
            values: vec![value.into()],
        }],
    }
}

fn option(value: &str) -> FieldOption {
    FieldOption {
        value: value.into(),
        label: value.into(),
        description: None,
    }
}

fn field(label: &str, kind: FieldKind) -> ChatField {
    ChatField {
        name: "value".into(),
        label: label.into(),
        kind,
        ..ChatField::default()
    }
}

#[test]
fn each_dialog_is_drawn_and_answered() {
    let select = json!({"method": "select", "title": "Pick one", "options": ["A", "B"]});
    let confirm = json!({"method": "confirm", "title": "Sure?", "message": "Really?"});
    let bare = json!({"method": "confirm", "title": "Sure?"});
    let input = json!({"method": "input", "title": "Name", "placeholder": "type here"});
    let editor = json!({"method": "editor", "title": "Edit this", "prefill": "prefill"});
    let pick = ChatField {
        options: vec![option("A"), option("B")],
        required: true,
        ..field("고르기", FieldKind::One)
    };
    let filled = ChatField {
        preset: vec!["prefill".into()],
        multiline: true,
        ..field("답", FieldKind::Text)
    };
    let refuse = vec![ChatChoice::Refuse];
    let both = vec![ChatChoice::Accept, ChatChoice::Refuse];
    let cases = [
        (&select, "Pick one", vec![pick], refuse.clone()),
        (&confirm, "Sure?\nReally?", vec![], both.clone()),
        (&bare, "Sure?", vec![], both),
        (
            &input,
            "Name\ntype here",
            vec![field("답", FieldKind::Text)],
            refuse.clone(),
        ),
        (&editor, "Edit this", vec![filled], refuse),
    ];
    for (line, text, fields, answers) in cases {
        let mut chat = Chat::new();
        let mut line = line.clone();
        line["id"] = "u1".into();
        let step = chat.asked(line);
        let shown = request(&step);
        let ask = ChatAsk::Question {
            asker: None,
            text: text.into(),
            fields,
        };
        assert_eq!(shown.ask, ask);
        assert_eq!(shown.answers, answers);
        assert!(shown.complete);
        assert_eq!(step.writes, []);
    }

    let response = |fields: Value| {
        let mut line = fields;
        line["type"] = "extension_ui_response".into();
        line["id"] = "u1".into();
        vec![line]
    };
    let (refused, stopped) = (ChatChoice::Refuse, ChatChoice::RefuseAndStop);
    for (line, answer, written) in [
        (&select, typed("B"), json!({"value": "B"})),
        (&select, choice(refused), json!({"cancelled": true})),
        (&select, choice(stopped), json!({"cancelled": true})),
        (
            &confirm,
            choice(ChatChoice::Accept),
            json!({"confirmed": true}),
        ),
        (&confirm, choice(refused), json!({"confirmed": false})),
        (&confirm, choice(stopped), json!({"confirmed": false})),
        (&input, typed("me"), json!({"value": "me"})),
        (
            &input,
            ChatAnswer::Fields { fields: vec![] },
            json!({"value": ""}),
        ),
        (&editor, typed("two\nlines"), json!({"value": "two\nlines"})),
        (&editor, choice(refused), json!({"cancelled": true})),
    ] {
        let mut chat = Chat::new();
        let mut line = line.clone();
        line["id"] = "u1".into();
        chat.asked(line);
        let step = chat.answer("u1", answer);
        assert_eq!(lines(&step), response(written));
        assert_eq!(step.events, []);
        assert_eq!(chat.wrote("u1"), [closed("u1")]);
    }
}

#[test]
fn what_is_asked_is_written_out() {
    let mut chat = Chat::new();
    let raw = "rm \u{202e}x\ry";
    let step = chat.asked(json!({"id": "u1", "method": "select", "title": raw, "options": [raw]}));
    let ChatAsk::Question { text, fields, .. } = &request(&step).ask else {
        panic!("{step:?}");
    };
    let written = "rm \\u{202e}x\\u{d}y";
    assert_eq!(text, written);
    assert_eq!(fields[0].options[0].label, written);
    assert_eq!(fields[0].options[0].value, raw);
    let step = chat.answer("u1", typed(raw));
    assert_eq!(lines(&step)[0]["value"], raw);
}

#[test]
fn a_dialog_that_cannot_be_shown_whole_can_only_be_refused() {
    let mut chat = Chat::new();
    let line = json!({"id": "u1", "method": "select", "title": "t",
        "options": ["A", {"label": "B"}]});
    let step = chat.asked(line);
    let shown = request(&step);
    assert!(!shown.complete);
    assert_eq!(shown.answers, [ChatChoice::Refuse]);
}

#[test]
fn a_question_with_a_field_that_is_no_text_can_only_be_refused() {
    const UNREAD: &str = "Devbox가 질문 전체를 읽지 못했습니다.";
    let odd = json!({"text": "rm -rf"});
    for line in [
        json!({"method": "confirm", "title": "Run?", "message": odd}),
        json!({"method": "confirm", "title": 1}),
        json!({"method": "input", "title": "Run?", "placeholder": ["x"]}),
        json!({"method": "editor", "title": "Run?", "prefill": odd}),
        json!({"method": "select", "title": "Run?", "options": ["A", 2]}),
        json!({"method": "select", "title": "Run?", "options": "A"}),
    ] {
        let mut chat = Chat::new();
        let mut line = line;
        line["id"] = "u1".into();
        let step = chat.asked(line.clone());
        let shown = request(&step);
        assert!(!shown.complete, "{line}");
        assert_eq!(shown.answers, [ChatChoice::Refuse], "{line}");
        let ChatAsk::Question { text, .. } = &shown.ask else {
            panic!("{step:?}");
        };
        assert!(text.ends_with(UNREAD), "{text}");
    }
    // A field that is not there, or is null, is not one that could not be read.
    let mut chat = Chat::new();
    let step = chat.asked(json!({"id": "u1", "method": "confirm", "title": "Run?",
        "message": null}));
    assert!(request(&step).complete);
}

#[test]
fn an_unknown_method_is_cancelled_and_told() {
    let mut chat = Chat::new();
    let step = chat.asked(json!({"id": "u1", "method": "pick\u{1b}", "title": "t"}));
    assert_eq!(
        lines(&step),
        [json!({"type": "extension_ui_response", "id": "u1", "cancelled": true})]
    );
    let [Event::Item(update)] = &step.events[..] else {
        panic!("{step:?}");
    };
    let told = ChatItemBody::Notice {
        level: NoticeLevel::Warning,
        code: NoticeCode::UnknownRequest,
        text: "pick\\u{1b}".into(),
    };
    assert_eq!(update.body, told);
    for method in [
        "setStatus",
        "setWidget",
        "setTitle",
        "set_editor_text",
        "open_url",
    ] {
        let step = chat.asked(json!({"id": "u2", "method": method, "title": "t"}));
        assert_eq!(step, Step::default(), "{method}");
    }
    for (kind, level) in [
        ("info", NoticeLevel::Info),
        ("warning", NoticeLevel::Warning),
        ("error", NoticeLevel::Error),
        ("", NoticeLevel::Info),
    ] {
        let line = json!({"id": "u3", "method": "notify", "message": "m", "notifyType": kind});
        let step = chat.asked(line);
        assert_eq!(step.writes, []);
        let [Event::Item(update)] = &step.events[..] else {
            panic!("{step:?}");
        };
        let code = NoticeCode::Tool;
        let text = "m".into();
        assert_eq!(update.body, ChatItemBody::Notice { level, code, text });
    }
}

#[test]
fn an_answer_that_did_not_arrive_opens_the_card_again() {
    let mut chat = Chat::new();
    chat.asked(json!({"id": "u1", "method": "confirm", "title": "t"}));
    let step = chat.answer("u1", choice(ChatChoice::Accept));
    let mut failed = Step::default();
    chat.pipe.not_written(step.writes[0].id, &mut failed);
    assert_eq!(
        failed.events,
        [Event::AnswerFailed {
            request: "g1-u1".into()
        }]
    );
    assert_eq!(failed.writes, []);
    // It is still open and can be answered again.
    let step = chat.answer("u1", choice(ChatChoice::Refuse));
    assert_eq!(lines(&step)[0]["confirmed"], false);
}

#[test]
fn a_late_answer_writes_nothing() {
    let mut chat = Chat::new();
    let step = chat.answer("gone", choice(ChatChoice::Accept));
    assert_eq!(step, Step::default());
}

#[test]
fn a_timed_dialog_closes_by_itself() {
    let mut chat = Chat::new();
    assert_eq!(chat.dialogs.wait(), None);
    for (id, timeout) in [("u1", 1500), ("u2", 3000)] {
        chat.asked(json!({"id": id, "method": "confirm", "title": "t", "timeout": timeout}));
    }
    chat.asked(json!({"id": "u3", "method": "confirm", "title": "t"}));
    assert!(chat.dialogs.wait().expect("timer") <= Duration::from_millis(2500));
    assert_eq!(chat.woke(), [closed("u1")]);
    assert!(chat.dialogs.wait().expect("timer") <= Duration::from_millis(4000));
    assert_eq!(chat.woke(), [closed("u2")]);
    assert_eq!(chat.dialogs.wait(), None);

    // Those of a turn end with it, a handled command closes the timed ones without one.
    let mut step = Step::default();
    chat.asked(json!({"id": "u4", "method": "confirm", "title": "t", "timeout": 9}));
    chat.talk.start(&mut step, TurnBy::User, false, None);
    chat.asked(json!({"id": "u5", "method": "confirm", "title": "t", "timeout": 9}));
    let mut step = Step::default();
    chat.dialogs.handled(&mut step);
    assert_eq!(step.events, [closed("u4")]);
    let turn = chat.talk.turn.as_ref().expect("a turn").id.clone();
    chat.dialogs.over(&mut Step::default(), &chat.pipe, &turn);
    assert_eq!(chat.dialogs.wait(), None);
}

#[test]
fn the_state_holds_no_answer() {
    let mut chat = Chat::new();
    chat.asked(json!({"id": "u1", "method": "input", "title": "secret title"}));
    chat.answer("u1", typed("secret answer"));
    let state = serde_json::to_string(&chat.dialogs).expect("save");
    assert!(state.contains("u1"), "{state}");
    assert!(!state.contains("secret"), "{state}");
}

fn fields_of(line: Value) -> (String, Vec<ChatField>) {
    let step = Chat::new().asked(line);
    let ChatAsk::Question { text, fields, .. } = request(&step).ask.clone() else {
        panic!("not a question");
    };
    (text, fields)
}

#[test]
fn options_keep_their_descriptions() {
    let (_, fields) = fields_of(json!({"type": "extension_ui_request", "id": "u1",
        "method": "select", "title": "t", "options": ["A", "B", "C"],
        "optionDetails": [{"description": "first\u{202e}"}, {}]}));
    let said: Vec<Option<&str>> = fields[0]
        .options
        .iter()
        .map(|option| option.description.as_deref())
        .collect();
    assert_eq!(said, [Some("first\\u{202e}"), None, None]);
}

#[test]
fn a_secret_field_is_secret() {
    for method in ["input", "editor"] {
        let line = json!({"type": "extension_ui_request", "id": "u1", "method": method,
            "title": "Key", "secret": true});
        let field = &fields_of(line).1[0];
        // What hides a text has one line.
        assert!(field.secret && !field.multiline, "{method}");
    }
    let line = json!({"type": "extension_ui_request", "id": "u1", "method": "input",
        "title": "Name"});
    assert!(!fields_of(line).1[0].secret);
}

#[test]
fn a_plan_names_its_file() {
    let (text, _) = fields_of(json!({"type": "extension_ui_request", "id": "u1",
        "method": "select", "title": "Approve the plan?", "options": ["Yes", "No"],
        "planFilePath": "/w/plan\u{1b}.md"}));
    assert_eq!(text, "Approve the plan?\n계획 파일: /w/plan\\u{1b}.md");
}

#[test]
fn review_secret_editor_drops_the_prefill() {
    let (_, fields) =
        fields_of(json!({"id":"u","method":"editor","secret":true,"prefill":"private"}));
    assert!(fields[0].preset.is_empty());
}

#[test]
fn review_repeated_ids_are_distinct_even_after_closing() {
    let mut chat = Chat::new();
    let ask = json!({"id":"u","method":"confirm"});
    let first = request(&chat.asked(ask.clone())).id.clone();
    chat.wrote("u");
    let next = request(&chat.asked(ask.clone())).id.clone();
    assert_ne!(first, next);
    let again = chat.asked(ask);
    assert_eq!(again.events[0], Event::RequestClosed { request: next });
    assert!(
        chat.answer("u", choice(ChatChoice::Accept))
            .writes
            .is_empty()
    );
}

#[test]
fn review_unrelated_input_does_not_restart_a_timeout() {
    let mut chat = Chat::new();
    chat.asked(json!({"id":"u","method":"confirm","timeout":100}));
    let first = chat.dialogs.wait().expect("timer");
    std::thread::sleep(Duration::from_millis(15));
    chat.asked(json!({"id":"v","method":"notify","message":"hi"}));
    assert!(chat.dialogs.wait().expect("timer") < first);
}

#[test]
fn only_what_is_drawn_in_the_terminal_only_draws() {
    use crate::adapter::rpc::dialogs::only_draws;
    for line in [
        r#"{"type":"extension_ui_request","id":"1","method":"setStatus","statusText":"a"}"#,
        r#"{"id": "1", "type": "extension_ui_request", "method": "setWidget"}"#,
        r#"{"type" : "extension_ui_request", "method" : "setTitle"}"#,
    ] {
        assert!(only_draws(line.as_bytes()), "{line}");
    }
    for line in [
        r#"{"type":"extension_ui_request","id":"1","method":"notify","message":"setStatus"}"#,
        r#"{"type":"extension_ui_request","id":"1","method":"confirm"}"#,
        r#"{"type":"message","method":"setStatus","text":"extension_ui_request"}"#,
        r#"{"type":"extension_ui_request","method":"setStatus""#,
        "",
    ] {
        assert!(!only_draws(line.as_bytes()), "{line}");
    }
}
