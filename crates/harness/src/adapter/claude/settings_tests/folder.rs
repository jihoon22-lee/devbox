//! What `apply_flag_settings` must not let in: settings of the folder that came or changed since
//! the opening.

use super::{applied, asks, effort, get, mode, model, opened_without_asking, refused, set, since};
use crate::adapter::claude::open_tests::{Drive, initialized, open_of, settings};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};
use std::path::PathBuf;

const CHANGED_SETTINGS: &str = "이 폴더의 Claude Code 설정이 새로 생겼거나 바뀌어 지금은 바꿀 수 없습니다. \
                            대화를 다시 열면 바꿀 수 있습니다.";

#[test]
fn settings_new_in_the_folder_are_not_let_in() {
    let with = |names: &[&str]| {
        let mut answer = settings();
        let sources: Vec<Value> = names.iter().map(|name| json!({"source": name})).collect();
        answer["sources"] = json!(sources);
        answer
    };
    let mut unreadable = settings();
    unreadable
        .as_object_mut()
        .expect("an object")
        .remove("sources");
    for (answer, message) in [
        (with(&["projectSettings"]), CHANGED_SETTINGS),
        (with(&["userSettings", "localSettings"]), CHANGED_SETTINGS),
        // What cannot be looked at is not known to be unchanged.
        (unreadable, ""),
    ] {
        let mut drive = Drive::opened(open_of("/w"));
        let from = drive.sent.len();
        set(&mut drive, SettingKey::Effort, Some("low"));
        let step = drive.reply("get_settings", answer);
        assert_eq!(step.events, [refused(SettingKey::Effort, message)]);
        assert_eq!(since(&drive, from), [get()]);
    }

    let mut drive = opened_without_asking();
    let from = drive.sent.len();
    set(&mut drive, SettingKey::Permission, Some("plan"));
    let step = drive.reply("get_settings", with(&["projectSettings"]));
    assert_eq!(
        step.events,
        [refused(SettingKey::Permission, CHANGED_SETTINGS)]
    );
    assert_eq!(since(&drive, from), [get()]);
    // Model needs no look; a second permission still looks first.
    let from = drive.sent.len();
    set(&mut drive, SettingKey::Model, Some("sonnet"));
    drive.reply("set_model", json!({"model": "claude-sonnet-5-6"}));
    drive.reply("get_settings", applied("claude-sonnet-5-6", None));
    set(&mut drive, SettingKey::Permission, Some("acceptEdits"));
    drive.reply("get_settings", settings());
    drive.reply("apply_flag_settings", json!({}));
    drive.reply("set_permission_mode", json!({"mode": "acceptEdits"}));
    let wanted = [model("sonnet"), get(), get(), asks(), mode("acceptEdits")];
    assert_eq!(since(&drive, from), wanted);

    // A conversation that asked at the opening sends a permission as it is.
    let mut drive = Drive::opened(open_of("/w"));
    let from = drive.sent.len();
    set(&mut drive, SettingKey::Permission, Some("acceptEdits"));
    assert_eq!(since(&drive, from), [mode("acceptEdits")]);

    // What was there at the opening does not stop a change, also after a reload.
    for reload in [false, true] {
        let mut open = open_of("/w");
        open.trust = FolderSettings::Use;
        open.shown = vec![PathBuf::from("/w/.claude/settings.json")];
        let mut drive = Drive::opened_with(open, initialized(), with(&["projectSettings"]));
        if reload {
            let saved = drive.adapter.save();
            drive.adapter = tool(Family::Claude).load(&saved).expect("loads");
        }
        let from = drive.sent.len();
        set(&mut drive, SettingKey::Effort, Some("low"));
        drive.reply("get_settings", with(&["projectSettings"]));
        assert_eq!(since(&drive, from), [get(), effort(Some("low"))]);
        drive.reply("apply_flag_settings", json!({}));
        drive.reply("get_settings", applied("claude-opus-5-6", Some("low")));
        set(&mut drive, SettingKey::Effort, Some("high"));
        let step = drive.reply("get_settings", with(&["projectSettings", "localSettings"]));
        assert_eq!(step.events, [refused(SettingKey::Effort, CHANGED_SETTINGS)]);
    }
}

fn source(name: &str, settings: &str) -> String {
    format!(r#"{{"source":"{name}","settings":{settings}}}"#)
}

/// A `get_settings` answer whose sources keep the order of their keys as written.
fn answer_with(drive: &mut Drive, sources: &[String]) -> Step {
    let id = drive.sent.last().expect("a request")["request_id"].clone();
    let line = format!(
        r#"{{"type":"control_response","response":{{"subtype":"success","request_id":{id},"response":{{"applied":{{"model":"claude-opus-5-6","effort":"medium"}},"sources":[{}]}}}}}}"#,
        sources.join(",")
    );
    drive.input(Input::Line {
        stream: Stream::Out,
        bytes: line.as_bytes(),
    })
}

/// Open with these settings of the folder, at the first look of a new effort.
fn looking(sources: &[String]) -> Drive {
    let mut open = open_of("/w");
    open.trust = FolderSettings::Use;
    open.shown = vec![PathBuf::from("/w/.claude")];
    let mut drive = Drive::new(open);
    drive.reply("initialize", initialized());
    drive.reply("initialize", initialized());
    answer_with(&mut drive, sources);
    drive.reply("apply_flag_settings", json!({}));
    assert!(drive.is_open(), "{:?}", drive.events);
    set(&mut drive, SettingKey::Effort, Some("low"));
    drive
}

#[test]
fn settings_of_the_folder_that_changed_are_not_let_in() {
    const ONE: &str = r#"{"a":1,"env":{"X":"1","Y":[{"p":1,"q":2}]}}"#;
    const SAME: &str = r#"{"env":{"Y":[{"q":2,"p":1}],"X":"1"},"a":1}"#;
    const OTHER: &str = r#"{"a":1,"env":{"X":"1","Y":[{"p":1,"q":3}]}}"#;
    let project = source("projectSettings", ONE);
    let local = source("localSettings", ONE);
    let opened = [project.clone(), local.clone()];
    let user = source("userSettings", OTHER);
    for (now, message) in [
        (vec![project.clone(), local.clone()], None),
        (vec![source("projectSettings", SAME), local.clone()], None),
        // The user's own settings are not the folder's.
        (vec![user, project.clone(), local.clone()], None),
        (
            vec![project.clone(), source("localSettings", OTHER)],
            Some(CHANGED_SETTINGS),
        ),
        (
            vec![source("projectSettings", OTHER), local.clone()],
            Some(CHANGED_SETTINGS),
        ),
        (vec![project.clone()], Some(CHANGED_SETTINGS)),
        (
            vec![project.clone(), local.clone(), local.clone()],
            Some(CHANGED_SETTINGS),
        ),
    ] {
        let mut drive = looking(&opened);
        let from = drive.sent.len();
        let step = answer_with(&mut drive, &now);
        match message {
            Some(message) => {
                assert_eq!(
                    step.events,
                    [refused(SettingKey::Effort, message)],
                    "{now:?}"
                );
                assert_eq!(drive.sent.len(), from, "{now:?}");
            }
            None => assert_eq!(since(&drive, from), [effort(Some("low"))], "{now:?}"),
        }
    }

    // A state saved before the digest refuses a new kind only.
    for now in [vec![source("projectSettings", OTHER)], opened.to_vec()] {
        let mut drive = looking(&opened);
        let mut saved = drive.adapter.save();
        let mut state: Value = serde_json::from_str(&saved.state).expect("JSON");
        let object = state.as_object_mut().expect("an object");
        assert!(object.remove("folderDigest").is_some());
        saved.state = state.to_string();
        drive.adapter = tool(Family::Claude).load(&saved).expect("loads");
        let from = drive.sent.len();
        answer_with(&mut drive, &now);
        assert_eq!(since(&drive, from), [effort(Some("low"))], "{now:?}");
    }
}
