//! Tool calls and plans, against the recorded traces and made-up lines.

mod ends;
mod made;
mod plan_progress;
mod recorded;

use super::Part;
use super::plain::Plain;
use super::replay::{ANTIGRAVITY, OPENCODE, Traced, replay};
use super::turn_tests::{accepted, answer, asked, closed, ended, item, said, tokens, update};
use crate::adapter::antigravity::Antigravity;
use crate::adapter::opencode::OpenCode;
use crate::adapter::*;
use crate::model::{ChatFile, ChatFileChange, ChatItemBody, ChatOutput, ItemStatus};
use serde_json::{Value, json};

use ItemStatus::{Done, Failed, Running, Stopped};

fn output(text: &str) -> ChatOutput {
    ChatOutput {
        text: text.into(),
        left_out: 0,
    }
}

fn command(line: &str, folder: Option<&str>, status: ItemStatus) -> ChatItemBody {
    ChatItemBody::Command {
        command: line.into(),
        folder: folder.map(str::to_owned),
        output: ChatOutput::default(),
        exit_code: None,
        status,
    }
}

fn finished(line: &str, said: &str, code: Option<i32>, status: ItemStatus) -> ChatItemBody {
    ChatItemBody::Command {
        command: line.into(),
        folder: None,
        output: output(said),
        exit_code: code,
        status,
    }
}

fn tool_body(name: &str, input: &str, said: &str, status: ItemStatus) -> ChatItemBody {
    ChatItemBody::Tool {
        name: name.into(),
        server: None,
        input: input.into(),
        output: output(said),
        status,
    }
}

fn file(path: &str, change: ChatFileChange, diff: &str) -> ChatFile {
    ChatFile {
        path: path.into(),
        change,
        diff: diff.into(),
        left_out: 0,
    }
}

fn files(files: Vec<ChatFile>, status: ItemStatus) -> ChatItemBody {
    ChatItemBody::Files {
        files,
        more: 0,
        status,
    }
}

fn plan(text: &str) -> ChatItemBody {
    ChatItemBody::Plan {
        text: text.into(),
        steps: None,
    }
}

/// A `tool_call` that is under way.
fn call(id: &str, name: &str, input: Value) -> Value {
    json!({
        "sessionUpdate": "tool_call",
        "toolCallId": id,
        "name": name,
        "title": "title",
        "status": "in_progress",
        "rawInput": input,
    })
}

/// A `tool_call_update` with the fields of `more`.
fn then(id: &str, status: &str, more: Value) -> Value {
    let mut line = json!({
        "sessionUpdate": "tool_call_update",
        "toolCallId": id,
        "status": status,
    });
    for (name, value) in more.as_object().into_iter().flatten() {
        line[name] = value.clone();
    }
    line
}

fn said_by_it(text: &str) -> Value {
    json!({"type": "content", "content": {"type": "text", "text": text}})
}

/// The body of the one item among `events`.
fn body(events: &[Event]) -> ChatItemBody {
    let mut items = events.iter().filter_map(|event| match event {
        Event::Item(item) => Some(item.body.clone()),
        _ => None,
    });
    let body = items.next().expect("an item");
    assert_eq!(items.next(), None, "{events:?}");
    body
}
