//! The recorded runs as a whole, and what is kept between two steps.

use super::{Drive, FRESH, open, state, written};
use crate::adapter::omp::Omp;
use crate::adapter::omp::turn_tests::read::{fed, instruct, response};
use crate::adapter::rpc::replay::{Play, replay, runs};
use crate::adapter::*;
use crate::model::{ChatAnswer, ChatChoice, SettingKey};
use serde_json::{Value, json};

#[test]
fn every_recorded_run_keeps_the_contract() {
    let noise: Vec<Vec<u8>> = [
        r#"{"type":"something_new"}"#,
        r#"{"type":"agent_st"#,
        "null",
        "[]",
        r#"{"type":"response","id":"d99","command":"get_state","success":true}"#,
    ]
    .map(|line| line.as_bytes().to_vec())
    .into();
    let all = runs(Family::Omp);
    assert!(all.len() > 60, "{}", all.len());
    for (name, from) in all {
        let play = |reload, noise: &[Vec<u8>]| {
            let play = Play {
                from,
                reload,
                noise,
                ..Play::default()
            };
            replay(Family::Omp, &name, &play)
        };
        let plain = play(false, &[]);
        for other in [play(true, &[]), play(false, &noise)] {
            assert_eq!(other.events, plain.events, "{name}@{from}");
            assert_eq!(other.writes, plain.writes, "{name}@{from}");
            assert_eq!(other.args, plain.args, "{name}@{from}");
            assert_eq!(other.saved, plain.saved, "{name}@{from}");
        }
        assert!(
            plain
                .all()
                .any(|event| matches!(event, Event::Opened { .. } | Event::OpenFailed(_))),
            "{name}@{from}"
        );
    }
}

#[test]
fn a_saved_state_without_a_later_field_still_loads() {
    let before = Drive::new(open());
    let mut after = Drive::ready(open());
    after.told(state(FRESH));
    after.step(Input::Do(Command::Set {
        key: SettingKey::Model,
        value: Some("mock/mock-b".into()),
    }));
    let mut failing = Drive::new(open());
    failing.line(
        Stream::Out,
        json!({"type": "notice", "level": "error", "message": "x"}),
    );
    let mut taken = Drive::ready(open());
    taken.told(state(FRESH));
    let sent = instruct(&mut taken, "i1", "go");
    fed(&mut taken, response(&sent));
    let mut steered = Drive::ready(open());
    steered.told(state(FRESH));
    steered.step(Input::Do(Command::Steer {
        id: "s1".into(),
        turn: String::new(),
        content: ChatContent::Text {
            text: "look".into(),
        },
    }));
    fed(
        &mut steered,
        json!({"type": "queue_update", "steering": ["look"]}),
    );
    let mut working = Drive::ready(open());
    working.told(state(FRESH));
    for line in [
        json!({"type": "tool_execution_start", "toolCallId": "c", "toolName": "bash",
            "args": {"command": "sleep 9"}}),
        json!({"type": "tool_execution_end", "toolCallId": "c", "toolName": "bash",
            "result": {"details": {"async": {"state": "running", "jobId": "sleep-1"}}}}),
    ] {
        fed(&mut working, line);
    }
    let asking = || {
        let mut drive = Drive::ready(open());
        drive.told(state(FRESH));
        for line in [
            json!({"type": "tool_execution_start", "toolCallId": "c", "toolName": "bash",
                "args": {"command": "ls"}}),
            json!({"type": "extension_ui_request", "id": "u", "method": "select",
                "title": "Allow tool: bash", "options": ["Approve", "Deny"], "approval": true,
                "toolCallId": "c"}),
        ] {
            fed(&mut drive, line);
        }
        drive
    };
    let mut denied = asking();
    denied.step(Input::Do(Command::Answer {
        request: "g1-u".into(),
        answer: ChatAnswer::Choice {
            choice: ChatChoice::Refuse,
        },
    }));
    let mut form_open = Drive::ready(open());
    form_open.told(state(FRESH));
    for line in [
        json!({"type": "message_end", "message": {"role": "assistant",
            "content": [{"type": "toolCall", "id": "c", "name": "ask"}]}}),
        json!({"type": "extension_ui_request", "id": "u", "method": "form",
            "html": "<input name=a>"}),
    ] {
        fed(&mut form_open, line);
    }
    // A turn whose stop is on its way.
    let mut stopping = Drive::ready(open());
    stopping.told(state(FRESH));
    fed(&mut stopping, json!({"type": "agent_start"}));
    stopping.step(Input::Do(Command::Interrupt {
        turn: "g1-t1".into(),
    }));
    assert!(stopping.adapter.save().state.contains(r#""stopping":true"#));
    for drive in [
        stopping,
        before,
        after,
        failing,
        taken,
        steered,
        working,
        asking(),
        denied,
        form_open,
    ] {
        let saved = drive.adapter.save();
        let fields: serde_json::Map<String, Value> =
            serde_json::from_str(&saved.state).expect("an object");
        for name in fields.keys() {
            let mut without = fields.clone();
            without.remove(name);
            let state = Value::Object(without).to_string();
            let loaded = Omp.load(&Saved {
                state,
                ..saved.clone()
            });
            assert_eq!(loaded.is_some(), name != "open", "{name}");
        }
    }
}

#[test]
fn another_version_is_not_loaded() {
    let saved = Drive::new(open()).adapter.save();
    assert_eq!(saved.version, 1);
    assert!(Omp.load(&saved).is_some());
    let other = Saved {
        version: 2,
        ..saved
    };
    assert!(Omp.load(&other).is_none());
}

#[test]
fn a_change_that_was_not_written_is_refused_once() {
    let mut drive = Drive::ready(open());
    drive.told(state(FRESH));
    let set = drive.step(Input::Do(Command::Set {
        key: SettingKey::Effort,
        value: Some("low".into()),
    }));
    assert_eq!(written(&set)[0]["type"], "set_thinking_level");
    let step = drive.step(Input::NotWritten(set.writes[0].id));
    assert!(matches!(
        step.events.as_slice(),
        [Event::SettingRefused {
            key: SettingKey::Effort,
            ..
        }]
    ));
    // Nothing waits any more, so what omp says now is only reported.
    let asked = drive.line(Stream::Out, json!({"type": "model_changed"}));
    assert_eq!(written(&asked)[0]["type"], "get_state");
}
