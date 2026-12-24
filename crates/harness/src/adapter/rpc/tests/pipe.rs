use crate::adapter::rpc::pipe::{After, Pipe, Why, number};
use crate::adapter::{Event, Step, WriteKind};
use crate::model::SettingKey;
use serde_json::json;

fn line(step: &Step) -> &str {
    std::str::from_utf8(&step.writes[0].bytes).expect("UTF-8")
}

#[test]
fn commands_are_numbered_and_answered_once() {
    let mut pipe = Pipe::default();
    let mut step = Step::default();
    let fields = json!({"message": "한\n글"});
    let why = Why::Prompt {
        instruction: "i".into(),
        command: None,
    };
    assert_eq!(pipe.ask(&mut step, why.clone(), "prompt", fields), 1);
    assert_eq!(
        line(&step),
        "{\"id\":\"d1\",\"message\":\"한\\n글\",\"type\":\"prompt\"}\n"
    );
    assert_eq!(
        pipe.ask(&mut step, Why::Stats, "get_session_stats", json!({})),
        2
    );

    for id in ["d9", "1", "x2", "d02", "d+2", "D2", ""] {
        assert_eq!(pipe.answered(id), None, "{id}");
    }
    assert_eq!(pipe.answered("d1"), Some((1, why)));
    assert_eq!(pipe.answered("d1"), None);

    let saved = serde_json::to_string(&pipe).expect("save");
    let mut pipe: Pipe = serde_json::from_str(&saved).expect("load");
    assert_eq!(pipe.answered("d2"), Some((2, Why::Stats)));
}

#[test]
fn a_reply_names_the_request_of_the_tool_and_waits_for_nothing() {
    let mut pipe = Pipe::default();
    let mut step = Step::default();
    pipe.reply(&mut step, Some("r"), "u-1", json!({"value": "Yes"}));
    assert_eq!(
        line(&step),
        "{\"id\":\"u-1\",\"type\":\"extension_ui_response\",\"value\":\"Yes\"}\n"
    );
    assert!(!pipe.waits(|_| true));
    let kind = pipe.wrote(step.writes[0].id);
    assert_eq!(kind, Some(WriteKind::Answer("r".into())));

    // One the adapter gave itself is written again.
    let mut step = Step::default();
    pipe.reply(&mut step, None, "u-2", json!({"cancelled": true}));
    let mut again = Step::default();
    pipe.not_written(step.writes[0].id, &mut again);
    assert_eq!(line(&again), line(&step));
}

#[test]
fn a_line_that_did_not_arrive_ends_by_its_kind() {
    let text = String::new;
    let instruction = || "i".to_owned();
    let returned = || {
        vec![Event::Returned {
            instruction: "i".into(),
        }]
    };
    let refused = |key| {
        vec![Event::SettingRefused {
            key,
            message: String::new(),
        }]
    };
    for (why, events) in [
        (
            Why::Prompt {
                instruction: instruction(),
                command: None,
            },
            returned(),
        ),
        (
            Why::Steer {
                instruction: instruction(),
                command: None,
            },
            returned(),
        ),
        (Why::Model { back: false }, refused(SettingKey::Model)),
        (Why::Effort { back: false }, refused(SettingKey::Effort)),
        (
            Why::Stop { turn: "t".into() },
            vec![Event::InterruptFailed { turn: "t".into() }],
        ),
        (Why::Compact, vec![Event::CompactFailed { message: text() }]),
        (Why::EndWork { work: "w".into() }, vec![]),
    ] {
        let mut pipe = Pipe::default();
        let mut step = Step::default();
        pipe.ask(&mut step, why.clone(), "x", json!({}));
        let mut after = Step::default();
        pipe.not_written(step.writes[0].id, &mut after);
        assert_eq!((after.events, after.writes), (events, vec![]), "{why:?}");
        assert!(!pipe.waits(|_| true), "{why:?}");
        assert_eq!(pipe.answered("d1"), None, "{why:?}");
    }

    let mut pipe = Pipe::default();
    let mut step = Step::default();
    pipe.reply(&mut step, Some("r"), "u", json!({}));
    let mut after = Step::default();
    pipe.not_written(step.writes[0].id, &mut after);
    let failed = vec![Event::AnswerFailed {
        request: "r".into(),
    }];
    assert_eq!(after.events, failed);

    for why in [
        Why::State { after: After::Set },
        Why::Model { back: true },
        Why::Queue,
    ] {
        let mut pipe = Pipe::default();
        let mut step = Step::default();
        pipe.ask(&mut step, why.clone(), "x", json!({}));
        let mut again = Step::default();
        pipe.not_written(step.writes[0].id, &mut again);
        assert_eq!(line(&again), line(&step));
        assert!(again.events.is_empty());
        assert!(pipe.waits(|waiting| *waiting == why));
        // The second try is the last one: no answer can come.
        let mut last = Step::default();
        pipe.not_written(again.writes[0].id, &mut last);
        assert_eq!(last, Step::default());
        assert!(!pipe.waits(|_| true), "{why:?}");
    }
}

#[test]
fn an_answered_state_ends_the_wait_for_the_earlier_ones() {
    let state = || Why::State {
        after: After::Change,
    };
    let mut pipe = Pipe::default();
    let mut step = Step::default();
    for why in [state(), Why::Stats, state(), state()] {
        pipe.ask(&mut step, why, "x", json!({}));
    }
    // Answers come in order, so the first one is lost.
    assert!(pipe.answered("d3").is_some());
    assert_eq!(pipe.answered("d1"), None);
    assert!(pipe.answered("d2").is_some());
    assert!(pipe.answered("d4").is_some());
}

#[test]
fn a_broken_answer_is_not_waited_for() {
    let lost = || Why::State { after: After::Lost };
    let mut pipe = Pipe::default();
    let mut step = Step::default();
    for why in [Why::Stats, lost(), lost()] {
        pipe.ask(&mut step, why, "x", json!({}));
    }
    assert!(pipe.asks_enough());
    for line in [
        // Not the whole number, not a waiting question, and a text about one.
        r#"x{"id":"d21","type":"response"}"#,
        r#"x{"id":"d1","type":"response"}"#,
        r#"x{"text":"\"id\":\"d2\""}"#,
        r#"x{"id":"d2"#,
    ] {
        pipe.broken(line.as_bytes());
        assert!(pipe.asks_enough(), "{line}");
    }
    pipe.broken(br#"x{"id":"d2","type":"response"}"#);
    assert!(!pipe.asks_enough());
    assert_eq!(pipe.answered("d2"), None);
    assert!(pipe.answered("d1").is_some());
    assert!(pipe.answered("d3").is_some());

    // Nothing asks again while the tool opens.
    let after = After::Open;
    pipe.ask(&mut step, Why::State { after }, "x", json!({}));
    pipe.broken(br#"x{"id":"d4","type":"response"}"#);
    assert!(pipe.answered("d4").is_some());
}

#[test]
fn the_oldest_command_of_a_kind_is_found() {
    let mut pipe = Pipe::default();
    let mut step = Step::default();
    let prompt = |instruction: &str| Why::Prompt {
        instruction: instruction.into(),
        command: None,
    };
    pipe.ask(&mut step, Why::Stats, "get_session_stats", json!({}));
    pipe.ask(&mut step, prompt("first"), "prompt", json!({}));
    pipe.ask(&mut step, prompt("second"), "prompt", json!({}));
    let is_prompt = |why: &Why| matches!(why, Why::Prompt { .. });
    assert_eq!(pipe.oldest(is_prompt), Some((2, &prompt("first"))));
    pipe.answered("d2");
    assert_eq!(pipe.oldest(is_prompt), Some((3, &prompt("second"))));
    assert_eq!(pipe.oldest(|why| *why == Why::Compact), None);
}

#[test]
fn only_our_own_numbers_are_read() {
    assert_eq!(number("d3"), Some(3));
    for id in ["d03", "d+3", "D3", "3", "?", ""] {
        assert_eq!(number(id), None, "{id}");
    }
}
