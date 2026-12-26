//! What an instruction into a running turn names.

use super::super::open_tests::{Drive, open_of};
use crate::adapter::*;
use crate::model::text::short_id;
use serde_json::json;

#[test]
fn a_long_turn_id_goes_back_as_codex_wrote_it() {
    let mut drive = Drive::opened(open_of("/w"));
    let long = "t".repeat(300);
    drive.command(Command::Instruct {
        id: "i-1".into(),
        content: ChatContent::Text {
            text: "go".into(),
            images: vec![],
        },
        settings: Default::default(),
        images: vec![],
    });
    let started = json!({"method": "turn/started",
        "params": {"threadId": "t-1", "turn": {"id": long}}});
    drive.line(&started);
    drive.command(Command::Steer {
        id: "i-2".into(),
        turn: short_id(&long),
        content: ChatContent::Text {
            text: "more".into(),
            images: vec![],
        },
    });
    assert_eq!(drive.asked("turn/steer")["params"]["expectedTurnId"], long);
}
