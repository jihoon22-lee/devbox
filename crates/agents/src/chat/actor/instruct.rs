//! The instruction that goes out next, as the adapter gets it.

use super::{Actor, link::Link};
use crate::delegation::send::{self, Check};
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
use devbox_protocol::Internal;
use rusqlite::Transaction;
use std::sync::Arc;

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
            if link.replay.is_some() {
                return Ok(None);
            }
            let allowed = match inspected {
                Ok(check) => check.delivery(tx, chat, task, &row.id)?.map(|()| check),
                Err(no) => Err(no),
            };
            match allowed {
                Ok(check) => link.parent_instruction = Some((row.id.clone(), check)),
                Err(no) => {
                    send::not_sent(tx, chat, task, row, no)?;
                    return Ok(None);
                }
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

impl Actor {
    /// Order the last check and the nonblocking host enqueue on the same
    /// writer as a parent's stop or withdrawal. No file or socket I/O there.
    pub(super) async fn write_parent(
        &mut self,
        id: String,
        check: Arc<Check>,
        writes: Vec<devbox_harness::adapter::Write>,
    ) {
        use devbox_harness::wire::ToHost;
        use std::cell::Cell;
        let Some(link) = self.link.take() else {
            return;
        };
        self.svc.at(crate::chat::fault::Fault::ChildWrite).await;
        let outcome = self
            .svc
            .chat_write_committed(
                &self.id,
                link.generation,
                move |tx, chat, task| {
                    let Some((owner, row)) =
                        chats::instruction(tx, &id).internal("read outgoing instruction")?
                    else {
                        return Ok(None);
                    };
                    if owner != chat.id
                        || row.state != InstructionState::Sending
                        || !row.stored.as_ref().is_some_and(|s| s.by_parent)
                    {
                        return Ok(None);
                    }
                    if let Err(no) = check
                        .delivery(tx, chat, task, &id)
                        .internal("check outgoing grant")?
                    {
                        send::not_sent(tx, chat, task, row, no)
                            .internal("withhold outgoing instruction")?;
                        return Ok(None);
                    }
                    Ok(Some((link, Cell::new(false))))
                },
                move |handoff| {
                    let Some((link, taken)) = handoff else {
                        return;
                    };
                    taken.set(writes.into_iter().all(|write| {
                        link.client
                            .send(ToHost::Write { id: write.id }, write.bytes)
                            .is_ok()
                    }));
                },
            )
            .await;
        match outcome {
            Ok(crate::chat::ChatWrite::Done(Some((link, taken)))) if taken.get() => {
                self.link = Some(link)
            }
            // Let the greeting settle every missing write, even if only
            // part of the batch could be queued before the host went away.
            _ => self.again(),
        }
    }
}
