//! Openings that fail, and what is made anew.

use super::*;
use crate::adapter::registered::Registered;
use std::ffi::OsString;
use std::path::PathBuf;

fn tool_said(message: &str) -> OpenFailure {
    OpenFailure::Tool {
        message: message.into(),
    }
}

#[test]
fn an_old_tool_is_not_opened() {
    let old = |version: &str| OpenFailure::TooOld {
        version: version.into(),
    };
    for (part, version, told) in [
        (TOOLS[0], "2.6.2", "2.6.2"),
        (TOOLS[1], "1.6.2", "1.6.2"),
        (TOOLS[0], "1.0.0-\u{1b}[8mx", "1.0.0-x"),
    ] {
        let mut talk = Talk::start(part, opening());
        talk.reply(initialized(json!(version)));
        assert_eq!(talk.failure(), &old(told));
        assert_eq!(talk.methods(), ["initialize"]);
    }
    // A version that is not there or is no text says nothing.
    for version in [Value::Null, json!(5)] {
        for part in TOOLS {
            let mut talk = Talk::start(part, opening());
            talk.reply(initialized(version.clone()));
            assert_eq!(talk.asked(), "session/new");
        }
    }
}

#[test]
fn another_protocol_is_not_opened() {
    for protocol in [json!(2), json!("1"), Value::Null] {
        let mut talk = Talk::start(&OpenCode, opening());
        let mut result = initialized(json!("9.0.0"));
        result["protocolVersion"] = protocol;
        talk.reply(result);
        assert_eq!(
            talk.failure(),
            &tool_said("Devbox가 아는 ACP 판이 아닙니다.")
        );
    }
}

#[test]
fn an_answer_that_cannot_be_read_ends_the_opening() {
    let unreadable = tool_said("도구의 답을 읽지 못했습니다.");
    let odd = [
        json!({}),
        json!({"result": []}),
        json!({"result": null}),
        json!({"error": 5}),
    ];
    for reply in &odd {
        for after_initialize in [false, true] {
            let mut talk = Talk::start(&OpenCode, opening());
            if after_initialize {
                talk.reply(initialized(json!("9.0.0")));
            }
            let mut line = reply.clone();
            line["id"] = talk.request()["id"].clone();
            talk.line(&line);
            assert_eq!(talk.failure(), &unreadable, "{reply}");
        }
    }
    // An object that says nothing is of no protocol, and of no conversation.
    let mut talk = Talk::start(&OpenCode, opening());
    talk.reply(json!({}));
    assert_eq!(
        talk.failure(),
        &tool_said("Devbox가 아는 ACP 판이 아닙니다.")
    );
    let too_long = "a".repeat(1025);
    for reply in [
        json!({}),
        json!({"sessionId": ""}),
        json!({"sessionId": 5}),
        json!({ "sessionId": too_long }),
    ] {
        let mut talk = answered(&OpenCode, opening());
        talk.reply(reply.clone());
        assert_eq!(talk.failure(), &unreadable, "{reply}");
    }
    let longest = "a".repeat(1024);
    let mut talk = answered(&OpenCode, opening());
    talk.reply(json!({ "sessionId": longest }));
    assert_eq!(talk.events[0], opened(&longest, "9.0.0"));
}

#[test]
fn an_empty_reply_opens_a_conversation_again() {
    let plain = |abilities: Value| {
        let mut told = initialized(json!("9.0.0"));
        told["agentCapabilities"] = abilities;
        told
    };
    let rows: [(&'static dyn Part, Value, &str); 4] = [
        (
            &Registered,
            plain(json!({"loadSession": true})),
            "session/load",
        ),
        (
            &Registered,
            plain(json!({"sessionCapabilities": {"resume": {}}})),
            "session/resume",
        ),
        (TOOLS[0], initialized(json!("9.0.0")), "session/resume"),
        (TOOLS[1], initialized(json!("9.0.0")), "session/resume"),
    ];
    for (part, told, method) in rows {
        for used in [true, false] {
            let mut talk = Talk::start(part, resuming(used));
            talk.reply(told.clone());
            if talk.asked() == "session/list" {
                talk.reply(json!({"sessions": []}));
            }
            assert_eq!(talk.asked(), method);
            talk.reply(Value::Null);
            assert_eq!(
                talk.events.first(),
                Some(&opened("c1", "9.0.0")),
                "{method}"
            );
            assert!(!talk.methods().contains(&"session/new"));
        }
    }
}

#[test]
fn an_error_of_the_tool_is_told_in_its_words() {
    let mut talk = Talk::start(&OpenCode, opening());
    talk.error(-32603, "\n\u{1b}[1mbroke\u{1b}[0m\n");
    assert_eq!(talk.failure(), &tool_said("broke"));
    let mut talk = answered(&OpenCode, opening());
    talk.error(-32603, "no session");
    assert_eq!(talk.failure(), &tool_said("no session"));
    let mut talk = answered(&Antigravity, opening());
    talk.error(-32000, "Authentication required");
    assert_eq!(talk.failure(), &OpenFailure::SignIn);
    // Also one that asks for it before anything else.
    let mut talk = Talk::start(&Registered, opening());
    talk.error(-32000, "Authentication required");
    assert_eq!(talk.failure(), &OpenFailure::SignIn);
}

#[test]
fn a_tool_that_ends_is_told_by_its_last_words() {
    let mut talk = Talk::start(&OpenCode, opening());
    for line in ["x".repeat(5000), "\u{1b}[31mthe end\u{1b}[0m".into()] {
        talk.feed(Input::Line {
            stream: Stream::Err,
            bytes: line.as_bytes(),
        });
    }
    talk.feed(Input::Ended {
        code: Some(1),
        signal: None,
    });
    let OpenFailure::Tool { message } = talk.failure() else {
        panic!("{:?}", talk.events);
    };
    assert!(message.ends_with("x\nthe end"), "{message}");
    assert!(message.len() <= 4 * 1024);
}

#[test]
fn a_path_that_is_not_text_is_not_opened() {
    use std::os::unix::ffi::OsStringExt;
    let odd = PathBuf::from(OsString::from_vec(b"/w/\xff".to_vec()));
    for open in [
        Open {
            folder: odd.clone(),
            ..opening()
        },
        Open {
            shown: vec![odd.clone()],
            ..opening()
        },
    ] {
        // Not through `Talk`: such a state cannot be saved.
        let mut session = Session::new(&OpenCode, open);
        let step = session.step(Input::Started);
        let failure = tool_said("폴더 경로를 읽을 수 없습니다.");
        assert_eq!(step.events, [Event::OpenFailed(failure)]);
        assert_eq!(step.writes, []);
    }
}

#[test]
fn an_unused_conversation_is_made_anew() {
    for part in TOOLS {
        let mut talk = answered(part, resuming(false));
        if talk.asked() == "session/list" {
            talk.reply(json!({"sessions": []}));
        }
        assert_eq!(talk.asked(), "session/resume");
        talk.error(-32602, "session not found");
        assert_eq!(talk.asked(), "session/new");
        talk.reply(json!({"sessionId": "n1"}));
        let replaced = Event::Opened {
            conversation: "n1".into(),
            version: Some("9.0.0".into()),
            replaced: true,
        };
        assert_eq!(talk.events[0], replaced);
    }
}

#[test]
fn a_used_conversation_is_never_replaced() {
    let errors = [
        (-32000, "Authentication required", OpenFailure::SignIn),
        (-32602, "session not found: c1", OpenFailure::Gone),
        // Only that says it is gone.
        (-32602, "does not belong", tool_said("does not belong")),
        (-32603, "Failed to read", tool_said("Failed to read")),
    ];
    for (code, message, failure) in errors {
        let mut talk = answered(&OpenCode, resuming(true));
        talk.error(code, message);
        assert_eq!(talk.failure(), &failure);
        assert_eq!(talk.methods(), ["initialize", "session/resume"]);
    }
    let mut talk = answered(&OpenCode, resuming(true));
    let id = talk.request()["id"].clone();
    talk.line(&json!({ "id": id }));
    assert_eq!(talk.failure(), &tool_said("도구의 답을 읽지 못했습니다."));
    assert_eq!(talk.methods(), ["initialize", "session/resume"]);
    // A list that was read to its end and did not have it says it is gone.
    let mut talk = answered(&Antigravity, resuming(true));
    talk.reply(json!({"sessions": [{"sessionId": "other", "cwd": "/x"}]}));
    talk.error(-32603, "Failed to read");
    assert_eq!(talk.failure(), &OpenFailure::Gone);
    assert_eq!(
        talk.methods(),
        ["initialize", "session/list", "session/resume"]
    );
}

#[test]
fn a_conversation_of_another_folder_is_not_opened() {
    let mut talk = answered(&Antigravity, resuming(false));
    assert_eq!(talk.asked(), "session/list");
    assert_eq!(talk.request()["params"], json!({}));
    talk.reply(json!({"sessions": [{"sessionId": "c1", "cwd": "/elsewhere"}]}));
    assert_eq!(talk.failure(), &OpenFailure::OtherConversation);
    assert_eq!(talk.methods(), ["initialize", "session/list"]);

    // The same folder, an entry that says no folder and an error go on.
    for reply in [
        Some(json!({"sessions": [{"sessionId": "c1", "cwd": WORK}]})),
        Some(json!({"sessions": [{"sessionId": "c1"}]})),
        None,
    ] {
        let mut talk = answered(&Antigravity, resuming(true));
        match reply {
            Some(reply) => talk.reply(reply),
            None => talk.error(-32603, "no list"),
        };
        assert_eq!(talk.asked(), "session/resume");
        assert_eq!(
            talk.request()["params"],
            json!({"sessionId": "c1", "cwd": WORK, "mcpServers": []})
        );
        talk.error(-32603, "Failed to read");
        assert_eq!(talk.failure(), &tool_said("Failed to read"));
    }
}

#[test]
fn an_unfinished_list_proves_nothing() {
    for reply in [
        json!({"sessions": [], "nextCursor": "more"}),
        json!({}),
        json!({"sessions": "none"}),
    ] {
        let mut talk = answered(&Antigravity, resuming(true));
        talk.reply(reply.clone());
        if talk.asked() == "session/list" {
            talk.error(-32603, "no more pages");
        }
        talk.error(-32603, "Failed to read");
        assert_eq!(talk.failure(), &tool_said("Failed to read"), "{reply}");
    }
}

#[test]
fn a_resume_that_answers_for_another_conversation_is_not_opened() {
    let mut talk = answered(&OpenCode, resuming(true));
    talk.reply(json!({"sessionId": "c2"}));
    assert_eq!(talk.failure(), &OpenFailure::OtherConversation);
    // The same id, none and one that is no text are the conversation asked for.
    for reply in [
        json!({"sessionId": "c1"}),
        json!({}),
        json!({"sessionId": 5}),
    ] {
        let mut talk = answered(&OpenCode, resuming(true));
        talk.reply(reply);
        assert_eq!(talk.events[0], opened("c1", "9.0.0"));
    }
}

#[test]
fn a_later_page_can_rule_out_the_folder() {
    let mut talk = answered(&Antigravity, resuming(true));
    talk.reply(json!({"sessions": [], "nextCursor": "more"}));
    assert_eq!(talk.request()["params"], json!({"cursor":"more"}));
    talk.reply(json!({"sessions": [{"sessionId":"c1","cwd":"/elsewhere"}]}));
    assert_eq!(talk.failure(), &OpenFailure::OtherConversation);
    for repeat in [true, false] {
        let mut talk = answered(&Antigravity, resuming(true));
        for page in 1..=if repeat { 2 } else { 20 } {
            assert_eq!(talk.asked(), "session/list");
            let next = if repeat {
                "same".into()
            } else {
                page.to_string()
            };
            talk.reply(json!({"sessions": [], "nextCursor": next}));
        }
        assert_eq!(talk.asked(), "session/resume");
    }
}
