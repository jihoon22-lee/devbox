//! Instructions and turns, on recorded traces and on lines made by hand. The helpers are here.

use super::Claude;
mod after;
mod ends;
mod entering;
mod leaving;
mod traces;

use super::open_tests::{Drive, ID, open_of};
use super::replay::{Play, Replay, replay, trace};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};
use std::time::Duration;

fn text(said: &str) -> ChatContent {
    ChatContent::Text {
        text: said.into(),
        images: vec![],
    }
}

fn slash(name: &str, args: &str) -> ChatContent {
    ChatContent::Command {
        name: name.into(),
        args: args.into(),
    }
}

fn instruct(id: &str, content: ChatContent) -> Command {
    Command::Instruct {
        id: id.into(),
        content,
        settings: ChosenSettings::default(),
        images: vec![],
    }
}

fn steer(id: &str, content: ChatContent) -> Command {
    Command::Steer {
        id: id.into(),
        turn: "g1-t1".into(),
        content,
    }
}

fn opened() -> Drive {
    Drive::opened(open_of("/w"))
}

/// Opened, with the instruction `id` written.
fn given(id: &str, content: ChatContent) -> Drive {
    let mut drive = opened();
    drive.command(instruct(id, content));
    drive
}

fn life(id: &str, state: &str) -> Value {
    json!({"type": "command_lifecycle", "command_uuid": id, "state": state, "session_id": ID})
}

fn system(subtype: &str, mut more: Value) -> Value {
    more["type"] = json!("system");
    more["subtype"] = json!(subtype);
    more["session_id"] = json!(ID);
    more
}

fn requesting(ids: &[&str]) -> Value {
    system(
        "status",
        json!({"status": "requesting", "user_message_uuids": ids}),
    )
}

fn result(mut more: Value) -> Value {
    let base = json!({"type": "result", "subtype": "success", "is_error": false, "result": "ok",
        "session_id": ID});
    for (name, value) in base.as_object().expect("an object") {
        if more.get(name).is_none() {
            more[name] = value.clone();
        }
    }
    more
}

fn said(more: Value) -> Value {
    let mut line = json!({"type": "assistant", "session_id": ID, "parent_tool_use_id": null,
        "message": {"id": "msg_1", "model": "claude-opus-5-6",
            "content": [{"type": "text", "text": "hi"}]}});
    for (name, value) in more.as_object().expect("an object") {
        line[name] = value.clone();
    }
    line
}

fn accepted(id: &str) -> Event {
    Event::Accepted {
        instruction: id.into(),
    }
}

fn waiting(id: &str) -> Event {
    Event::Waiting {
        instruction: id.into(),
    }
}

fn returned(id: &str) -> Event {
    Event::Returned {
        instruction: id.into(),
    }
}

fn finished(id: &str) -> Event {
    Event::Finished {
        instruction: id.into(),
    }
}

fn started(turn: &str, by: TurnBy) -> Event {
    Event::TurnStarted {
        turn: turn.into(),
        by,
        quiet: false,
    }
}

fn ended(turn: &str, end: TurnEnd) -> Event {
    Event::TurnEnded {
        turn: turn.into(),
        end,
    }
}

fn completed(turn: &str) -> Event {
    ended(turn, TurnEnd::Completed)
}

fn failed(reason: FailReason, message: &str) -> TurnEnd {
    TurnEnd::Failed {
        reason,
        message: message.into(),
    }
}

fn notice(level: NoticeLevel, code: NoticeCode, text: &str) -> ChatItemBody {
    ChatItemBody::Notice {
        level,
        code,
        text: text.into(),
    }
}

fn item(key: &str, turn: Option<&str>, body: ChatItemBody) -> Event {
    Event::Item(ItemUpdate {
        key: key.into(),
        turn: turn.map(str::to_owned),
        open: false,
        body,
    })
}

fn tokens(input: u64, output: u64, cache_read: u64, cache_write: u64) -> Event {
    Event::Tokens(TokenCount {
        input,
        output,
        cache_read,
        cache_write,
    })
}
