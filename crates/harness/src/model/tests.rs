//! The wire form of every type. Limits, text and answers have their own files.

mod answers;
mod limits;
mod plan_progress;
mod text;

use crate::model::*;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::fmt::Debug;

pub(super) const KIB: usize = 1024;

/// The value goes out as exactly this JSON and comes back the same.
fn wire<T: Serialize + DeserializeOwned + PartialEq + Debug>(value: T, expected: Value) {
    assert_eq!(serde_json::to_value(&value).expect("serialize"), expected);
    assert_eq!(
        serde_json::from_value::<T>(expected).expect("deserialize"),
        value
    );
}

fn words<T: Serialize + DeserializeOwned + PartialEq + Debug>(table: Vec<(T, &str)>) {
    for (value, word) in table {
        wire(value, json!(word));
    }
}

pub(super) fn output(text: &str) -> ChatOutput {
    ChatOutput {
        text: text.into(),
        left_out: 0,
    }
}

pub(super) fn file(path: &str, diff: String) -> ChatFile {
    ChatFile {
        path: path.into(),
        change: ChatFileChange::Edit,
        diff,
        left_out: 0,
    }
}

pub(super) fn field(name: &str, kind: FieldKind) -> ChatField {
    ChatField {
        name: name.into(),
        label: name.into(),
        kind,
        ..ChatField::default()
    }
}

pub(super) fn option(value: &str) -> FieldOption {
    FieldOption {
        value: value.into(),
        label: value.into(),
        description: None,
    }
}

pub(super) fn permission(files: Vec<ChatFile>) -> ChatRequest {
    ChatRequest {
        id: "r1".into(),
        requester: None,
        about: Some("i1".into()),
        ask: ChatAsk::Permission {
            action: PermissionAction::Files,
            subject: "edit".into(),
            folder: Some("/w".into()),
            files,
            reason: None,
        },
        answers: vec![
            ChatChoice::AllowOnce,
            ChatChoice::AllowChat,
            ChatChoice::Refuse,
        ],
        options: Vec::new(),
        complete: true,
        state: RequestState::Open,
    }
}

pub(super) fn question(fields: Vec<ChatField>) -> ChatRequest {
    ChatRequest {
        ask: ChatAsk::Question {
            asker: None,
            text: "which?".into(),
            fields,
        },
        answers: vec![ChatChoice::Refuse],
        ..permission(Vec::new())
    }
}

#[test]
fn unit_values_are_one_word() {
    use ItemStatus::*;
    words(vec![
        (Running, "running"),
        (Done, "done"),
        (Failed, "failed"),
        (Refused, "refused"),
        (Stopped, "stopped"),
    ]);
    words(vec![
        (NoticeLevel::Info, "info"),
        (NoticeLevel::Warning, "warning"),
        (NoticeLevel::Error, "error"),
    ]);
    use NoticeCode as N;
    words(vec![
        (N::Tool, "tool"),
        (N::NewConversation, "newConversation"),
        (N::StartedByTool, "startedByTool"),
        (N::ToolEnded, "toolEnded"),
        (N::OutputLost, "outputLost"),
        (N::LineTooLong, "lineTooLong"),
        (N::UnknownRequest, "unknownRequest"),
        (N::TurnFailed, "turnFailed"),
        (N::Retrying, "retrying"),
        (N::EndedQuietly, "endedQuietly"),
        (N::RequestLost, "requestLost"),
        (N::InterruptFailed, "interruptFailed"),
        (N::TurnStopped, "turnStopped"),
        (N::CompactFailed, "compactFailed"),
        (N::DelegationOff, "delegationOff"),
        (N::DelegationVersion, "delegationVersion"),
        (N::AskerRefused, "askerRefused"),
        (N::IdleStopOff, "idleStopOff"),
    ]);
    use PermissionAction as A;
    words(vec![
        (A::Command, "command"),
        (A::Files, "files"),
        (A::Access, "access"),
        (A::Tool, "tool"),
    ]);
    use ChatChoice as C;
    words(vec![
        (C::AllowOnce, "allowOnce"),
        (C::AllowChat, "allowChat"),
        (C::Refuse, "refuse"),
        (C::RefuseAndStop, "refuseAndStop"),
        (C::Accept, "accept"),
    ]);
    use FieldKind as F;
    words(vec![
        (F::One, "one"),
        (F::Many, "many"),
        (F::Text, "text"),
        (F::Number, "number"),
        (F::Date, "date"),
    ]);
    words(vec![
        (SettingKey::Model, "model"),
        (SettingKey::Effort, "effort"),
        (SettingKey::Permission, "permission"),
    ]);
    use Applies as P;
    words(vec![
        (P::WithInstruction, "withInstruction"),
        (P::ByItself, "byItself"),
        (P::Reopen, "reopen"),
    ]);
}

#[test]
fn every_item_body_has_its_kind_and_comes_back() {
    let done = ItemStatus::Done;
    let out = json!({"text": "o", "leftOut": 0});
    let table = [
        (
            ChatItemBody::User {
                text: "t".into(),
                instruction: Some("n1".into()),
                images: vec![],
            },
            json!({"kind": "user", "text": "t", "instruction": "n1"}),
        ),
        (
            ChatItemBody::Answer {
                text: "a".into(),
                questions: Vec::new(),
            },
            json!({"kind": "answer", "text": "a", "questions": []}),
        ),
        (
            ChatItemBody::Thinking { text: "h".into() },
            json!({"kind": "thinking", "text": "h"}),
        ),
        (
            ChatItemBody::Command {
                command: "ls".into(),
                folder: Some("/w".into()),
                output: output("o"),
                exit_code: Some(1),
                status: done,
            },
            json!({"kind": "command", "command": "ls", "folder": "/w", "output": out, "exitCode": 1, "status": "done"}),
        ),
        (
            ChatItemBody::Files {
                files: vec![ChatFile {
                    path: "a".into(),
                    change: ChatFileChange::Move { to: "b".into() },
                    diff: "d".into(),
                    left_out: 3,
                }],
                more: 2,
                status: done,
            },
            json!({"kind": "files", "files": [{"path": "a", "change": {"type": "move", "to": "b"}, "diff": "d", "leftOut": 3}], "more": 2, "status": "done"}),
        ),
        (
            ChatItemBody::Tool {
                name: "n".into(),
                server: Some("s".into()),
                input: "i".into(),
                output: output("o"),
                status: done,
            },
            json!({"kind": "tool", "name": "n", "server": "s", "input": "i", "output": out, "status": "done"}),
        ),
        (
            ChatItemBody::Plan {
                text: "p".into(),
                steps: None,
            },
            json!({"kind": "plan", "text": "p"}),
        ),
        (
            ChatItemBody::Request(Box::new(permission(Vec::new()))),
            json!({"kind": "request", "id": "r1", "about": "i1",
                "ask": {"type": "permission", "action": "files", "subject": "edit", "folder": "/w", "files": []},
                "answers": ["allowOnce", "allowChat", "refuse"], "complete": true, "state": {"type": "open"}}),
        ),
        (
            ChatItemBody::Compaction { status: done },
            json!({"kind": "compaction", "status": "done"}),
        ),
        (
            ChatItemBody::Notice {
                level: NoticeLevel::Warning,
                code: NoticeCode::Retrying,
                text: "x".into(),
            },
            json!({"kind": "notice", "level": "warning", "code": "retrying", "text": "x"}),
        ),
        (
            ChatItemBody::Preparation {
                output: output("o"),
                exit_code: Some(0),
                status: done,
            },
            json!({"kind": "preparation", "output": out, "exitCode": 0, "status": "done"}),
        ),
        (
            ChatItemBody::Hidden { name: "x/y".into() },
            json!({"kind": "hidden", "name": "x/y"}),
        ),
    ];
    for (body, expected) in table {
        assert_eq!(expected["kind"], body.kind());
        wire(body, expected);
    }
    wire(ChatFileChange::Edit, json!({"type": "edit"}));
    for change in [
        (ChatFileChange::Add, "add"),
        (ChatFileChange::Delete, "delete"),
        (ChatFileChange::Write, "write"),
    ] {
        wire(change.0, json!({"type": change.1}));
    }
}

#[test]
fn request_item_with_requester_keeps_the_flat_wire_shape() {
    let mut request = permission(Vec::new());
    request.requester = Some("worker".into());
    wire(
        ChatItemBody::Request(Box::new(request)),
        json!({"kind": "request", "id": "r1", "about": "i1", "requester": "worker",
            "ask": {"type": "permission", "action": "files", "subject": "edit", "folder": "/w", "files": []},
            "answers": ["allowOnce", "allowChat", "refuse"], "complete": true, "state": {"type": "open"}}),
    );
}

#[test]
fn requests_and_answers_come_back() {
    let answer = ChatAnswer::Choice {
        choice: ChatChoice::Refuse,
    };
    let sent = json!({"type": "choice", "choice": "refuse"});
    wire(answer.clone(), sent.clone());
    wire(
        ChatAnswer::Fields {
            fields: vec![FieldAnswer {
                name: "n".into(),
                values: vec!["v".into()],
            }],
        },
        json!({"type": "fields", "fields": [{"name": "n", "values": ["v"]}]}),
    );
    wire(
        RequestState::Answering {
            answer: answer.clone(),
        },
        json!({"type": "answering", "answer": sent}),
    );
    wire(
        RequestState::Answered { answer },
        json!({"type": "answered", "answer": sent}),
    );
    wire(RequestState::Gone, json!({"type": "gone"}));
    let asked = ChatField {
        options: vec![FieldOption {
            value: "v".into(),
            label: "l".into(),
            description: Some("d".into()),
        }],
        preset: vec!["v".into()],
        required: true,
        other: true,
        secret: true,
        ..field("n", FieldKind::Many)
    };
    wire(
        ChatAsk::Question {
            asker: None,
            text: "q".into(),
            fields: vec![asked],
        },
        json!({"type": "question", "text": "q", "fields": [{"name": "n", "label": "n", "kind": "many",
            "options": [{"value": "v", "label": "l", "description": "d"}], "preset": ["v"],
            "required": true, "other": true, "secret": true}]}),
    );
    // Said only where it is so: a card without one is named by what it always was.
    let lines = ChatField {
        multiline: true,
        ..field("n", FieldKind::Text)
    };
    wire(
        lines,
        json!({"name": "n", "label": "n", "kind": "text", "options": [], "preset": [],
            "required": false, "other": false, "secret": false, "multiline": true}),
    );
}

#[test]
fn settings_come_back() {
    wire(ChosenSettings::default(), json!({}));
    wire(
        ChosenSettings {
            model: Some("m".into()),
            effort: Some("e".into()),
            permission: Some("p".into()),
        },
        json!({"model": "m", "effort": "e", "permission": "p"}),
    );
    wire(
        ReportedSettings {
            permission: Some(ReportedPermission {
                value: None,
                detail: "d".into(),
            }),
            ..ReportedSettings::default()
        },
        json!({"permission": {"detail": "d"}}),
    );
    wire(
        PermissionChoice {
            value: "v".into(),
            label: "l".into(),
            note: "n".into(),
        },
        json!({"value": "v", "label": "l", "note": "n"}),
    );
    wire(
        ChatModel {
            value: "v".into(),
            label: "l".into(),
            efforts: vec!["low".into()],
            default_effort: Some("low".into()),
            is_default: true,
        },
        json!({"value": "v", "label": "l", "efforts": ["low"], "defaultEffort": "low", "isDefault": true}),
    );
}

#[test]
fn stored_values_ignore_unknown_fields_and_default_missing_ones() {
    let body: ChatItemBody =
        serde_json::from_value(json!({"kind": "command", "later": 1})).expect("read");
    let ChatItemBody::Command {
        command,
        output,
        exit_code,
        status,
        ..
    } = body
    else {
        panic!("not a command");
    };
    assert_eq!(
        (command.as_str(), output, exit_code, status),
        ("", ChatOutput::default(), None, ItemStatus::Stopped)
    );
    // A request that lost parts of itself can only be refused, and is not waiting any more.
    let request: ChatRequest =
        serde_json::from_value(json!({"id": "r", "later": {}})).expect("read");
    assert!(!request.complete);
    assert_eq!(request.state, RequestState::Gone);
}

#[test]
fn a_report_settles_only_what_was_asked() {
    use SettingKey::{Effort, Model, Permission};
    let permission = |value: Option<&str>| {
        Some(ReportedPermission {
            value: value.map(str::to_owned),
            // Only the value counts.
            detail: "a".into(),
        })
    };
    let said = |key, value: &str| {
        let mut said = ReportedSettings::default();
        match key {
            Model => said.model = Some(value.into()),
            Effort => said.effort = Some(value.into()),
            Permission => said.permission = permission(Some(value)),
        }
        said
    };
    let silent = ReportedSettings::default();
    for key in [Model, Effort, Permission] {
        assert!(said(key, "a").settles(key, Some("a")), "{key:?}");
        assert!(!said(key, "b").settles(key, Some("a")), "{key:?}");
        assert!(!silent.settles(key, Some("a")), "{key:?}");
        assert!(said(key, "b").settles(key, None), "{key:?}");
        assert!(!silent.settles(key, None), "{key:?}");
        for other in [Model, Effort, Permission] {
            let told = said(other, "a").settles(key, None);
            assert_eq!(told, other == key, "{key:?} {other:?}");
        }
    }
    // The tool's own permission need not be one of our choices.
    let own = ReportedSettings {
        permission: permission(None),
        ..ReportedSettings::default()
    };
    assert!(own.settles(Permission, None));
    assert!(!own.settles(Permission, Some("a")));
}
