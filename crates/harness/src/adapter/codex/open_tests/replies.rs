//! What the opening does with a reply or a version text it cannot take as it is.

use super::{Drive, open_of};
use crate::adapter::*;
use serde_json::json;

fn failed_with(message: &str) -> OpenFailure {
    OpenFailure::Tool {
        message: message.into(),
    }
}

#[test]
fn a_reply_with_neither_result_nor_error_fails_the_opening_at_once() {
    for reply in [json!({"id": 1}), json!({"id": 1, "result": null})] {
        let mut drive = Drive::new(open_of("/w"));
        drive.line(&reply);
        let unreadable = failed_with("Codex의 답을 읽지 못했습니다.");
        assert_eq!(drive.failure(), Some(&unreadable), "{reply}");
    }
}

#[test]
fn the_version_of_an_old_tool_is_cleaned_and_bounded() {
    let mut drive = Drive::new(open_of("/w"));
    let agent = format!("devbox/0.179.9-\u{1b}[31m{} (x)", "a".repeat(10_000));
    drive.reply("initialize", json!({"userAgent": agent}));
    let Some(OpenFailure::TooOld { version }) = drive.failure() else {
        panic!("{:?}", drive.failure());
    };
    assert!(version.starts_with("0.179.9-aaa"), "{}", &version[..20]);
    assert!(version.len() <= 4 * 1024);
}

#[test]
fn the_version_of_an_opened_tool_is_cleaned() {
    let mut drive = Drive::new(open_of("/w"));
    let agent = "devbox/0.181.0-\u{1b}[31mx (y)";
    drive.reply("initialize", json!({"userAgent": agent}));
    drive.reply("account/read", json!({"requiresOpenaiAuth": false}));
    drive.reply("model/list", json!({"data": []}));
    drive.reply("config/read", json!({"layers": []}));
    let step = drive.answer(|_| {});
    let version = step.events.iter().find_map(|event| match event {
        Event::Opened { version, .. } => version.as_deref(),
        _ => None,
    });
    assert_eq!(version, Some("0.181.0-x"));
}
