//! The recorded runs as a whole, and what is kept between two steps.

use super::{Drive, FRESH, open, state};
use crate::adapter::pi::Pi;
use crate::adapter::pi::turn_tests::{begun, chat, fed};
use crate::adapter::rpc::replay::{Play, replay, runs};
use crate::adapter::*;
use crate::model::SettingKey;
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
    let all = runs(Family::Pi);
    assert!(all.len() > 40, "{}", all.len());
    for (name, from) in all {
        let play = |reload, noise: &[Vec<u8>]| {
            let play = Play {
                from,
                reload,
                noise,
                ..Play::default()
            };
            replay(Family::Pi, &name, &play)
        };
        let plain = play(false, &[]);
        for other in [play(true, &[]), play(false, &noise)] {
            assert_eq!(other.events, plain.events, "{name}@{from}");
            assert_eq!(other.writes, plain.writes, "{name}@{from}");
            assert_eq!(other.args, plain.args, "{name}@{from}");
            assert_eq!(other.saved, plain.saved, "{name}@{from}");
            assert!(other.items().eq(plain.items()), "{name}@{from}");
        }
        assert!(
            plain
                .all()
                .any(|event| matches!(event, Event::Opened { .. } | Event::OpenFailed(_)))
        );
    }
}

#[test]
fn a_saved_state_without_a_later_field_still_loads() {
    let before = Drive::new(open());
    let mut after = Drive::new(open());
    after.told(state(FRESH, "/w/s.jsonl", 0));
    let mut waiting = Drive::new(open());
    waiting.told(state(FRESH, "/w/s.jsonl", 0));
    waiting.step(Input::Do(Command::Set {
        key: SettingKey::Model,
        value: Some("mock/mock-b".into()),
    }));
    // A turn with an answer that streams, a command that runs and a failed answer before.
    let mut talking = chat();
    begun(&mut talking, "i1", "go");
    for line in [
        json!({"type": "message_end", "message": {"role": "assistant", "stopReason": "error"}}),
        json!({"type": "auto_retry_start", "errorMessage": "x"}),
        json!({"type": "message_update",
            "assistantMessageEvent": {"type": "text_delta", "contentIndex": 0, "delta": "a"}}),
        json!({"type": "tool_execution_start", "toolCallId": "c1", "toolName": "bash",
            "args": {"command": "ls"}}),
        json!({"type": "compaction_start"}),
        json!({"type": "queue_update", "steering": ["look here"], "followUp": []}),
    ] {
        fed(&mut talking, line);
    }
    talking.step(Input::Do(Command::Steer {
        id: "s1".into(),
        turn: String::new(),
        content: ChatContent::Text {
            text: "look here".into(),
        },
    }));
    fed(
        &mut talking,
        json!({"type": "queue_update", "steering": ["look here", "look here"], "followUp": []}),
    );
    for drive in [before, after, waiting, talking] {
        let saved = drive.adapter.save();
        let fields: serde_json::Map<String, Value> =
            serde_json::from_str(&saved.state).expect("an object");
        for name in fields.keys() {
            let mut without = fields.clone();
            without.remove(name);
            let state = Value::Object(without).to_string();
            let loaded = Pi.load(&Saved {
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
    assert!(Pi.load(&saved).is_some());
    let other = Saved {
        version: 2,
        ..saved
    };
    assert!(Pi.load(&other).is_none());
}
