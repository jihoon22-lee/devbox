//! A conversation as `session/load` tells it again before it answers. The lines are those of a
//! live one and go the same way, through a session of their own that says nothing to the tool.

use super::wire::{self, Content, Fields, Message, Update};
use super::{Part, Phase, Session};
use crate::adapter::importing::over;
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
            places: HashMap::new(),
        }
    }

    /// What `line` says before the reply. What the tool asks meanwhile stays without an answer:
    /// nothing here can speak for the user.
    pub(super) fn told(&mut self, message: Message, line: &[u8]) {
        match message {
            Message::Update { session, update } if self.is_ours(session.as_deref()) => {
                self.take(|session, step| session.update(step, update));
            }
            // A live conversation has nothing to do with what the user said: there it is Devbox.
            Message::Other => {
                if let Some(said) = Said::read(line)
                    && self.is_ours(Some(&said.session))
                {
                    self.user(said);
                }
            }
            _ => {}
        }
    }

    fn is_ours(&self, session: Option<&str>) -> bool {
        session == Some(self.session.state.conversation.as_str())
    }

    fn user(&mut self, said: Said) {
        if said.message.is_none() || said.message != self.message {
            self.take(|session, step| {
                session.end_turn(step, TurnEnd::Interrupted);
                session.begin_as(step, TurnBy::User, false);
            });
            self.message.clone_from(&said.message);
        }
        match said.content {
            Content::Text(text) => {
                let text = clean(&text);
                // An instruction may have been pictures alone.
                if !text.trim().is_empty() {
                    let body = ChatItemBody::User {
                        text,
                        instruction: None,
                    };
                    self.take(|session, step| {
                        session.item(step, false, body);
                    });
                }
            }
            content @ Content::Other(_) => {
                let update = Update::Chunk {
                    voice: super::turn::Voice::Answer,
                    message: None,
                    content,
                };
                self.take(|session, step| session.update(step, update));
            }
        }
    }

    /// Takes over what one step says of the items.
    fn take(&mut self, step: impl FnOnce(&mut Session, &mut Step)) {
        let mut told = Step::default();
        step(&mut self.session, &mut told);
        for event in told.events {
            match event {
                Event::Item(item) => {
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
    }

    /// The oldest first.
    pub(super) fn end(mut self) -> Vec<PastItem> {
        self.take(|session, step| session.end_turn(step, TurnEnd::Interrupted));
        let items = self.items.into_iter().map(|item| PastItem {
            body: over(item.body),
            ..item
        });
        items.collect()
    }
}

/// A `user_message_chunk`. Both tools tell the words of one message in one line, and each of its
/// files in another.
struct Said {
    session: String,
    message: Option<String>,
    content: Content,
}

impl Said {
    fn read(line: &[u8]) -> Option<Self> {
        let fields: Fields = serde_json::from_slice(line).ok()?;
        if wire::field::<String>(&fields, "method")? != "session/update" {
            return None;
        }
        let params: Fields = wire::field(&fields, "params")?;
        let update: Fields = wire::field(&params, "update")?;
        if wire::field::<String>(&update, "sessionUpdate")? != "user_message_chunk" {
            return None;
        }
        Some(Self {
            session: wire::field(&params, "sessionId")?,
            message: wire::field(&update, "messageId"),
            content: Content::read(&update)?,
        })
    }
}
