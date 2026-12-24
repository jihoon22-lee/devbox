//! What happens before a conversation is open, and why one is not.

use super::{Drive, FRESH, STORED, failed, open, state, stored, tool_said, written};
use crate::adapter::*;
use crate::model::*;
use serde_json::json;

#[test]
fn a_dialog_while_opening_is_cancelled() {
    let mut drive = Drive::ready(open());
    for (id, method, extra) in [
        ("u1", "select", json!({"options": ["a"]})),
        ("u2", "select", json!({"approval": true})),
        ("u3", "confirm", json!({})),
        ("u4", "input", json!({})),
        ("u5", "editor", json!({})),
        ("u6", "form", json!({})),
    ] {
        let mut asked = json!({"type": "extension_ui_request", "id": id, "method": method,
            "title": "Start?\u{202e}"});
        let extra = extra.as_object().expect("an object").clone();
        asked.as_object_mut().expect("an object").extend(extra);
        let step = drive.line(Stream::Out, asked);
        let cancel = json!({"type": "extension_ui_response", "id": id, "cancelled": true});
        assert_eq!(written(&step), [cancel], "{method}");
        let said = "확장이 시작하면서 물은 것에 취소로 답했습니다: Start?\\u{202e}";
        assert_eq!(
            notice(&step),
            (NoticeLevel::Warning, NoticeCode::Tool, said)
        );
    }
    let asked = |method: &str| {
        json!({"type": "extension_ui_request", "id": "n1",
        "method": method, "message": "hello", "notifyType": "error"})
    };
    let step = drive.line(Stream::Out, asked("notify"));
    assert!(step.writes.is_empty());
    assert_eq!(
        notice(&step),
        (NoticeLevel::Error, NoticeCode::Tool, "hello")
    );
    assert_eq!(drive.line(Stream::Out, asked("setWidget")), Step::default());
    let step = drive.line(Stream::Out, asked("dance"));
    assert_eq!(written(&step)[0]["cancelled"], true);
    let unknown = (NoticeLevel::Warning, NoticeCode::UnknownRequest, "dance");
    assert_eq!(notice(&step), unknown);
}

fn notice(step: &Step) -> (NoticeLevel, NoticeCode, &str) {
    match step.events.as_slice() {
        [Event::Item(update)] => match &update.body {
            ChatItemBody::Notice { level, code, text } => (*level, *code, text),
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

#[test]
fn what_is_said_while_opening_is_a_notice() {
    let mut drive = Drive::new(open());
    let info = NoticeLevel::Info;
    for (line, level, text) in [
        (
            json!({"type": "notice", "level": "warning", "message": "w"}),
            NoticeLevel::Warning,
            "w",
        ),
        (
            json!({"type": "extension_error", "error": "boom"}),
            info,
            "boom",
        ),
        (
            json!({"type": "message_start",
                "message": {"role": "custom", "content": "custom text", "display": true}}),
            info,
            "custom text",
        ),
    ] {
        let step = drive.line(Stream::Out, line);
        assert_eq!(notice(&step), (level, NoticeCode::Tool, text));
    }
    let hidden = json!({"type": "message_start",
        "message": {"role": "custom", "content": "x", "display": false}});
    assert_eq!(drive.line(Stream::Out, hidden), Step::default());
}

#[test]
fn another_protocol_is_refused() {
    for ready in [
        json!({"type": "ready", "supportedProtocolVersions": [2]}),
        json!({"type": "ready"}),
    ] {
        let mut drive = Drive::new(open());
        let step = drive.line(Stream::Out, ready);
        assert!(step.writes.is_empty());
        let said = "이 omp가 쓰는 대화 방식을 Devbox가 아직 모릅니다.";
        assert_eq!(*failed(&step), tool_said(said));
        assert!(drive.end().events.is_empty());
    }
}

#[test]
fn another_conversation_is_not_taken() {
    let step = Drive::ready(open()).told(state(STORED));
    assert_eq!(*failed(&step), OpenFailure::OtherConversation);

    for (program, said) in [("omp-dev", "omp-dev"), ("", "omp")] {
        let mut given = open();
        stored(&mut given, STORED, "/w", true);
        given.program = program.into();
        let step = Drive::ready(given).told(state("x\u{202e}"));
        let said = format!(
            "omp가 이 대화 대신 x\\u{{202e}}를 열었습니다. 다른 omp에서 이어 간 대화면 터미널에서 {said} --resume x\\u{{202e}}로 여세요."
        );
        assert_eq!(*failed(&step), tool_said(&said));
    }
}

#[test]
fn the_first_reason_is_told() {
    let play = |keep: bool| {
        let mut drive = Drive::new(open());
        if keep {
            for message in ["first", "second"] {
                let told = json!({"type": "notice", "level": "error", "message": message});
                assert_eq!(drive.line(Stream::Out, told), Step::default());
            }
        }
        drive.line(Stream::Err, "35962 | _();");
        drive.end()
    };
    assert_eq!(*failed(&play(true)), tool_said("first"));
    assert_eq!(*failed(&play(false)), tool_said("35962 | _();"));

    // The start of a long text is still seen.
    for (line, failure) in [
        ("No default model selected. Use /login", OpenFailure::SignIn),
        ("Error: Session \"x\" not found.", OpenFailure::Gone),
    ] {
        let mut drive = Drive::new(open());
        drive.line(Stream::Err, line);
        drive.line(Stream::Err, "a".repeat(5000));
        assert_eq!(*failed(&drive.end()), failure);
    }
}

#[test]
fn a_start_without_the_folder_says_what_else_is_off() {
    let said = "폴더의 설정 없이 시작했습니다. omp에서는 내가 만든 확장, 스킬, 규칙, MCP 서버도 함께 꺼집니다.";
    let told = |trust, reopening: bool| {
        let mut given = open();
        given.trust = trust;
        if reopening {
            stored(&mut given, FRESH, "/w", false);
        }
        let step = Drive::ready(given).told(state(FRESH));
        step.events.into_iter().find_map(|event| match event {
            Event::Item(update) => Some(update.body),
            _ => None,
        })
    };
    let expected = ChatItemBody::Notice {
        level: NoticeLevel::Info,
        code: NoticeCode::Tool,
        text: said.into(),
    };
    assert_eq!(told(FolderSettings::Without, false), Some(expected));
    assert_eq!(told(FolderSettings::Without, true), None);
    assert_eq!(told(FolderSettings::NotAsked, false), None);
    assert_eq!(told(FolderSettings::Use, false), None);
}

#[test]
fn an_early_error_of_a_tool_that_opens_is_still_said() {
    let mut drive = Drive::new(open());
    let told = json!({"type": "notice", "level": "error", "message": "broken"});
    assert_eq!(drive.line(Stream::Out, told), Step::default());
    drive.line(
        Stream::Out,
        json!({"type": "ready", "supportedProtocolVersions": [1]}),
    );
    let step = drive.told(state(FRESH));
    let said = step.events.iter().find_map(|event| match event {
        Event::Item(update) => Some(&update.body),
        _ => None,
    });
    let expected = ChatItemBody::Notice {
        level: NoticeLevel::Error,
        code: NoticeCode::Tool,
        text: "broken".into(),
    };
    assert_eq!(said, Some(&expected));
}
