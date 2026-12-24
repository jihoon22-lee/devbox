//! The answers of a trace to what the tool asked, as commands, and the shape of ours.

use super::keys;
use crate::adapter::Command;
use crate::model::{ChatAnswer, ChatChoice};
use serde_json::Value;

/// What the user did to answer as the trace's `response` does. `None` for an answer the adapter
/// gives by itself. The trace's process is the first generation.
pub(super) fn command(response: &Value, turnless: &[String]) -> Option<Command> {
    let said = &response["response"];
    let behavior = said["behavior"].as_str()?;
    // Task 7.4b.
    if !said["updatedInput"]["answers"].is_null() {
        return None;
    }
    let request = format!("g1-{}", response["request_id"].as_str()?);
    let choice = if !said["updatedPermissions"].is_null() {
        ChatChoice::AllowChat
    } else if behavior == "allow" {
        ChatChoice::AllowOnce
    } else if said["interrupt"] == true && turnless.contains(&request) {
        ChatChoice::RefuseAndStop
    } else {
        ChatChoice::Refuse
    };
    let answer = ChatAnswer::Choice { choice };
    Some(Command::Answer { request, answer })
}

pub(super) fn check_shape(line: &Value) {
    assert_eq!(keys(line), ["response", "type"]);
    let response = &line["response"];
    if response["subtype"] == "error" {
        assert_eq!(keys(response), ["error", "request_id", "subtype"], "{line}");
        return;
    }
    assert_eq!(keys(response), ["request_id", "response", "subtype"]);
    let said = &response["response"];
    let fields: &[&[&str]] = match said["behavior"].as_str() {
        Some("allow") => &[&["behavior"], &["behavior", "updatedPermissions"]],
        Some("deny") => &[
            &["behavior", "message"],
            &["behavior", "interrupt", "message"],
        ],
        other => panic!("no shape for {other:?}"),
    };
    assert!(fields.contains(&keys(said).as_slice()), "{line}");
}
