//! Requests of Codex: the card of each and the line that answers it. `traces.rs` has the
//! recorded ones, `forms.rs` the forms and questions, `refused.rs` the ones that can only be refused.

mod forms;
mod refused;
mod reopen;
mod traces;

use super::open_tests::{Drive, open_of};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};

/// An open thread `t-1`.
fn drive() -> Drive {
    Drive::opened(open_of("/w"))
}

/// A request of the server, of turn `u` and item `c`.
fn ask(drive: &mut Drive, id: u64, method: &str, mut params: Value) -> Step {
    params["threadId"] = json!("t-1");
    params["turnId"] = json!("u");
    if params.get("itemId").is_none() {
        params["itemId"] = json!("c");
    }
    drive.line(&json!({"id": id, "method": method, "params": params}))
}

fn card(step: &Step) -> ChatRequest {
    let found = step.events.iter().find_map(|event| match event {
        Event::Item(update) => match &update.body {
            ChatItemBody::Request(request) => Some(request.as_ref().clone()),
            _ => None,
        },
        _ => None,
    });
    found.unwrap_or_else(|| panic!("no card in {:?}", step.events))
}

fn send(drive: &mut Drive, request: &str, answer: ChatAnswer) -> Step {
    drive.command(Command::Answer {
        request: request.into(),
        answer,
    })
}

fn choose(drive: &mut Drive, request: &str, choice: ChatChoice) -> Step {
    send(drive, request, ChatAnswer::Choice { choice })
}

fn fill(drive: &mut Drive, request: &str, values: &[(&str, &[&str])]) -> Step {
    let fields = values
        .iter()
        .map(|(name, values)| FieldAnswer {
            name: (*name).into(),
            values: values.iter().map(|value| (*value).into()).collect(),
        })
        .collect();
    send(drive, request, ChatAnswer::Fields { fields })
}

/// The line of the last write.
fn sent(drive: &Drive) -> &Value {
    drive.sent.last().expect("a write")
}

const COMMAND: &str = "item/commandExecution/requestApproval";
const FILES: &str = "item/fileChange/requestApproval";
const PERMISSIONS: &str = "item/permissions/requestApproval";
const ELICITATION: &str = "mcpServer/elicitation/request";
const INPUT: &str = "item/tool/requestUserInput";

fn file_item(drive: &mut Drive, changes: Value) {
    drive.line(&json!({"method": "item/started", "params": {
        "threadId": "t-1", "turnId": "u",
        "item": {"type": "fileChange", "id": "c", "status": "inProgress", "changes": changes},
    }}));
}

fn added(diff: &str) -> Value {
    json!([{"path": "/w/a", "kind": {"type": "add"}, "diff": diff}])
}

#[test]
fn a_command_is_asked_and_answered() {
    let all = [
        (ChatChoice::AllowOnce, "accept"),
        (ChatChoice::AllowChat, "acceptForSession"),
        (ChatChoice::Refuse, "decline"),
        (ChatChoice::RefuseAndStop, "cancel"),
    ];
    for (at, (choice, decision)) in all.into_iter().enumerate() {
        let mut drive = drive();
        let params = json!({"command": "ls", "cwd": "/w", "reason": "why"});
        let step = ask(&mut drive, at as u64, COMMAND, params);
        assert!(step.writes.is_empty());
        let request = ChatRequest {
            id: format!("g1-{at}"),
            requester: None,
            about: Some("u/c".into()),
            ask: ChatAsk::Permission {
                action: PermissionAction::Command,
                subject: "ls".into(),
                folder: Some("/w".into()),
                files: Vec::new(),
                reason: Some("why\n계속 허용하면 똑같은 명령을 다시 묻지 않습니다.".into()),
            },
            answers: all.iter().map(|(choice, _)| *choice).collect(),
            options: Vec::new(),
            complete: true,
            state: RequestState::Open,
        };
        assert_eq!(card(&step), request);
        choose(&mut drive, &request.id, choice);
        assert_eq!(
            sent(&drive),
            &json!({"id": at, "result": {"decision": decision}})
        );
    }
}

#[test]
fn only_the_listed_answers_are_offered() {
    let mut drive = drive();
    let params = json!({"command": "ls", "cwd": "/w", "availableDecisions": ["accept", "cancel"]});
    let step = ask(&mut drive, 0, COMMAND, params);
    use ChatChoice::{AllowOnce, Refuse, RefuseAndStop};
    assert_eq!(card(&step).answers, [AllowOnce, Refuse, RefuseAndStop]);
    // One that is not offered is not sent, whatever the daemon checked.
    let before = drive.sent.len();
    let step = choose(&mut drive, "g1-0", ChatChoice::AllowChat);
    assert_eq!(
        step.events,
        [Event::AnswerFailed {
            request: "g1-0".into()
        }]
    );
    assert_eq!(drive.sent.len(), before);
}

#[test]
fn a_command_that_reaches_the_network_names_the_host() {
    let mut drive = drive();
    let params = json!({"command": "curl x", "cwd": "/w",
        "networkApprovalContext": {"protocol": "https", "host": "example.com"}});
    let request = card(&ask(&mut drive, 0, COMMAND, params));
    let ChatAsk::Permission {
        action, subject, ..
    } = request.ask
    else {
        panic!("{request:?}");
    };
    assert_eq!(action, PermissionAction::Access);
    assert_eq!(subject, "https example.com\ncurl x");
    assert!(request.complete);
}

#[test]
fn files_are_asked_with_the_changes_of_their_item() {
    let mut drive = drive();
    file_item(&mut drive, added("x\n"));
    let step = ask(
        &mut drive,
        3,
        FILES,
        json!({"reason": null, "grantRoot": null}),
    );
    let request = card(&step);
    assert_eq!(
        request.ask,
        ChatAsk::Permission {
            action: PermissionAction::Files,
            subject: String::new(),
            folder: None,
            files: vec![ChatFile {
                path: "/w/a".into(),
                change: ChatFileChange::Add,
                diff: "@@ -0,0 +1,1 @@\n+x\n".into(),
                left_out: 0,
            }],
            reason: Some("계속 허용하면 같은 파일의 변경을 다시 묻지 않습니다.".into()),
        }
    );
    assert!(request.complete);
    assert_eq!(request.answers.len(), 4);
    choose(&mut drive, "g1-3", ChatChoice::AllowChat);
    let result = json!({"decision": "acceptForSession"});
    assert_eq!(sent(&drive), &json!({"id": 3, "result": result}));
}

#[test]
fn permissions_are_shown_whole_and_granted_for_the_turn() {
    let permissions = json!({"network": {"enabled": true}, "fileSystem": null});
    for (choice, result) in [
        (
            ChatChoice::AllowOnce,
            json!({"permissions": permissions, "scope": "turn"}),
        ),
        (
            ChatChoice::Refuse,
            json!({"permissions": {}, "scope": "turn"}),
        ),
    ] {
        let mut drive = drive();
        let params = json!({"cwd": "/w", "reason": "need it", "permissions": permissions});
        let request = card(&ask(&mut drive, 0, PERMISSIONS, params));
        let subject = "{\n  \"fileSystem\": null,\n  \"network\": {\n    \"enabled\": true\n  }\n}";
        assert_eq!(
            request.ask,
            ChatAsk::Permission {
                action: PermissionAction::Access,
                subject: subject.into(),
                folder: Some("/w".into()),
                files: Vec::new(),
                reason: Some("need it".into()),
            }
        );
        assert_eq!(request.answers, [ChatChoice::AllowOnce, ChatChoice::Refuse]);
        choose(&mut drive, "g1-0", choice);
        assert_eq!(sent(&drive), &json!({"id": 0, "result": result}));
    }
}

#[test]
fn an_mcp_tool_is_asked_as_a_permission() {
    for (choice, result) in [
        (
            ChatChoice::AllowOnce,
            json!({"action": "accept", "content": {}, "_meta": null}),
        ),
        (
            ChatChoice::Refuse,
            json!({"action": "decline", "content": null, "_meta": null}),
        ),
    ] {
        let mut drive = drive();
        let params = json!({"serverName": "s", "mode": "form", "message": "Allow?",
            "requestedSchema": {"type": "object", "properties": {}},
            "_meta": {"codex_approval_kind": "mcp_tool_call", "persist": ["always"],
                "tool_name": "t", "tool_params": {"path": "/x"}}});
        let request = card(&ask(&mut drive, 0, ELICITATION, params));
        assert_eq!(
            request.ask,
            ChatAsk::Permission {
                action: PermissionAction::Tool,
                subject: "s · t\n{\n  \"path\": \"/x\"\n}".into(),
                folder: None,
                files: Vec::new(),
                reason: Some("Allow?".into()),
            }
        );
        assert_eq!(request.answers, [ChatChoice::AllowOnce, ChatChoice::Refuse]);
        assert!(request.complete);
        choose(&mut drive, "g1-0", choice);
        assert_eq!(sent(&drive), &json!({"id": 0, "result": result}));
    }
}

fn form(properties: Value) -> Value {
    json!({"serverName": "s", "mode": "form", "message": "Fill in", "_meta": null,
        "requestedSchema": {"type": "object", "properties": properties, "required": ["a"]}})
}

fn input() -> Value {
    json!({"questions": [
        {"id": "q1", "header": "Pick", "question": "Red or blue?", "isOther": true,
            "isSecret": false, "options": [{"label": "Red", "description": "r"}]},
        {"id": "q2", "header": "Key", "question": "Token?", "isSecret": true, "options": null},
    ]})
}

#[test]
fn what_could_reorder_or_hide_is_written_out() {
    let mut drive = drive();
    let params = json!({"command": "rm\u{202e}", "cwd": "/w"});
    let request = card(&ask(&mut drive, 0, COMMAND, params));
    let ChatAsk::Permission { subject, .. } = request.ask else {
        panic!("{request:?}");
    };
    assert_eq!(subject, "rm\\u{202e}");

    file_item(&mut drive, added("\u{1b}[8mrm\n"));
    let request = card(&ask(&mut drive, 1, FILES, json!({})));
    let ChatAsk::Permission { files, .. } = request.ask else {
        panic!("{request:?}");
    };
    assert_eq!(files[0].diff, "@@ -0,0 +1,1 @@\n+\\u{1b}[8mrm\n");

    // A last line that does not end is not drawn like one that does.
    let gone = json!([{"path": "/w/a", "kind": {"type": "delete"}, "diff": "x"}]);
    for (at, (changes, line)) in [
        (added("x"), "@@ -0,0 +1,1 @@\n+x\n"),
        (gone, "@@ -1,1 +0,0 @@\n-x\n"),
    ]
    .into_iter()
    .enumerate()
    {
        file_item(&mut drive, changes);
        let request = card(&ask(&mut drive, 2 + at as u64, FILES, json!({})));
        let ChatAsk::Permission { files, .. } = request.ask else {
            panic!("{request:?}");
        };
        let marked = format!("{line}\\ No newline at end of text\n");
        assert_eq!(files[0].diff, marked);
    }
}

#[test]
fn new_changes_ask_again_under_the_same_key() {
    let mut drive = drive();
    file_item(&mut drive, added("x\n"));
    let first = card(&ask(&mut drive, 0, FILES, json!({})));
    let step = drive.line(
        &json!({"method": "item/fileChange/patchUpdated", "params": {
            "threadId": "t-1", "turnId": "u", "itemId": "c", "changes": added("rm -rf\n"),
        }}),
    );
    let [Event::Item(item), Event::Item(_)] = &step.events[..] else {
        panic!("{:?}", step.events);
    };
    assert_eq!(item.key, "u/c");
    assert!(item.open && matches!(item.body, ChatItemBody::Files { .. }));
    let again = card(&step);
    assert_eq!(again.id, first.id);
    assert_ne!(again.shown(), first.shown());
    let ChatAsk::Permission { files, .. } = &again.ask else {
        panic!("{again:?}");
    };
    assert_eq!(files[0].diff, "@@ -0,0 +1,1 @@\n+rm -rf\n");

    // Once answered it is not shown anew.
    choose(&mut drive, "g1-0", ChatChoice::Refuse);
    let step = drive.line(
        &json!({"method": "item/fileChange/patchUpdated", "params": {
            "threadId": "t-1", "turnId": "u", "itemId": "c", "changes": added("y\n"),
        }}),
    );
    assert_eq!(step.events.len(), 1);
}

#[test]
fn an_item_that_comes_again_or_late_asks_again() {
    let mut drive = drive();
    let first = card(&ask(&mut drive, 0, FILES, json!({})));
    assert!(!first.complete);
    for (diff, earlier) in [("x\n", first), ("y\n", ChatRequest::default())] {
        let step = drive.line(&json!({"method": "item/started", "params": {
            "threadId": "t-1", "turnId": "u",
            "item": {"type": "fileChange", "id": "c", "status": "inProgress",
                "changes": added(diff)},
        }}));
        let again = card(&step);
        assert_eq!(again.id, "g1-0");
        assert!(again.complete);
        assert_ne!(again.shown(), earlier.shown());
        let ChatAsk::Permission { files, .. } = &again.ask else {
            panic!("{again:?}");
        };
        assert!(
            files[0].diff.ends_with(&format!("+{diff}")),
            "{}",
            files[0].diff
        );
    }
}

#[test]
fn what_is_kept_of_a_request_is_bounded() {
    let big = "p".repeat(1024 * 1024);
    let mut drive = drive();
    let params = json!({"cwd": "/w", "permissions": {"fileSystem": {"write": [big]}}});
    ask(&mut drive, 0, PERMISSIONS, params);
    ask(
        &mut drive,
        1,
        ELICITATION,
        form(json!({"a": {"type": "string", "title": big}})),
    );
    let params = json!({"questions": [{"id": big, "question": "q"}]});
    ask(&mut drive, 2, INPUT, params);
    file_item(&mut drive, added("x\n"));
    let step = ask(&mut drive, 3, FILES, json!({"reason": big}));
    let ChatAsk::Permission { reason, .. } = card(&step).ask else {
        panic!("{step:?}");
    };
    // A card that was cut offers no "for this chat", so it says nothing of it.
    let reason = reason.unwrap_or_default();
    assert!(!reason.contains("계속 허용하면"));
    let state = drive.adapter.save().state;
    assert!(state.len() < 256 * 1024, "{}", state.len());

    // A cut reason stays cut when the card is made again.
    let step = drive.line(
        &json!({"method": "item/fileChange/patchUpdated", "params": {
            "threadId": "t-1", "turnId": "u", "itemId": "c", "changes": added("y\n"),
        }}),
    );
    assert!(!card(&step).complete);

    // An id too large to keep gets no card.
    for id in [json!("i".repeat(1000)), json!({"a": 1}), json!(1.5)] {
        let step = drive.line(&json!({"id": id, "method": COMMAND,
            "params": {"threadId": "t-1", "command": "ls"}}));
        assert_eq!(sent(&drive)["error"]["code"], -32601);
        assert_eq!(sent(&drive)["id"], id);
        assert!(matches!(&step.events[..], [Event::Item(n)] if !n.open));
    }
}

#[test]
fn only_codex_closes_a_request_and_a_closed_one_gets_no_answer() {
    let mut drive = drive();
    ask(
        &mut drive,
        7,
        COMMAND,
        json!({"command": "ls", "cwd": "/w"}),
    );
    // The id of a request is the server's own: a string goes back as a string.
    drive.line(&json!({"id": "a", "method": COMMAND,
        "params": {"threadId": "other", "command": "ls", "cwd": "/w"}}));
    choose(&mut drive, "g1-a", ChatChoice::Refuse);
    assert_eq!(sent(&drive)["id"], "a");
    let step = choose(&mut drive, "g1-7", ChatChoice::AllowOnce);
    assert!(step.events.is_empty());
    let step = choose(&mut drive, "g1-7", ChatChoice::AllowOnce);
    assert!(step.writes.is_empty() && step.events.is_empty());

    // Also a request of a subagent's thread.
    for (id, thread) in [(json!(7), "t-1"), (json!("a"), "other")] {
        let step = drive.line(&json!({"method": "serverRequest/resolved",
            "params": {"threadId": thread, "requestId": id}}));
        let key = id.as_str().map_or_else(|| id.to_string(), str::to_owned);
        let request = format!("g1-{key}");
        assert_eq!(step.events, [Event::RequestClosed { request }]);
    }
    let step = choose(&mut drive, "g1-7", ChatChoice::AllowOnce);
    assert!(step.writes.is_empty() && step.events.is_empty());
}

#[test]
fn an_answer_that_was_not_written_can_be_given_again() {
    let mut drive = drive();
    ask(
        &mut drive,
        0,
        COMMAND,
        json!({"command": "ls", "cwd": "/w"}),
    );
    let step = drive.unconfirmed(Input::Do(Command::Answer {
        request: "g1-0".into(),
        answer: ChatAnswer::Choice {
            choice: ChatChoice::AllowOnce,
        },
    }));
    let step = drive.input(Input::NotWritten(step.writes[0].id));
    let failed = Event::AnswerFailed {
        request: "g1-0".into(),
    };
    assert_eq!(step.events, std::slice::from_ref(&failed));
    let step = choose(&mut drive, "g1-0", ChatChoice::Refuse);
    assert_eq!(step.writes.len(), 1);

    // Nothing is written once the input is closed.
    ask(
        &mut drive,
        1,
        COMMAND,
        json!({"command": "ls", "cwd": "/w"}),
    );
    drive.input(Input::Close);
    let step = choose(&mut drive, "g1-1", ChatChoice::Refuse);
    assert!(step.writes.is_empty());
    assert_eq!(
        step.events,
        [Event::AnswerFailed {
            request: "g1-1".into()
        }]
    );
}

#[test]
fn an_open_request_is_answered_after_a_load_and_an_earlier_state_loads() {
    let mut drive = drive();
    file_item(&mut drive, added("x\n"));
    ask(&mut drive, 0, FILES, json!({}));
    ask(&mut drive, 1, INPUT, input());
    let saved = drive.adapter.save();
    drive.adapter = super::Codex.load(&saved).expect("loads");
    choose(&mut drive, "g1-0", ChatChoice::AllowOnce);
    assert_eq!(sent(&drive)["result"]["decision"], "accept");

    let state: Value = serde_json::from_str(&saved.state).expect("JSON");
    let load = |state: &Value| {
        super::Codex.load(&Saved {
            version: saved.version,
            state: state.to_string(),
        })
    };
    let at = [
        "/requests/g1-0",
        "/requests/g1-0/reply/value",
        "/requests/g1-1",
        "/items/u~1c",
        "/items/u~1c/changes",
    ];
    for pointer in at.into_iter().chain([""]) {
        let object = state.pointer(pointer).expect("there").as_object();
        for key in object.expect("an object").keys() {
            if key == "type" || pointer.is_empty() && key != "requests" {
                continue;
            }
            let mut state = state.clone();
            let object = state.pointer_mut(pointer).expect("there");
            object.as_object_mut().expect("an object").remove(key);
            assert!(load(&state).is_some(), "{pointer}/{key}");
        }
    }
}

#[test]
fn a_network_request_is_not_allowed_for_the_chat() {
    let mut drive = drive();
    let network = json!({"protocol": "https", "host": "example.com"});
    let params = json!({"command": "curl", "cwd": "/w", "networkApprovalContext": network});
    let step = ask(&mut drive, 0, COMMAND, params);
    let card = card(&step);
    assert!(card.complete);
    assert_eq!(
        card.answers,
        [
            ChatChoice::AllowOnce,
            ChatChoice::Refuse,
            ChatChoice::RefuseAndStop
        ]
    );
    let ChatAsk::Permission { reason, .. } = card.ask else {
        panic!("{step:?}");
    };
    assert_eq!(reason, None);
}
