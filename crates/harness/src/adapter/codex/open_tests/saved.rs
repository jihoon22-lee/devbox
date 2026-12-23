//! A state an earlier version saved.

use super::{Drive, open_of};
use crate::adapter::codex::Codex;
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};

#[test]
fn a_saved_state_without_a_later_field_still_loads() {
    let mut open = open_of("/w");
    open.conversation = Some(Conversation {
        id: "t-9".into(),
        used: true,
    });
    open.trust = FolderSettings::Use;
    let mut drive = Drive::opened(open);
    drive.unconfirmed(Input::Do(Command::Instruct {
        id: "i-1".into(),
        content: ChatContent::Text { text: "hi".into() },
        settings: ChosenSettings::default(),
    }));
    let saved = drive.adapter.save();
    let state: Value = serde_json::from_str(&saved.state).expect("JSON");
    // Enums with values are tagged, so that a later variant or field can be told apart.
    assert_eq!(
        state["rights"]["access"],
        json!({"type": "mode", "value": "workspace-write"})
    );
    assert_eq!(state["pending"]["8"]["type"], "turn");

    let load = |state: &Value| {
        Codex.load(&Saved {
            version: saved.version,
            state: state.to_string(),
        })
    };
    let without = |pointer: &str, key: &str| {
        let mut state = state.clone();
        let object = state.pointer_mut(pointer).expect("there");
        object.as_object_mut().expect("an object").remove(key);
        state
    };
    let at = [
        "",
        "/open",
        "/open/conversation",
        "/writes",
        "/writes/sent/0",
        "/rights",
        "/config",
        "/config/workspace",
        "/models/0",
        "/pending/8",
    ];
    for pointer in at {
        let object = state.pointer(pointer).expect("there").as_object();
        for key in object.expect("an object").keys() {
            if pointer.is_empty() && key == "open" || key == "type" {
                continue;
            }
            assert!(load(&without(pointer, key)).is_some(), "{pointer}/{key}");
        }
    }
    // Without `open` this is a broken state, not an earlier version's.
    assert!(load(&without("", "open")).is_none());

    // What was not read is not taken as consent for the folder's settings.
    let adapter = load(&without("/open", "trust")).expect("loads");
    let again: Value = serde_json::from_str(&adapter.save().state).expect("JSON");
    assert_eq!(again["open"]["trust"], "without");
}

/// The line of a protocol write is not needed to read the state.
#[test]
fn a_protocol_write_without_its_line_still_loads() {
    let drive = Drive::new(open_of("/w"));
    let saved = drive.adapter.save();
    let mut state: Value = serde_json::from_str(&saved.state).expect("JSON");
    state["writes"]["sent"] = json!([{"id": 1, "kind": {"type": "protocol", "value": {}}}]);
    let loaded = Codex.load(&Saved {
        state: state.to_string(),
        ..saved
    });
    assert!(loaded.is_some());
}

/// A path that is not UTF-8 cannot be written down, so an empty state would be saved.
#[cfg(unix)]
#[test]
fn a_path_that_cannot_be_saved_is_refused_when_opening() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let bad = std::path::PathBuf::from(OsStr::from_bytes(b"/w/\xff"));
    let mut folder = open_of("/w");
    folder.folder = bad.clone();
    let mut shown = open_of("/w");
    shown.shown = vec![bad];
    for open in [folder, shown] {
        let drive = Drive::new(open);
        assert!(
            matches!(drive.failure(), Some(OpenFailure::Tool { .. })),
            "{:?}",
            drive.events
        );
        assert!(drive.sent.is_empty());
        assert!(Codex.load(&drive.adapter.save()).is_some());
    }
}
