//! A turn, against the recorded traces and made-up lines.

mod answers;
mod ends;
mod signs;

use super::Part;
use super::open_tests::{Talk, answered};
use super::plain::Plain;
use super::replay::{ANTIGRAVITY, OPENCODE, Traced, replay};
use crate::adapter::antigravity::Antigravity;
use crate::adapter::opencode::OpenCode;
use crate::adapter::*;
use crate::model::{ChatItemBody, ItemStatus, NoticeCode, NoticeLevel};
use serde_json::{Value, json};

pub(super) fn open_with(part: &'static dyn Part, open: Open) -> Talk {
    let mut talk = answered(part, open);
    talk.reply(json!({"sessionId": "n1"}));
    talk.events.clear();
    talk
}

pub(super) fn opened(part: &'static dyn Part) -> Talk {
    let open = Open {
        generation: 1,
        folder: "/w".into(),
        client: "1.2.3".into(),
        ..Open::default()
    };
    open_with(part, open)
}

pub(super) fn instruct(id: &str, content: ChatContent) -> Input<'static> {
    Input::Do(Command::Instruct {
        id: id.into(),
        content,
        settings: Default::default(),
        images: vec![],
    })
}

pub(super) fn say(text: &str) -> ChatContent {
    ChatContent::Text {
        text: text.into(),
        images: vec![],
    }
}

/// An open conversation whose one instruction `i1` was written.
pub(super) fn asked(part: &'static dyn Part) -> Talk {
    let mut talk = opened(part);
    talk.feed(instruct("i1", say("hi")));
    talk.events.clear();
    talk
}

pub(super) fn update(talk: &mut Talk, update: Value) -> Vec<Event> {
    let params = json!({"sessionId": "n1", "update": update});
    talk.line(&json!({"method": "session/update", "params": params}))
        .events
}

pub(super) fn chunk(kind: &str, message: &str, text: &str) -> Value {
    json!({
        "sessionUpdate": kind,
        "messageId": message,
        "content": {"type": "text", "text": text},
    })
}

pub(super) fn answer(message: &str, text: &str) -> Value {
    chunk("agent_message_chunk", message, text)
}

pub(super) fn started(turn: &str) -> Event {
    Event::TurnStarted {
        turn: turn.into(),
        by: TurnBy::User,
        quiet: false,
    }
}

pub(super) fn accepted(instruction: &str) -> Event {
    Event::Accepted {
        instruction: instruction.into(),
    }
}

pub(super) fn item(key: &str, open: bool, body: ChatItemBody) -> Event {
    let turn = key.split_once('/').map(|(turn, _)| turn.to_owned());
    Event::Item(ItemUpdate {
        key: key.into(),
        turn,
        open,
        body,
    })
}

pub(super) fn said(key: &str, text: &str) -> Event {
    let body = ChatItemBody::Answer {
        text: text.into(),
        questions: Vec::new(),
    };
    item(key, true, body)
}

fn thought(key: &str, text: &str) -> Event {
    item(key, true, ChatItemBody::Thinking { text: text.into() })
}

pub(super) fn append(key: &str, text: &str) -> Event {
    Event::Append {
        key: key.into(),
        text: text.into(),
    }
}

pub(super) fn closed(key: &str) -> Event {
    Event::Closed {
        key: key.into(),
        status: ItemStatus::Done,
    }
}

pub(super) fn notice(
    key: &str,
    open: bool,
    level: NoticeLevel,
    code: NoticeCode,
    text: &str,
) -> Event {
    let body = ChatItemBody::Notice {
        level,
        code,
        text: text.into(),
    };
    item(key, open, body)
}

pub(super) fn ended(turn: &str, end: TurnEnd) -> Event {
    Event::TurnEnded {
        turn: turn.into(),
        end,
    }
}

pub(super) fn failed(reason: FailReason, message: &str) -> TurnEnd {
    TurnEnd::Failed {
        reason,
        message: message.into(),
    }
}

pub(super) fn tokens(input: u64, output: u64, cache_read: u64, cache_write: u64) -> Event {
    Event::Tokens(TokenCount {
        input,
        output,
        cache_read,
        cache_write,
    })
}

pub(super) fn context(used: u64, size: u64) -> Event {
    Event::Context {
        used: Some(used),
        size: Some(size),
    }
}
