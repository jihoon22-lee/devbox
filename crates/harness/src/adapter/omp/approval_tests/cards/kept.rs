//! What is remembered of an answer, and what a cut card says.

use super::*;

/// A command that was asked and allowed for the conversation. Also the number of the write.
fn allowed_chat() -> (Drive, u64) {
    let mut drive = opened(Some("always-ask"));
    begin(&mut drive, "first", "bash", json!({"command": "ls"}));
    let line = select("u", "first", "Allow tool: bash", &options("bash"));
    fed(&mut drive, line);
    let sent = answer(&mut drive, "u", AllowChat).writes[0].id;
    (drive, sent)
}

#[test]
fn an_allowance_counts_once_its_write_is_confirmed() {
    for (written, said) in [(true, vec![]), (false, vec![unasked("bash")])] {
        let (mut drive, sent) = allowed_chat();
        drive.step(if written {
            Input::Wrote(sent)
        } else {
            Input::NotWritten(sent)
        });
        end(&mut drive, "first", false, json!({}));
        let steps = call(&mut drive, "bash", false, json!({}));
        assert_eq!(notices(&steps), said, "{written}");
    }
}

#[test]
fn a_cached_mode_is_not_always_ask() {
    let mut drive = opened(Some("always-ask-cached"));
    for tool in ["write", "edit"] {
        let steps = call(&mut drive, tool, false, json!({}));
        assert!(notices(&steps).is_empty(), "{tool}");
    }
}

#[test]
fn a_cut_card_says_why_it_cannot_be_allowed() {
    let long = "x".repeat(100 * 1024);
    let card = card_of("edit", json!({"input": long}));
    assert_eq!((card.complete, &card.answers[..]), (false, &[Refuse][..]));
    let reason = shown(&card).3;
    assert!(reason.contains(UNTOLD), "{reason}");
    assert!(!reason.contains("계속 허용하면"), "{reason}");
}
