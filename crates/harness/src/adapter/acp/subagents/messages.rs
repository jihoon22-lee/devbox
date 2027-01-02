//! Directed messages are observations only. A message ID belongs to one transcript, even
//! when the other session happens to use the same ID for a different message.

use super::super::wire::{Fields, field};
use super::super::{MAX_MESSAGE, Session, Step, message};
use super::valid_id;
use crate::adapter::{Event, ItemUpdate};
use crate::model::text::cut_end;
use crate::model::{ChatItemBody, NoticeCode, NoticeLevel};
use serde::{Deserialize, Serialize};

const MAX_MESSAGES: usize = 64;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(in crate::adapter::acp) struct Directed {
    session: String,
    id: String,
    key: String,
    sender: Option<String>,
    recipient: Option<String>,
    text: String,
}

impl Directed {
    pub(super) fn mentions(&self, id: &str) -> bool {
        self.session == id
            || self.sender.as_deref() == Some(id)
            || self.recipient.as_deref() == Some(id)
    }
}

fn block(fields: &Fields) -> String {
    if field::<String>(fields, "type").as_deref() == Some("text") {
        field(fields, "text").unwrap_or_default()
    } else {
        "[첨부 자료]".into()
    }
}

impl Session {
    fn participant(&self, fields: &Fields, key: &str, previous: Option<&String>) -> Option<String> {
        if !fields.contains_key(key) {
            return previous.cloned();
        }
        let id = field::<String>(fields, key)?;
        (id == self.state.conversation || self.state.work.child(&id).is_some()).then_some(id)
    }

    fn participant_name(&self, id: Option<&str>) -> String {
        match id {
            Some(id) if id == self.state.conversation => "기본 대화".into(),
            Some(id) => self
                .state
                .work
                .child(id)
                .map_or_else(|| "다른 대화".into(), |child| child.name()),
            _ => "다른 대화".into(),
        }
    }

    pub(super) fn directed_message(&mut self, step: &mut Step, session: String, fields: Fields) {
        let Some(id) = field::<String>(&fields, "messageId").filter(|id| valid_id(id)) else {
            return;
        };
        let chunk =
            field::<String>(&fields, "sessionUpdate").as_deref() == Some("session_message_chunk");
        let messages = &self.state.work.messages;
        let index = messages
            .iter()
            .position(|msg| msg.id == id && msg.session == session);
        let mut entry = match index {
            Some(index) => messages[index].clone(),
            None if chunk => return,
            None => Directed {
                session,
                id,
                ..Directed::default()
            },
        };
        if chunk {
            let Some(content) = field::<Fields>(&fields, "content") else {
                return;
            };
            entry.text.push_str(&block(&content));
        } else {
            let sender = self.participant(&fields, "senderSessionId", entry.sender.as_ref());
            let recipient =
                self.participant(&fields, "recipientSessionId", entry.recipient.as_ref());
            if let (Some(from), Some(to)) = (&sender, &recipient)
                && (from == to || from != &entry.session && to != &entry.session)
            {
                return;
            }
            entry.sender = sender;
            entry.recipient = recipient;
            if fields.contains_key("content") {
                entry.text = field::<Vec<Fields>>(&fields, "content")
                    .unwrap_or_default()
                    .iter()
                    .map(block)
                    .collect();
            }
        }
        cut_end(&mut entry.text, MAX_MESSAGE);
        if entry.key.is_empty() {
            self.state.last_item += 1;
            entry.key = format!("g{}-x{}", self.state.open.generation, self.state.last_item);
        }
        let from = self.participant_name(entry.sender.as_deref());
        let to = self.participant_name(entry.recipient.as_deref());
        let text = message(&format!("{from} → {to}\n{}", entry.text));
        if !entry.text.is_empty() || index.is_some() {
            step.events.push(Event::Item(ItemUpdate {
                key: entry.key.clone(),
                turn: None,
                open: false,
                body: ChatItemBody::Notice {
                    level: NoticeLevel::Info,
                    code: NoticeCode::Tool,
                    text,
                },
            }));
        }
        let messages = &mut self.state.work.messages;
        if let Some(index) = index {
            messages[index] = entry;
        } else {
            if messages.len() >= MAX_MESSAGES {
                messages.remove(0);
            }
            messages.push(entry);
        }
    }
}
