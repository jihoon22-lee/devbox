//! The recorded runs as a whole, and what is kept between two steps.

use super::{Drive, FRESH, STORED, failed, open, state, stored};
use crate::adapter::pi::Pi;
use crate::adapter::pi::turn_tests::{begun, chat, fed, response};
use crate::adapter::rpc::Record;
use crate::adapter::rpc::replay::{Play, replay, runs};
use crate::adapter::*;
use crate::model::{ReportedSettings, SettingKey};
use serde_json::{Value, json};

#[test]
fn every_recorded_run_keeps_the_contract() {
    let noise: Vec<Vec<u8>> = [
        r#"{"type":"something_new"}"#,
        "",
        " \t",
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
    after.told(state(FRESH, "/sessions/s.jsonl", 0));
    let mut waiting = Drive::new(open());
    waiting.told(state(FRESH, "/sessions/s.jsonl", 0));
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
        json!({"type": "extension_ui_request", "id": "u1", "method": "confirm", "title": "t",
            "timeout": 5}),
    ] {
        fed(&mut talking, line);
    }
    talking.step(Input::Do(Command::Steer {
        id: "s1".into(),
        turn: String::new(),
        content: ChatContent::Text {
            text: "look here".into(),
            images: vec![],
        },
    }));
    fed(
        &mut talking,
        json!({"type": "queue_update", "steering": ["look here", "look here"], "followUp": []}),
    );
    // Left for another conversation.
    let mut left = chat();
    let lost = left.step(Input::Lost);
    let mut answer = state("c1111111-2222-4333-8444-555555555555", "/w/o.jsonl", 0);
    answer = response(&lost, answer);
    fed(&mut left, answer);
    for drive in [before, after, waiting, talking, left] {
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

/// Pi writes its file with the first message, so a conversation of commands alone has none.
#[test]
fn an_empty_conversation_that_never_had_a_token_goes_on_anew() {
    for tokens in [None, Some(TokenCount::default())] {
        let mut given = open();
        stored(&mut given, "/sessions/s.jsonl", "/w", true);
        given.tokens = tokens;
        let step = Drive::new(given).told(state(FRESH, "/sessions/new.jsonl", 0));
        let record = Record {
            id: FRESH.into(),
            file: "/sessions/new.jsonl".into(),
            folder: "/w".into(),
        };
        let expected = Event::Opened {
            conversation: serde_json::to_string(&record).expect("a record"),
            version: None,
            replaced: true,
        };
        assert_eq!(step.events.first(), Some(&expected));
    }
    let mut given = open();
    stored(&mut given, "/sessions/s.jsonl", "/w", true);
    given.tokens = Some(TokenCount {
        input: 1,
        ..TokenCount::default()
    });
    let step = Drive::new(given).told(state(STORED, "/sessions/s.jsonl", 0));
    assert_eq!(*failed(&step), OpenFailure::Gone);
}

#[test]
fn a_change_that_was_not_written_is_refused_once() {
    let mut drive = Drive::new(open());
    drive.told(state(FRESH, "/sessions/s.jsonl", 0));
    let set = drive.step(Input::Do(Command::Set {
        key: SettingKey::Model,
        value: Some("mock/mock-b".into()),
    }));
    let step = drive.step(Input::NotWritten(set.writes[0].id));
    assert!(matches!(
        step.events.as_slice(),
        [Event::SettingRefused {
            key: SettingKey::Model,
            ..
        }]
    ));

    // Nothing waits any more: what Pi holds is reported as it is.
    let asked = drive.line(Stream::Out, json!({"type": "thinking_level_changed"}));
    let line: Value = serde_json::from_slice(&asked.writes[0].bytes).expect("JSON");
    let mut data = state(FRESH, "/sessions/s.jsonl", 0);
    data["model"]["id"] = "mock-c".into();
    let answer = json!({"type": "response", "id": line["id"], "command": "get_state",
        "success": true, "data": data});
    let step = drive.line(Stream::Out, answer);
    let now = ReportedSettings {
        model: Some("mock/mock-c".into()),
        effort: Some("medium".into()),
        permission: None,
    };
    assert_eq!(step.events, [Event::Reported(now)]);
}

#[test]
fn review_a_redirected_session_is_not_given_back_to_pi() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let mut given = open();
    given.trust = FolderSettings::Without;
    given.folder = tmp.path().join("work");
    std::fs::create_dir(&given.folder).expect("work folder");
    let link = tmp.path().join("link");
    std::os::unix::fs::symlink(&given.folder, &link).expect("redirect");
    let file = link.join("secret.jsonl");
    let file = file.to_str().expect("UTF-8");
    let step = Drive::new(given.clone()).told(state(FRESH, file, 0));
    assert!(matches!(failed(&step), OpenFailure::Tool { .. }));
    let folder = given.folder.clone();
    stored(&mut given, file, folder.to_str().expect("UTF-8"), true);
    assert!(crate::adapter::pi::refused_resume(&given).is_some());
    assert!(!Pi.arguments(&given).iter().any(|arg| arg == file));
}

#[test]
fn look_default_storage_in_the_real_home_allows_start_and_resume() {
    let temp = tempfile::tempdir().expect("home");
    let home = temp.path().canonicalize().expect("real");
    let sessions = project_sessions(&home);
    std::fs::create_dir_all(&sessions).expect("sessions");
    let path = sessions.join(format!("2026-12-23T19-35-49-674Z_{STORED}.jsonl"));
    let file = path.to_str().expect("UTF-8");
    let place = Place {
        folder: &home,
        home: &home,
        command: "pi",
        var: &|_| None,
    };
    let mut given = open();
    given.folder = home.clone();
    Pi.recall(&mut given, &place).expect("recall");
    given.fresh = STORED.into();
    let first = Drive::new(given.clone()).told(state(STORED, file, 0));
    assert!(
        matches!(first.events.first(), Some(Event::Opened { .. })),
        "{first:?}"
    );
    std::fs::write(&path, "").expect("stored");
    stored(&mut given, file, home.to_str().expect("UTF-8"), true);
    Pi.recall(&mut given, &place).expect("recall");
    assert!(crate::adapter::pi::refused_resume(&given).is_none());
    assert!(Pi.arguments(&given).iter().any(|arg| arg == file));
    let again = Drive::new(given.clone()).told(state(STORED, file, 1));
    assert!(matches!(again.events.first(), Some(Event::Opened { .. })));
    let linked = sessions.join(format!("2026-12-23T19-35-49-675Z_{STORED}.jsonl"));
    std::os::unix::fs::symlink(&path, &linked).expect("own link");
    let redirected =
        Drive::new(given.clone()).told(state(STORED, linked.to_str().expect("path"), 1));
    assert!(matches!(failed(&redirected), OpenFailure::Tool { .. }));
    let moved = Place {
        command: "PI_CODING_AGENT_DIR=.pi/agent pi",
        ..place
    };
    Pi.recall(&mut given, &moved).expect("recall");
    assert!(crate::adapter::pi::refused_resume(&given).is_some());
}

fn project_sessions(home: &std::path::Path) -> std::path::PathBuf {
    let work = home
        .to_str()
        .expect("path")
        .trim_start_matches('/')
        .replace('/', "-");
    home.join(".pi/agent/sessions").join(format!("--{work}--"))
}

#[test]
fn round3_selected_storage_in_home_is_refused_at_start_and_resume() {
    let temp = tempfile::tempdir().expect("home");
    let home = temp.path().canonicalize().expect("real");
    let project = project_sessions(&home);
    let shared = home.join(".pi/agent/sessions/shared");
    std::fs::create_dir_all(&shared).expect("shared");
    std::fs::create_dir_all(&project).expect("project");
    let name = format!("2026-12-23T19-35-49-674Z_{STORED}.jsonl");
    let normal = project.join(&name);
    let chosen = shared.join(&name);
    for (file, variable, setting) in [
        (chosen.as_path(), false, true),
        (chosen.strip_prefix(&home).expect("shared"), false, true),
        (normal.strip_prefix(&home).expect("relative"), false, false),
        (normal.as_path(), true, false),
        (normal.as_path(), false, true),
    ] {
        let config = home.join(".pi/settings.json");
        if setting {
            std::fs::write(&config, r#"{"sessionDir":".pi/agent/sessions/shared"}"#)
                .expect("project");
        } else if config.exists() {
            std::fs::remove_file(&config).expect("clear");
        }
        let var = |key: &str| {
            (variable && key == "PI_CODING_AGENT_SESSION_DIR")
                .then(|| project.as_os_str().to_owned())
        };
        let place = Place {
            folder: &home,
            home: &home,
            command: "pi",
            var: &var,
        };
        let mut given = open();
        given.folder = home.clone();
        given.fresh = STORED.into();
        given.trust = FolderSettings::Without;
        Pi.recall(&mut given, &place).expect("recall");
        let file = file.to_str().expect("path");
        let first = Drive::new(given.clone()).told(state(STORED, file, 0));
        assert!(matches!(failed(&first), OpenFailure::Tool { .. }), "{file}");
        stored(&mut given, file, home.to_str().expect("home"), true);
        Pi.recall(&mut given, &place).expect("recall");
        assert!(
            crate::adapter::pi::refused_resume(&given).is_some(),
            "{file}"
        );
        assert!(!Pi.arguments(&given).iter().any(|arg| arg == file));
    }
}
