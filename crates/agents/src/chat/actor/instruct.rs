//! The instruction that goes out next, as the adapter gets it.

use super::link::Link;
use crate::{
    chat::{
        apply::Change,
        queue::mark_sending,
        send_images, settings,
        store::{ChatRow, InstructionRow},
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
        mut row: InstructionRow,
    ) -> rusqlite::Result<Option<Command>> {
        // Without a readable body there is nothing to send.
        let Some(stored) = &mut row.stored else {
            return Ok(None);
        };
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
