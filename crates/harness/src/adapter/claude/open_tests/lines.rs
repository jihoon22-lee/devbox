//! What else comes while a tool opens and after: its id, its command list, its end.

use super::{Drive, ID, command_names, initialized, open_of, settings};
use crate::adapter::*;
use serde_json::json;

#[test]
fn a_resumed_conversation_is_held_to_its_stored_id() {
    for (said, opens) in [("c-1", true), (ID, false)] {
        let mut open = open_of("/w");
        open.conversation = Some(Conversation {
            id: "c-1".into(),
            used: true,
        });
        let mut drive = Drive::new(open);
        drive.reply("initialize", initialized());
        drive.line(
            &json!({"type": "system", "subtype": "background_tasks_changed",
            "tasks": [], "session_id": said}),
        );
        let failure = (!opens).then_some(&OpenFailure::OtherConversation);
        assert_eq!(drive.failure(), failure, "{said}");
    }
}

#[test]
fn commands_that_change_during_the_opening_are_told_with_opened() {
    let mut drive = Drive::new(open_of("/w"));
    drive.reply("initialize", initialized());
    drive.reply("initialize", initialized());
    let step = drive.line(&json!({"type": "system", "subtype": "commands_changed",
        "commands": [{"name": "later"}]}));
    assert_eq!(step, Step::default());
    drive.reply("get_settings", settings());
    drive.reply("apply_flag_settings", json!({}));
    let told = drive.events.iter().find_map(|event| match event {
        Event::Commands(_) => Some(command_names(event)),
        _ => None,
    });
    assert_eq!(told, Some(vec!["later"]));
}

#[test]
fn a_tool_about_to_be_ended_has_its_input_closed() {
    for mut drive in [Drive::new(open_of("/w")), Drive::opened(open_of("/w"))] {
        let step = drive.input(Input::Close);
        assert_eq!(step.process, Some(ProcessStep::CloseInput));
    }
}

#[test]
fn the_standard_error_of_an_open_tool_is_dropped() {
    let mut drive = Drive::opened(open_of("/w"));
    drive.input(Input::Line {
        stream: Stream::Err,
        bytes: b"a line of the open tool",
    });
    assert!(!drive.adapter.save().state.contains("a line of"));
}

#[test]
fn the_end_of_the_standard_error_says_why_it_could_not_open() {
    let mut drive = Drive::new(open_of("/w"));
    for text in ["a".repeat(5000), "the reason".into()] {
        drive.input(Input::Line {
            stream: Stream::Err,
            bytes: text.as_bytes(),
        });
    }
    drive.input(Input::Ended {
        code: Some(1),
        signal: None,
    });
    let Some(OpenFailure::Tool { message }) = drive.failure() else {
        panic!("{:?}", drive.events);
    };
    assert!(message.len() <= 4 * 1024 && message.ends_with("the reason"));
}
