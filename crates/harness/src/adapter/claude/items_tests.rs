//! Answers, thinking and tool calls as items, on recorded traces and on lines made by hand.

mod blocks;
mod results;
mod text;

use super::open_tests::{Drive, ID, open_of};
use super::replay::{Play, Replay, replay, trace, traces_folder};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};

/// The items, pieces and closings of a line.
fn items(replay: &Replay, line: usize) -> Vec<Event> {
    let item = |e: &&Event| {
        matches!(
            e,
            Event::Item(_) | Event::Append { .. } | Event::Closed { .. }
        )
    };
    replay.at(line).iter().filter(item).cloned().collect()
}

fn item(key: &str, turn: &str, open: bool, body: ChatItemBody) -> Event {
    Event::Item(ItemUpdate {
        key: key.into(),
        turn: Some(turn.into()),
        open,
        body,
    })
}

/// An item of the first turn; `key` is what follows the turn.
fn first(key: &str, open: bool, body: ChatItemBody) -> Event {
    item(&format!("g1-t1/{key}"), "g1-t1", open, body)
}

fn answer(text: &str) -> ChatItemBody {
    ChatItemBody::Answer {
        text: text.into(),
        questions: Vec::new(),
    }
}

fn thinking(text: &str) -> ChatItemBody {
    ChatItemBody::Thinking { text: text.into() }
}

fn output(text: &str) -> ChatOutput {
    ChatOutput {
        text: text.into(),
        left_out: 0,
    }
}

fn command(command: &str, status: ItemStatus, exit_code: Option<i32>, text: &str) -> ChatItemBody {
    ChatItemBody::Command {
        command: command.into(),
        folder: None,
        output: output(text),
        exit_code,
        status,
    }
}

fn running(line: &str) -> ChatItemBody {
    command(line, ItemStatus::Running, None, "")
}

fn files(path: &str, change: ChatFileChange, diff: &str, status: ItemStatus) -> ChatItemBody {
    let file = ChatFile {
        path: path.into(),
        change,
        diff: diff.into(),
        left_out: 0,
    };
    ChatItemBody::Files {
        files: vec![file],
        more: 0,
        status,
    }
}

fn append(key: &str, text: &str) -> Event {
    Event::Append {
        key: key.into(),
        text: text.into(),
    }
}

fn closed(key: &str, status: ItemStatus) -> Event {
    Event::Closed {
        key: key.into(),
        status,
    }
}

/// The name of the tool and its input of the open `Tool` item a line made.
fn tool_at(replay: &Replay, line: usize) -> (String, String, Option<String>) {
    match items(replay, line).as_slice() {
        [Event::Item(update)] if update.open => match &update.body {
            ChatItemBody::Tool { name, server, .. } => {
                (update.key.clone(), name.clone(), server.clone())
            }
            other => panic!("line {line}: {other:?}"),
        },
        other => panic!("line {line}: {other:?}"),
    }
}

fn played(name: &str) -> Replay {
    replay(name, None, &Play::default())
}

fn check(name: &str, rows: &[(usize, Vec<Event>)]) -> Replay {
    let replay = played(name);
    for (line, wanted) in rows {
        assert_eq!(&items(&replay, *line), wanted, "{name}:{line}");
    }
    replay
}

/// Opened, with a turn of the tool's own.
fn working() -> Drive {
    let mut drive = Drive::opened(open_of("/w"));
    drive.line(
        &json!({"type": "system", "subtype": "status", "status": "requesting",
        "session_id": ID}),
    );
    drive
}

fn said(id: &str, block: Value) -> Value {
    json!({"type": "assistant", "session_id": ID, "parent_tool_use_id": null,
        "message": {"id": id, "model": "claude-opus-5-6", "content": [block]}})
}

fn uses(id: &str, name: &str, input: Value) -> Value {
    said(
        "msg_1",
        json!({"type": "tool_use", "id": id, "name": name, "input": input}),
    )
}

/// The result of the call `id`; `more` adds fields to the line and `error` sets `is_error`.
fn came(id: &str, content: &str, error: bool, more: Value) -> Value {
    let mut line = json!({"type": "user", "session_id": ID, "parent_tool_use_id": null,
        "message": {"role": "user", "content":
            [{"type": "tool_result", "tool_use_id": id, "content": content, "is_error": error}]}});
    for (name, value) in more.as_object().expect("an object") {
        line[name] = value.clone();
    }
    line
}

fn stream(event: Value) -> Value {
    json!({"type": "stream_event", "session_id": ID, "parent_tool_use_id": null, "event": event})
}

fn start(id: &str) -> Value {
    stream(json!({"type": "message_start", "message": {"id": id}}))
}

fn piece(index: u32, text: &str) -> Value {
    stream(json!({"type": "content_block_delta", "index": index,
        "delta": {"type": "text_delta", "text": text}}))
}

fn text(id: &str, said_text: &str) -> Value {
    said(id, json!({"type": "text", "text": said_text}))
}

fn body(event: &Event) -> &ChatItemBody {
    match event {
        Event::Item(update) => &update.body,
        other => panic!("not an item: {other:?}"),
    }
}
