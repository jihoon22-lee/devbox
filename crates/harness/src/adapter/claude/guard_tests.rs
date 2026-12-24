//! The settings that appear in the folder while a conversation is open.

use super::Claude;
use super::open_tests::{Drive, ID, open_of, settings};
use super::replay::{Play, replay};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};
use std::path::PathBuf;

const TOLD: &str = "Claude Code의 설정이나 스킬이 바뀌었습니다. 이 대화는 다시 열 때까지 \
    바뀌기 전의 것을 씁니다.";

fn guard() -> Value {
    json!({"ConfigChange": [{"hookCallbackIds": ["settings"], "onFailure": "block"}]})
}

fn asks(id: &str, callback: Option<&str>, source: Option<&str>) -> Value {
    let mut request = json!({"subtype": "hook_callback"});
    if let Some(callback) = callback {
        request["callback_id"] = json!(callback);
    }
    if let Some(source) = source {
        request["input"] = json!({"hook_event_name": "ConfigChange", "source": source});
    }
    json!({"type": "control_request", "request_id": id, "request": request})
}

fn sent(step: &Step) -> Vec<Value> {
    step.writes
        .iter()
        .map(|write| serde_json::from_slice(&write.bytes).expect("JSON"))
        .collect()
}

fn block(id: &str) -> Value {
    json!({"type": "control_response", "response": {"subtype": "success", "request_id": id,
        "response": {"decision": "block"}}})
}

fn notice(key: &str, level: NoticeLevel, code: NoticeCode, text: &str) -> Event {
    Event::Item(ItemUpdate {
        key: key.into(),
        turn: None,
        open: false,
        body: ChatItemBody::Notice {
            level,
            code,
            text: text.into(),
        },
    })
}

fn told(key: &str) -> Event {
    notice(key, NoticeLevel::Info, NoticeCode::Tool, TOLD)
}

#[test]
fn the_guard_stands_from_the_first_line() {
    let hooks = |drive: &Drive| -> Vec<Value> {
        (drive.requests().iter())
            .filter(|request| request["subtype"] == "initialize")
            .map(|request| request["hooks"].clone())
            .collect()
    };
    for trust in [
        FolderSettings::NotAsked,
        FolderSettings::Without,
        FolderSettings::Use,
    ] {
        let mut open = open_of("/w");
        open.trust = trust;
        if trust == FolderSettings::Use {
            open.shown = vec![PathBuf::from("/w/.claude/settings.json")];
        }
        let drive = Drive::opened_with(open, super::open_tests::initialized(), settings());
        assert_eq!(hooks(&drive), [guard(), Value::Null], "{trust:?}");
    }
}

#[test]
fn what_came_later_is_kept_out_and_told_once() {
    let mut drive = Drive::new(open_of("/w"));
    let step = drive.line(&asks("a", Some("settings"), Some("skills")));
    assert_eq!((sent(&step), step.events), (vec![block("a")], Vec::new()));

    let mut drive = Drive::opened(open_of("/w"));
    let step = drive.line(&asks("b", Some("settings"), Some("user_settings")));
    assert_eq!((sent(&step), step.events), (vec![block("b")], Vec::new()));
    let step = drive.line(&asks("p", Some("settings"), Some("policy_settings")));
    assert_eq!((sent(&step), step.events), (vec![block("p")], Vec::new()));
    let step = drive.line(&asks("c", Some("settings"), Some("skills")));
    assert_eq!(sent(&step), [block("c")]);
    assert_eq!(step.events, [told("g1/n1")]);
    let step = drive.line(&asks("d", Some("settings"), Some("project_settings")));
    assert_eq!((sent(&step), step.events), (vec![block("d")], Vec::new()));

    let mut drive = Drive::opened(open_of("/w"));
    let step = drive.line(&asks("e", Some("settings"), None));
    assert_eq!(sent(&step), [block("e")]);
    assert_eq!(step.events, [told("g1/n1")]);
    drive.adapter = Claude.load(&drive.adapter.save()).expect("loads");
    let step = drive.line(&asks("f", Some("settings"), Some("skills")));
    assert_eq!((sent(&step), step.events), (vec![block("f")], Vec::new()));

    let mut again = open_of("/w");
    again.generation = 2;
    again.conversation = Some(Conversation {
        id: ID.into(),
        used: false,
    });
    let mut drive = Drive::opened(again);
    let step = drive.line(&asks("g", Some("settings"), Some("skills")));
    assert_eq!(step.events, [told("g2/n1")]);
}

#[test]
fn a_hook_that_is_not_ours_is_refused() {
    for callback in [Some("other"), None] {
        let mut drive = Drive::opened(open_of("/w"));
        let step = drive.line(&asks("a", callback, Some("skills")));
        let error = json!({"type": "control_response", "response": {"subtype": "error",
            "request_id": "a", "error": "Not supported by Devbox."}});
        assert_eq!(sent(&step), [error], "{callback:?}");
        let unknown = NoticeCode::UnknownRequest;
        let told = notice("g1/n1", NoticeLevel::Info, unknown, "hook_callback");
        assert_eq!(step.events, [told]);
    }
}

#[test]
fn a_conversation_that_was_left_is_not_answered() {
    let mut drive = Drive::opened(open_of("/w"));
    drive.line(&json!({"type": "assistant", "session_id": "another"}));
    let step = drive.line(&asks("a", Some("settings"), Some("skills")));
    assert_eq!((step.writes.len(), step.events), (0, Vec::new()));
}

/// The guard stays after `Close`, as long as the tool may ask.
#[test]
fn a_question_after_close_is_blocked_too() {
    let mut drive = Drive::opened(open_of("/w"));
    drive.input(Input::Close);
    let step = drive.line(&asks("a", Some("settings"), Some("skills")));
    assert_eq!(sent(&step), [block("a")]);
}

#[test]
fn the_recorded_folder_guard() {
    let replayed = replay("e88_folder_guard", None, &Play::default());
    let first = &replayed.writes[0].1["request"];
    assert_eq!(first["hooks"], guard());
    let wrote = |line: usize| -> Vec<Value> {
        let mine = replayed.writes.iter().filter(|(at, _)| *at == line);
        mine.map(|(_, sent)| sent["response"]["response"].clone())
            .collect()
    };
    let card = |line: usize| {
        replayed.at(line).iter().find_map(|event| match event {
            Event::Item(update) => match &update.body {
                ChatItemBody::Request(request) => Some(request.clone()),
                _ => None,
            },
            _ => None,
        })
    };
    assert!(card(20).is_some());
    assert!(matches!(replayed.at(21), [Event::RequestClosed { .. }]));
    for line in [23, 25, 42] {
        assert_eq!(wrote(line), [json!({"decision": "block"})], "{line}");
    }
    let Event::Item(update) = &replayed.at(23)[0] else {
        panic!("{:?}", replayed.at(23));
    };
    assert_eq!(update.key, "g1-t1/n1");
    let body = ChatItemBody::Notice {
        level: NoticeLevel::Info,
        code: NoticeCode::Tool,
        text: TOLD.into(),
    };
    assert_eq!(update.body, body);
    assert_eq!((replayed.at(25), replayed.at(42)), (&[][..], &[][..]));
    for line in [38, 66] {
        let asked = card(line).expect("asked again");
        assert!(asked.answers.contains(&ChatChoice::AllowChat), "{line}");
    }
    for line in [40, 68] {
        assert!(
            replayed.at(line).iter().any(|event| matches!(
                event,
                Event::Closed {
                    status: ItemStatus::Refused,
                    ..
                }
            )),
            "{line}: {:?}",
            replayed.at(line)
        );
    }
    for line in [51, 77] {
        assert!(
            replayed.at(line).iter().any(|event| matches!(
                event,
                Event::TurnEnded {
                    end: TurnEnd::Completed,
                    ..
                }
            )),
            "{line}: {:?}",
            replayed.at(line)
        );
    }
}
