//! From the records of the host to the store, and from the store to the tool.

use super::{
    Actor, BATCH, BATCH_BYTES, OPEN, Panicked, SAVE,
    link::{add_unsent, process_of, settings_of},
};
use crate::{
    chat::{
        apply::{Change, apply},
        fault::Fault,
        model::*,
        store::{self as chats, ReadChat},
        write::ChatWrite,
    },
    service::now_ms,
};
use devbox_core::log::place_only;
use devbox_harness::{
    adapter::{Command, Input, ProcessStep},
    client::Received,
    model::text::clean,
    wire::{Entry, ToHost},
};
use devbox_protocol::Internal;
use futures::FutureExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use tokio::time::{Duration, Instant, timeout};

impl Actor {
    /// Takes in what has arrived and stores it, at once unless it is added text alone.
    pub(super) async fn records(&mut self, first: Option<Received>) {
        if self.link.is_none() {
            return;
        }
        let Some(first) = first else {
            // The host and the tool stay.
            return self.release().await;
        };
        let (mut bytes, mut count, mut next) = (0, 0, Some(first));
        while let Some(entry) = next {
            bytes += entry.body.len();
            count += 1;
            if self.take(entry).is_err() {
                return self.panicked().await;
            }
            next = match &mut self.link {
                Some(link) if count < BATCH && bytes < BATCH_BYTES => {
                    link.client.next().now_or_never().flatten()
                }
                _ => None,
            };
        }
        let Some(link) = &mut self.link else {
            return;
        };
        if link.urgent {
            self.commit(true).await;
        } else if link.save_at.is_none() {
            link.save_at = Some(Instant::now() + SAVE);
        }
    }

    /// One record of the host, into the adapter and into the next write.
    fn take(&mut self, entry: Received) -> std::result::Result<(), Panicked> {
        let Some(link) = &mut self.link else {
            return Ok(());
        };
        if entry.seq <= link.reached.seq {
            return Ok(());
        }
        let was_started = link.reached.started;
        let inputs = link.reached.take(&entry);
        let at_ms = entry.at_ms;
        let prepare = format!("g{}:prepare", link.generation);
        match entry.entry {
            Entry::Started { pid } => {
                link.changes.push(Change::Tool {
                    process: process_of(pid),
                });
                link.urgent = true;
                link.open_until = Some(Instant::now() + OPEN);
                let (tool, open) = (link.tool, link.open.clone());
                let opened = {
                    let _place = place_only();
                    catch_unwind(AssertUnwindSafe(|| tool.open(open)))
                };
                link.adapter = Some(opened.map_err(|_| Panicked)?);
            }
            Entry::Prep if link.preparing => {
                let line = "\n".to_owned() + &clean(&String::from_utf8_lossy(&entry.body));
                add_unsent(link, prepare, line);
            }
            // A preparation that Devbox ends itself did not fail.
            Entry::PrepEnd {
                signal: Some(_), ..
            } if link.ending => {}
            Entry::Prep | Entry::PrepEnd { .. } | Entry::Lost { .. } | Entry::TooLong { .. } => {
                link.preparing |= matches!(entry.entry, Entry::Prep);
                self.svc.seal(&self.id, link, false);
                link.changes.push(Change::Entry(entry.clone()));
                link.urgent = true;
            }
            Entry::Err if !was_started => {
                link.changes.push(Change::Entry(entry.clone()));
                link.urgent = true;
            }
            Entry::Wrote { id } => {
                link.instruction_written |= link.instructions.remove(&id);
                link.urgent = true;
            }
            Entry::WriteFailed { .. } | Entry::End { .. } => link.urgent = true,
            Entry::Out | Entry::Err => {}
        }
        for input in inputs {
            self.svc.step(&self.id, link, input, at_ms)?;
        }
        if matches!(entry.entry, Entry::End { .. }) {
            self.svc.seal(&self.id, link, false);
            link.changes.push(Change::Over {
                at_ms,
                asked: link.ending,
            });
            link.over = true;
            link.open_until = None;
            link.wake_at = None;
        }
        Ok(())
    }

    /// The first instruction, when the tool has just opened: the step that sends it.
    async fn instruct(&mut self) -> std::result::Result<Option<String>, Panicked> {
        if !self.link.as_ref().is_some_and(|link| link.opened) {
            return Ok(None);
        }
        let id = self.id.clone();
        let waiting = self.svc.db.read(move |tx| chats::unfinished(tx, &id)).await;
        let Some(link) = &mut self.link else {
            return Ok(None);
        };
        link.opened = false;
        let first = waiting
            .unwrap_or_default()
            .into_iter()
            .find(|row| row.state == InstructionState::Queued);
        let Some((instruction, Some(stored))) = first.map(|row| (row.id, row.stored)) else {
            return Ok(None);
        };
        let command = Command::Instruct {
            id: instruction.clone(),
            content: stored.content,
            settings: settings_of(link.tool, &link.open),
        };
        let before = link.writes.len();
        self.svc
            .step(&self.id, link, Input::Do(command), now_ms())?;
        let sent: Vec<u64> = link.writes[before..].iter().map(|write| write.id).collect();
        link.instructions.extend(sent);
        Ok(Some(instruction))
    }

    /// Stores everything up to the last record taken, then sends, confirms and ends what that
    /// write decided. `send`: the host is still to be told something.
    pub(super) async fn commit(&mut self, send: bool) {
        let sending = if send {
            match self.instruct().await {
                Ok(sending) => sending,
                Err(Panicked) => return self.panicked().await,
            }
        } else {
            None
        };
        let Some(link) = &mut self.link else {
            return;
        };
        self.svc.seal(&self.id, link, false);
        link.urgent = false;
        link.save_at = None;
        if std::mem::take(&mut link.instruction_written) {
            self.svc.reached(Fault::SendWritten);
        }
        let changes = std::mem::take(&mut link.changes);
        let writes = std::mem::take(&mut link.writes);
        let steps = std::mem::take(&mut link.steps);
        if let Some(last) = writes.iter().map(|write| write.id).max() {
            link.reached.sent = link.reached.sent.max(last);
        }
        let saved = link.adapter.as_ref().map(|adapter| {
            let _place = place_only();
            catch_unwind(AssertUnwindSafe(|| adapter.save()))
        });
        let Ok(saved) = saved.transpose() else {
            return self.panicked().await;
        };
        let (reached, generation) = (link.reached, link.generation);
        let instruction = sending.clone();
        let svc = self.svc.clone();
        let stored = self
            .svc
            .chat_write(&self.id, generation, move |tx, chat, task| {
                svc.reached(Fault::StorePanic);
                if let Some(id) = &instruction
                    && let Some((_, mut row)) =
                        chats::instruction(tx, id).internal("read instruction")?
                {
                    row.state = InstructionState::Sending;
                    if let Some(stored) = &mut row.stored {
                        stored.at_ms = now_ms();
                    }
                    chats::put_instruction(tx, chat, &row).internal("store instruction")?;
                }
                apply(tx, chat, task, changes)?;
                chat.applied_seq = reached.seq;
                chat.record.written = reached.written;
                chat.record.sent_write = reached.sent;
                if saved.is_some() {
                    chat.adapter = saved;
                }
                Ok(())
            })
            .await;
        match stored {
            Ok(ChatWrite::Done(())) => {}
            Ok(ChatWrite::Panicked) => return self.panicked().await,
            // Closed, or another generation: nothing of this one is wanted.
            Ok(ChatWrite::Over | ChatWrite::Unreadable) => {
                self.link = None;
                return;
            }
            // Not stored, so nothing is sent or confirmed: the stored state is where to go on.
            Err(error) => {
                self.log_failure(&error);
                self.link = None;
                return;
            }
        }
        self.stored().await;
        if sending.is_some() {
            self.svc.reached(Fault::SendStored);
        }
        let Some(link) = &mut self.link else {
            return;
        };
        if send {
            // A connection that is gone shows at the next read; the records come again.
            for write in writes {
                let _ = link
                    .client
                    .send(ToHost::Write { id: write.id }, write.bytes);
            }
            let seq = link.reached.seq;
            if seq > 0 {
                let _ = link.client.send(ToHost::Ack { seq }, Vec::new());
            }
            for step in steps {
                match step {
                    ProcessStep::CloseInput => {
                        let _ = link.client.send(ToHost::CloseInput, Vec::new());
                    }
                    ProcessStep::Terminate => {
                        let _ = link.client.send(ToHost::Terminate, Vec::new());
                    }
                    ProcessStep::StopScope => {
                        if let Err(error) = self.svc.stop_scope(&self.id, link.generation).await {
                            tracing::warn!(agent = %self.id, ?error, "a scope was not stopped");
                        }
                    }
                }
            }
        }
        if link.over {
            // The host leaves once it has the confirmation, which must be written first.
            let closed = async { while link.client.next().await.is_some() {} };
            let _ = timeout(Duration::from_secs(2), closed).await;
            self.link = None;
        }
    }

    /// After a write: the numbers for later notices, and the held pieces it now holds.
    async fn stored(&mut self) {
        let id = self.id.clone();
        let read = self
            .svc
            .db
            .read(move |tx| Ok((chats::read(tx, &id)?, chats::open_items(tx, &id)?)))
            .await;
        let Some(link) = &mut self.link else {
            return;
        };
        for (position, part) in link.held.drain(..) {
            self.svc.live.saved(&self.id, position, part);
        }
        let Ok((chat, items)) = read else {
            return;
        };
        if let ReadChat::Found(chat) = chat {
            (link.change, link.head) = (chat.change, chat.record.head);
        }
        for item in items {
            let text = link.texts.entry(item.key).or_default();
            text.position = Some(item.position);
            text.part = text.part.max(item.stored.part);
        }
    }
}
