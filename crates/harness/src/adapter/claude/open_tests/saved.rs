//! What is kept: the found instructions, the command list, no secret and a state that loads.

use super::super::{Claude, VERSION};
use super::{Drive, initialized, open_of, settings};
use crate::adapter::*;
use serde_json::{Value, json};

#[test]
fn an_instruction_found_in_the_history_is_accepted() {
    let mut open = open_of("/w");
    open.unsettled = vec!["i-1".into(), "i-2".into()];
    let drive = Drive::opened(open);
    let last = &drive.events[drive.events.len() - 2..];
    assert_eq!(
        last,
        ["i-1", "i-2"].map(|id| Event::Accepted {
            instruction: id.into()
        })
    );
    assert!(!(drive.events.iter()).any(|event| matches!(event, Event::TurnStarted { .. })));
}

#[test]
fn names_that_could_change_the_line_are_left_out() {
    let mut answer = initialized();
    let listed = ["clear", "__x", "a b", "a\nb", "a\u{202e}b", "", "dir:deep"];
    let mut commands: Vec<Value> = listed
        .iter()
        .map(|name| json!({"name": name, "description": "long", "menuDescription": "short"}))
        .collect();
    commands.push(json!({"name": "plain", "description": "only\u{1b}[31m this"}));
    answer["commands"] = json!(commands);
    let drive = Drive::opened_with(open_of("/w"), answer, settings());
    let told = drive.events.iter().find_map(|event| match event {
        Event::Commands(commands) => Some(commands),
        _ => None,
    });
    let told: Vec<(&str, &str)> = told
        .expect("Commands")
        .iter()
        .map(|c| (c.name.as_str(), c.description.as_str()))
        .collect();
    assert_eq!(told, [("dir:deep", "short"), ("plain", "only this")]);
}

#[test]
fn a_schedule_is_told_as_work() {
    let mut answer = initialized();
    answer["work_in_flight"] = json!({"session_cron_list": [
        {"id": "a1", "schedule": "0 5 * * *", "recurring": true, "prompt": "do it"},
        {"id": "b2", "schedule": "in 1m", "recurring": false, "prompt": "once\u{7}"},
    ]});
    let drive = Drive::opened_with(open_of("/w"), answer, settings());
    let work = |id: &str, command: &str| ChatWork {
        can_cancel: None,
        subagent: false,
        id: id.into(),
        command: command.into(),
        turn: None,
        process: false,
    };
    let told = Event::Work(Some(vec![
        work("cron:a1", "0 5 * * * · do it"),
        work("cron:b2", "한 번 · in 1m · once\\u{7}"),
    ]));
    assert!(drive.events.contains(&told), "{:?}", drive.events);

    let mut answer = initialized();
    answer
        .as_object_mut()
        .expect("an object")
        .remove("work_in_flight");
    let drive = Drive::opened_with(open_of("/w"), answer, settings());
    assert!(drive.events.contains(&Event::Work(None)));
}

#[test]
fn a_secret_in_the_settings_is_never_kept() {
    const SECRET: &str = "sk-ant-api03-secret";
    let mut answer = settings();
    answer["effective"] = json!({"env": {"ANTHROPIC_API_KEY": SECRET}, "apiKeyHelper": SECRET});
    answer["applied"]["key"] = json!(SECRET);
    answer["sources"] = json!([{"source": "userSettings", "settings": {
        "env": {"ANTHROPIC_API_KEY": SECRET},
        "permissions": {"allow": [SECRET]},
    }}]);
    let mut open = open_of("/w");
    open.settings.permission = Some("default".into());
    let mut drive = Drive::new(open);
    drive.reply("initialize", initialized());
    drive.reply("initialize", initialized());
    drive.reply("get_settings", answer);
    // Kept until the tool is open.
    assert!(!drive.adapter.save().state.contains(SECRET));
    drive.reply("apply_flag_settings", json!({}));
    assert!(drive.is_open());
    assert!(!drive.adapter.save().state.contains(SECRET));
    assert!(!format!("{:?}", drive.events).contains(SECRET));

    // The settings of the folder are kept as a digest only.
    let mut answer = settings();
    answer["sources"] = json!([{"source": "projectSettings", "settings": {
        "env": {"ANTHROPIC_API_KEY": SECRET},
        "apiKeyHelper": SECRET,
    }}]);
    let mut open = open_of("/w");
    open.trust = FolderSettings::Use;
    open.shown = vec!["/w/.claude/settings.json".into()];
    let drive = Drive::opened_with(open, initialized(), answer);
    let saved = drive.adapter.save().state;
    assert!(saved.contains("\"folderDigest\":\""), "{saved}");
    assert!(!saved.contains(SECRET));
}

#[test]
fn a_saved_state_without_a_later_field_still_loads() {
    let mut open = open_of("/w");
    open.conversation = Some(Conversation {
        id: super::ID.into(),
        used: true,
    });
    open.settings.permission = Some("plan".into());
    let mut drive = Drive::new(open);
    drive.reply("initialize", initialized());
    let mut answer = initialized();
    answer["current_permission_mode"] = json!("bypassPermissions");
    drive.reply("initialize", answer);
    drive.reply("get_settings", settings());
    // The mode the answer asks for stays unconfirmed.
    let id = drive.sent.last().expect("a request")["request_id"].clone();
    let answer = json!({"type": "control_response",
        "response": {"subtype": "success", "request_id": id, "response": {}}});
    drive.unconfirmed(Input::Line {
        stream: Stream::Out,
        bytes: answer.to_string().as_bytes(),
    });

    let saved = drive.adapter.save();
    assert_eq!(saved.version, VERSION);
    let state: Value = serde_json::from_str(&saved.state).expect("JSON");
    // Enums with values are tagged, so that a later variant or field can be told apart.
    assert_eq!(
        state["pending"]["5"],
        json!({"type": "mode", "value": "default"})
    );
    let load = |state: &Value| {
        Claude.load(&Saved {
            version: saved.version,
            state: state.to_string(),
        })
    };
    assert!(load(&state).is_some());
    let at = [
        "",
        "/open",
        "/open/conversation",
        "/writes",
        "/writes/sent/0",
        "/models/0",
        "/settings",
        "/settings/applied",
    ];
    for pointer in at {
        let object = state.pointer(pointer).and_then(Value::as_object);
        let object = object.unwrap_or_else(|| panic!("no {pointer} in {state}"));
        for key in object.keys() {
            let mut state = state.clone();
            let object = state.pointer_mut(pointer).expect("there");
            object.as_object_mut().expect("an object").remove(key);
            assert!(load(&state).is_some(), "{pointer} {key}");
        }
    }
    let other = Saved {
        version: VERSION + 1,
        state: saved.state.clone(),
    };
    assert!(Claude.load(&other).is_none());
}
