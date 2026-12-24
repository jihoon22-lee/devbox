//! Lines that are not part of the opening, and the saved state.

use super::*;
use crate::model::{ChatItemBody, NoticeCode, NoticeLevel};

fn refusal(id: Value) -> Value {
    let error = json!({"code": -32601, "message": "Not supported"});
    json!({"jsonrpc": "2.0", "id": id, "error": error})
}

#[test]
fn a_request_nobody_knows_is_refused_and_told() {
    let notice = |number: u64, method: &str| {
        Event::Item(ItemUpdate {
            key: format!("g1-x{number}"),
            turn: None,
            open: false,
            body: ChatItemBody::Notice {
                level: NoticeLevel::Info,
                code: NoticeCode::UnknownRequest,
                text: method.into(),
            },
        })
    };
    let mut talk = Talk::start(&OpenCode, opening());
    // Its ids are its own: this one equals that of our `initialize`.
    let step = talk.line(&json!({"id": 1, "method": "fs/read", "params": {}}));
    assert_eq!(step.events, [notice(1, "fs/read")]);
    assert_eq!(talk.written.last(), Some(&refusal(json!(1))));
    talk.reply_to_opening();
    let step = talk.line(&json!({"id": "jetski:2", "method": "a\u{1b}[8mb"}));
    assert_eq!(step.events, [notice(2, "ab")]);
    assert_eq!(talk.written.last(), Some(&refusal(json!("jetski:2"))));
    // The id goes back as it was written.
    let step = talk.raw(br#"{"id":1.50,"method":"x"}"#);
    let sent = String::from_utf8_lossy(&step.writes[0].bytes).into_owned();
    assert!(sent.contains(r#""id":1.50"#), "{sent}");
    // What is too long to send back gets nothing.
    let long = "a".repeat(257);
    assert_eq!(
        talk.line(&json!({"id": long, "method": "x"})),
        Step::default()
    );
    let fits = "a".repeat(256);
    assert_ne!(
        talk.line(&json!({"id": fits, "method": "x"})),
        Step::default()
    );
}

impl Talk {
    /// Answers `initialize` and `session/new`, whatever was refused in between.
    fn reply_to_opening(&mut self) {
        self.line(&json!({"id": 1, "result": initialized(json!("9.0.0"))}));
        self.line(&json!({"id": 2, "result": {"sessionId": "n1"}}));
        assert!(self.events.contains(&opened("n1", "9.0.0")));
    }
}

#[test]
fn odd_lines_change_nothing() {
    let mut talk = Talk::start(&OpenCode, opening());
    talk.reply_to_opening();
    let before = talk.session.save().state;
    // A line that cannot be read may have changed the settings, which are not vouched for then.
    let kept = |talk: &Talk| {
        let state = talk.session.save().state;
        state.replace(r#""doubted":true"#, r#""doubted":false"#)
    };
    for line in [
        "null",
        "[]",
        "{}",
        "[1,2]",
        "text",
        r#"{"id":1,"result":{"session"#,
        r#"{"id":99}"#,
        r#"{"id":99,"result":{}}"#,
        r#"{"id":"1","result":{}}"#,
        r#"{"id":2,"result":{"sessionId":"n2"}}"#,
        r#"{"method":5}"#,
        r#"{"method":5,"id":1}"#,
        r#"{"method":"x","id":null}"#,
        r#"{"method":"x","id":true}"#,
        r#"{"method":"x","id":{}}"#,
        r#"{"method":"session/update","params":{"sessionId":"other"}}"#,
    ] {
        assert_eq!(talk.raw(line.as_bytes()), Step::default(), "{line}");
        assert_eq!(kept(&talk), before, "{line}");
    }
    let late = Input::Line {
        stream: Stream::Err,
        bytes: b"noise",
    };
    assert_eq!(talk.feed(late), Step::default());
    assert_eq!(kept(&talk), before);
}

#[test]
fn nothing_is_read_after_the_opening_failed() {
    let mut talk = Talk::start(&OpenCode, opening());
    talk.error(-32603, "no");
    let before = talk.session.save();
    let request = json!({"id": 1, "method": "fs/read"});
    assert_eq!(talk.line(&request), Step::default());
    assert_eq!(talk.session.save(), before);
    let ended = Input::Ended {
        code: Some(1),
        signal: None,
    };
    assert_eq!(talk.feed(ended), Step::default());
}

#[test]
fn a_saved_state_without_a_field_still_loads() {
    let mut talk = Talk::start(&OpenCode, opening());
    talk.reply(initialized(json!("9.0.0")));
    let saved = talk.session.save();
    assert_eq!(saved.version, 1);
    let state: Value = serde_json::from_str(&saved.state).expect("JSON");
    let fields = state.as_object().expect("an object");
    for name in fields.keys() {
        let mut less = fields.clone();
        less.remove(name);
        let less = Saved {
            version: 1,
            state: Value::Object(less).to_string(),
        };
        let loaded = Session::load(&OpenCode, &less);
        assert_eq!(loaded.is_some(), name != "open", "{name}");
    }
    let later = Saved {
        version: 2,
        ..saved
    };
    assert!(Session::load(&OpenCode, &later).is_none());
}
