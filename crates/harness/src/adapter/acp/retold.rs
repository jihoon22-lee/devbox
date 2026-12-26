//! A conversation as `session/load` tells it again before it answers. The lines are those of a
//! live one and go the same way, through a session of their own that says nothing to the tool.

use super::wire::{self, Content, Fields, Message, Update};
use super::{Part, Phase, Session};
use crate::adapter::importing::{omissions, over, placeholder};
use crate::adapter::{Event, Open, PastItem, Step, TurnBy, TurnEnd};
use crate::model::ChatItemBody;
use crate::model::text::clean;
use std::collections::HashMap;
use std::path::Path;

pub(super) struct Retold {
    session: Session,
    /// The message of the user that opened the turn, when the tool names it.
    message: Option<String>,
    items: Vec<PastItem>,
    unreadable: usize,
    /// Where each key of the session is in `items`.
    places: HashMap<String, usize>,
}

impl Retold {
    pub(super) fn new(part: &'static dyn Part, id: &str, folder: &Path) -> Self {
        let open = Open {
            folder: folder.to_owned(),
            ..Open::default()
        };
        let mut session = Session::new(part, open);
        session.state.phase = Phase::Opened;
        session.state.conversation = id.to_owned();
        Self {
            session,
            message: None,
            items: Vec::new(),
            unreadable: 0,
            places: HashMap::new(),
        }
    }

    /// What `line` says before the reply. What the tool asks meanwhile stays without an answer:
    /// nothing here can speak for the user.
    pub(super) fn told(&mut self, message: Option<Message>, line: &[u8]) {
        match message {
            Some(Message::Update {
                session: Some(id),
                mut update,
            }) => {
                if id != self.session.state.conversation {
                    return;
                }
                if let Update::Chunk { content, .. } = &mut update {
                    match shown(content) {
                        Some(text) => *content = Content::Text(text),
                        None => {
                            self.unreadable += 1;
                            return;
                        }
                    }
                }
                // Live updates for an unknown or already closed call are ignored. A replay
                // must account for the result that could not be attached to a row.
                let result = matches!(&update, Update::Call(call)
                    if !call.new && matches!(call.status.as_deref(),Some("completed" | "failed")));
                let applied = self.take(|session, step| session.update(step, update));
                if result && !applied {
                    self.unreadable += 1;
                }
            }
            // The live reader skips user messages. Here they belong to the history.
            Some(Message::Other) => self.other(line),
            None | Some(Message::Update { session: None, .. }) => self.unreadable += 1,
            _ => {}
        }
    }

    fn other(&mut self, line: &[u8]) {
        let Ok(fields) = serde_json::from_slice::<Fields>(line) else {
            return;
        };
        if wire::field::<String>(&fields, "method").as_deref() != Some("session/update") {
            return;
        }
        let params: Fields = wire::field(&fields, "params").unwrap_or_default();
        if let Some(id) = wire::field::<String>(&params, "sessionId") {
            if id != self.session.state.conversation {
                return;
            }
            if let Some(said) = Said::read(&params) {
                self.user(said);
                return;
            }
        }
        self.unreadable += 1;
    }

    fn user(&mut self, said: Said) {
        let text = clean(&said.text);
        if said.message.is_some() && said.message == self.message {
            if let Some(PastItem {
                body: ChatItemBody::User { text: before, .. },
                ..
            }) = self.items.last_mut()
            {
                if !before.is_empty() && !text.is_empty() {
                    before.push('\n');
                }
                before.push_str(&text);
                return;
            }
        } else {
            self.take(|session, step| {
                session.end_turn(step, TurnEnd::Interrupted);
                session.begin_as(step, TurnBy::User, false);
            });
            self.message = said.message;
        }
        let body = ChatItemBody::User {
            text,
            instruction: None,
            images: vec![],
        };
        self.take(|session, step| {
            session.item(step, false, body);
        });
    }

    /// Returns whether the step supplied a new or replacement item.
    fn take(&mut self, step: impl FnOnce(&mut Session, &mut Step)) -> bool {
        let mut applied = false;
        let mut told = Step::default();
        step(&mut self.session, &mut told);
        for event in told.events {
            match event {
                Event::Item(item) => {
                    applied = true;
                    if let Some(&place) = self.places.get(&item.key) {
                        self.items[place].body = item.body;
                        continue;
                    }
                    self.places.insert(item.key, self.items.len());
                    self.items.push(PastItem {
                        turn: item.turn,
                        at_ms: None,
                        body: item.body,
                    });
                }
                Event::Append { key, text } => {
                    if let Some(&place) = self.places.get(&key) {
                        self.items[place].body.append(&text);
                    }
                }
                Event::Closed { key, status } => {
                    if let Some(&place) = self.places.get(&key) {
                        self.items[place].body.end(status);
                    }
                }
                _ => {}
            }
        }
        applied
    }

    /// The oldest first.
    pub(super) fn end(mut self) -> Vec<PastItem> {
        self.take(|session, step| session.end_turn(step, TurnEnd::Interrupted));
        let items = self.items.into_iter().map(|item| PastItem {
            body: over(item.body),
            ..item
        });
        let mut items = items.collect();
        omissions(&mut items, self.unreadable);
        items
    }
}

/// A `user_message_chunk`. Both tools tell the words of one message in one line, and each of its
/// files in another.
struct Said {
    message: Option<String>,
    text: String,
}

impl Said {
    fn read(params: &Fields) -> Option<Self> {
        let update: Fields = wire::field(params, "update")?;
        if wire::field::<String>(&update, "sessionUpdate")? != "user_message_chunk" {
            return None;
        }
        Some(Self {
            message: wire::field(&update, "messageId"),
            text: shown(&mut Content::read(&update)?)?,
        })
    }
}

fn shown(content: &mut Content) -> Option<String> {
    match content {
        Content::Text(text) => Some(std::mem::take(text)),
        Content::Other(kind) if kind.is_empty() => None,
        Content::Other(kind) => Some(placeholder(kind).into()),
    }
}
