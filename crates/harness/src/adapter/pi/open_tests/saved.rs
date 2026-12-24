//! The recorded runs as a whole, and what is kept between two steps.

use super::{Drive, FRESH, open, state};
use crate::adapter::pi::Pi;
use crate::adapter::rpc::replay::{Play, replay, runs};
use crate::adapter::*;
use crate::model::SettingKey;
use serde_json::Value;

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
    for drive in [before, after, waiting] {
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
