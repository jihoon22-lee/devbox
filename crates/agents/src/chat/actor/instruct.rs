//! The instruction that goes out next, as the adapter gets it.

use super::{Actor, link::Link};
use crate::{
    chat::{
        apply::Change,
        model::{ChatProcess, InstructionState},
        queue::mark_sending,
        send_images, settings,
        store::{self as chats, ChatRow, InstructionRow, ReadChat},
    },
    service::{AgentsService, now_ms},
};
use devbox_harness::adapter::{Command, Event};
use rusqlite::Transaction;

impl AgentsService {
    /// Stores that `row` is on its way. `None`: nothing goes to the tool.
    pub(super) fn instruct(
        &self,
        link: &mut Link,
        tx: &Transaction<'_>,
        chat: &mut ChatRow,
        task: &mut crate::AgentTask,
        mut row: InstructionRow,
        inspected: crate::delegation::send::Inspection,
    ) -> rusqlite::Result<Option<Command>> {
        // Without a readable body there is nothing to send.
        let Some(stored) = &mut row.stored else {
            return Ok(None);
        };
        if stored.by_parent {
            let allowed = match inspected {
                Ok(check) => check.allowed(tx, chat, task)?,
                Err(no) => Err(no),
            };
            if let Err(no) = allowed {
                crate::delegation::send::not_sent(tx, chat, task, row, no)?;
                return Ok(None);
            }
        }
        let content = stored.content.clone();
        let images = match send_images::load(tx, &self.paths, chat, link.tool, &content)? {
            Ok(images) => images,
            Err(reason) => {
                // It ends like one the tool turned down, within the same write.
                mark_sending(tx, chat, &mut row)?;
                link.changes.push(Change::Event {
                    at_ms: now_ms(),
                    event: Event::Refused {
                        instruction: row.id,
                        message: reason.into(),
                    },
                });
                return Ok(None);
            }
        };
        stored.sent_with = Some((chat.generation, settings::sent(&mut chat.record)));
        mark_sending(tx, chat, &mut row)?;
        Ok(Some(Command::Instruct {
            id: row.id,
            content,
            settings: settings::carried_by(&chat.record, link.tool, &link.open.settings),
            images,
        }))
    }
}

impl Actor {
    /// Whether the next write can give an open tool its first instruction. `sends`: it stores one.
    pub(super) async fn may_instruct(&mut self, link: &mut Link, sends: bool) -> bool {
        if link.instructed || !link.takes_instructions() {
            return false;
        }
        let id = self.id.clone();
        let read = self
            .svc
            .db
            .read(move |tx| {
                let on = matches!(chats::read(tx, &id)?, ReadChat::Found(chat)
                    if chat.record.process == ChatProcess::On);
                let queued = |row: &chats::InstructionRow| row.state == InstructionState::Queued;
                Ok((on, chats::unfinished(tx, &id)?.iter().any(queued)))
            })
            .await;
        let opens = |change: &Change| {
            matches!(
                change,
                Change::Event {
                    event: Event::Opened { .. },
                    ..
                }
            )
        };
        // Without an answer the write will hardly be stored either.
        read.is_ok_and(|(on, waits)| (on || link.changes.iter().any(opens)) && (sends || waits))
    }
}
