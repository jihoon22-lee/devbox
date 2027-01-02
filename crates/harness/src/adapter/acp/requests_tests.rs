//! Approvals, against the recorded traces and made-up lines.

mod cards;
mod made;
mod own;
mod recorded;

use super::Part;
use super::open_tests::Talk;
use super::plain::Plain;
use super::replay::{ANTIGRAVITY, OPENCODE, Traced, replay};
use super::turn_tests::{asked, ended, update};
use crate::adapter::antigravity::Antigravity;
use crate::adapter::opencode::OpenCode;
use crate::adapter::*;
use crate::model::{
    ChatAnswer, ChatAsk, ChatChoice, ChatItemBody, ChatRequest, FieldAnswer, ItemStatus,
    PermissionAction,
};
use serde_json::{Value, json};

use ChatChoice::{AllowOnce, Refuse, RefuseAndStop};

fn options() -> Value {
    json!([
        {"optionId": "once", "kind": "allow_once"},
        {"optionId": "always", "kind": "allow_always"},
        {"optionId": "no", "kind": "reject_once"},
    ])
}

/// A `session/request_permission` of the conversation.
fn permission(id: Value, call: Value, options: Value) -> Value {
    let params = json!({"sessionId": "n1", "toolCall": call, "options": options});
    json!({"id": id, "method": "session/request_permission", "params": params})
}

fn shell(id: &str, command: &str) -> Value {
    json!({"toolCallId": id, "name": "shell", "rawInput": {"command": command}})
}

/// Asks with the usual options.
fn ask(talk: &mut Talk, id: u64, call: Value) -> Step {
    talk.line(&permission(json!(id), call, options()))
}

/// The card among `events`.
fn card(events: &[Event]) -> ChatRequest {
    let mut cards = events.iter().filter_map(|event| match event {
        Event::Item(item) => match &item.body {
            ChatItemBody::Request(request) => Some(request.as_ref().clone()),
            _ => None,
        },
        _ => None,
    });
    let card = cards.next().expect("a card");
    assert_eq!(cards.next(), None, "{events:?}");
    card
}

/// Action, subject, folder and reason of an approval.
fn parts(card: &ChatRequest) -> (PermissionAction, &str, Option<&str>, Option<&str>) {
    match &card.ask {
        ChatAsk::Permission {
            action,
            subject,
            folder,
            reason,
            ..
        } => (*action, subject, folder.as_deref(), reason.as_deref()),
        ask => panic!("an approval: {ask:?}"),
    }
}

fn answer(request: &str, choice: ChatChoice) -> Input<'static> {
    Input::Do(Command::Answer {
        request: request.into(),
        answer: ChatAnswer::Choice { choice },
    })
}

fn closed_request(request: &str) -> Event {
    Event::RequestClosed {
        request: request.into(),
    }
}

fn failed_answer(request: &str) -> Event {
    Event::AnswerFailed {
        request: request.into(),
    }
}

/// The lines written by a step.
fn sent(step: &Step) -> Vec<Value> {
    super::replay::written(step)
}

fn selected(id: u64, option: &str) -> Value {
    let outcome = json!({"outcome": "selected", "optionId": option});
    json!({"jsonrpc": "2.0", "id": id, "result": {"outcome": outcome}})
}

fn cancelled(id: u64) -> Value {
    let outcome = json!({"outcome": "cancelled"});
    json!({"jsonrpc": "2.0", "id": id, "result": {"outcome": outcome}})
}

/// What one event says, as far as the table of the plan does. `None` for what it leaves out.
fn told(event: &Event) -> Option<String> {
    Some(match event {
        Event::Item(item) => match &item.body {
            ChatItemBody::Request(card) => {
                let ChatAsk::Permission {
                    action,
                    subject,
                    files,
                    reason,
                    ..
                } = &card.ask
                else {
                    panic!("an approval");
                };
                let mut said = format!("{} {action:?} {:?}", card.id, card.answers);
                if !subject.is_empty() {
                    said += &format!(" {subject:?}");
                }
                for file in files {
                    said += &format!(" {:?} {} {:?}", file.change, file.path, file.diff);
                }
                if let Some(reason) = reason {
                    said += &format!(" reason {reason:?}");
                }
                if let Some(about) = &card.about {
                    said += &format!(" about {about}");
                }
                assert!(card.complete, "{said}");
                said
            }
            ChatItemBody::Command {
                command,
                status,
                output,
                exit_code,
                ..
            } => match status {
                ItemStatus::Running => format!("Command {command:?}"),
                _ => format!(
                    "Command {status:?} {command:?} {:?} {exit_code:?}",
                    output.text
                ),
            },
            ChatItemBody::Files { files, status, .. } => {
                let mut said = format!("Files {status:?}");
                for file in files {
                    said += &format!(" {:?} {} {:?}", file.change, file.path, file.diff);
                }
                said
            }
            ChatItemBody::Tool {
                name,
                server,
                status,
                output,
                ..
            } => format!(
                "Tool {status:?} {name} {} {:?}",
                server.as_deref().unwrap_or("-"),
                output.text
            ),
            ChatItemBody::Notice { code, text, .. } => {
                format!("{code:?} {text} turn {:?}", item.turn)
            }
            _ => return None,
        },
        Event::RequestClosed { request } => format!("closed {request}"),
        Event::Features(features) => format!("steer {}", features.steer),
        Event::TurnEnded { end, .. } => format!("end {end:?}"),
        Event::Tokens(count) => format!(
            "tokens {} {} {} {}",
            count.input, count.output, count.cache_read, count.cache_write
        ),
        Event::Accepted { .. } => "Accepted".into(),
        _ => return None,
    })
}
