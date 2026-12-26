//! `chat_write`, the one way a conversation is written.

use super::fault::Fault;
use super::model::*;
use super::store::{self as chats, ChatRow, ReadChat};
use crate::{
    AgentsTimelineChangedTopic,
    delegation::news,
    events::{announce, changed},
    model::{AgentTask, AgentsError},
    service::{AgentsService, Result, now_ms},
    state::AgentState,
    store,
};
use devbox_core::{Hub, log::place_only};
use devbox_protocol::{Fail, Internal};
use rusqlite::Transaction;
use std::panic::{AssertUnwindSafe, catch_unwind};

#[derive(Debug)]
pub enum ChatWrite<T> {
    Done(T),
    /// The task is closed or no conversation any more, or the generation changed. Nothing was
    /// written.
    Over,
    /// The conversation's row cannot be read. Only the task's summary was set to `Unknown`.
    Unreadable,
    /// `f` panicked. Nothing was written.
    Panicked,
}

/// Why a write is rolled back.
enum Stop {
    Over,
    Unreadable,
    Panicked,
    Failed(Fail<AgentsError>),
}

/// What is told after the commit.
struct Written<T> {
    tells: Vec<String>,
    /// `None` for a conversation that cannot be read.
    value: Option<T>,
    task: Option<AgentTask>,
    parent: Option<String>,
    attention: bool,
    timeline: Option<TimelineChanged>,
}

impl<T> Written<T> {
    fn announce(&self, hub: &Hub, rev: u64) {
        if let Some(task) = &self.task {
            changed(hub, task, rev, false);
        }
        if let Some(parent) = &self.parent {
            crate::events::changed_id(hub, parent, rev);
        }
        if let Some(timeline) = &self.timeline {
            hub.publish::<AgentsTimelineChangedTopic>(rev, timeline);
        }
        if let Some(task) = self.task.as_ref().filter(|_| self.attention) {
            announce(hub, task, rev);
        }
    }
}

fn write<T>(
    tx: &Transaction<'_>,
    id: &str,
    generation: u32,
    f: impl FnOnce(&Transaction<'_>, &mut ChatRow, &mut AgentTask) -> Result<T>,
) -> rusqlite::Result<std::result::Result<Written<T>, Stop>> {
    let Some(mut task) = store::get(tx, id)? else {
        let missing = AgentsError::NotFound { id: id.into() };
        return Ok(Err(Stop::Failed(missing.into())));
    };
    // The rows of one that moved to a terminal stay as they are.
    if task.state == AgentState::Closed || task.was_chat {
        return Ok(Err(Stop::Over));
    }
    let before_task = task.clone();
    let mut chat = match chats::read(tx, id)? {
        ReadChat::Absent => return Ok(Err(Stop::Failed(AgentsError::NotChat {}.into()))),
        ReadChat::Unreadable { generation: stored } if stored != generation => {
            return Ok(Err(Stop::Over));
        }
        ReadChat::Unreadable { .. } => {
            let (waiting, unknown) = chats::waiting(tx, id)?;
            task.chat
                .get_or_insert(ChatSummary {
                    generation,
                    process: ChatProcess::Unknown,
                    waiting,
                    unknown,
                })
                .process = ChatProcess::Unknown;
            if task == before_task {
                return Ok(Err(Stop::Unreadable));
            }
            store::put(tx, &task)?;
            return Ok(Ok(Written {
                value: None,
                tells: Vec::new(),
                task: Some(task),
                parent: None,
                attention: false,
                timeline: None,
            }));
        }
        ReadChat::Found(chat) if chat.generation != generation => return Ok(Err(Stop::Over)),
        ReadChat::Found(chat) => *chat,
    };
    let before = chat.clone();
    let result = {
        // A panic's text can quote the conversation; this runs on the database thread.
        let _place = place_only();
        catch_unwind(AssertUnwindSafe(|| f(tx, &mut chat, &mut task)))
    };
    let value = match result {
        Ok(Ok(value)) => value,
        Ok(Err(error)) => return Ok(Err(Stop::Failed(error))),
        Err(_) => return Ok(Err(Stop::Panicked)),
    };
    crate::delegation::send::settle_withheld(tx, &mut chat, &mut task)?;
    if before.record.turn.is_some() != chat.record.turn.is_some() {
        chat.record.announce |= news::pending(tx, id)?;
    }
    if chat.generation > before.generation {
        // Retries can still arrive from the current host. Its keys must survive.
        tx.execute(
            "DELETE FROM agents_calls WHERE parent=?1 AND generation<?2",
            rusqlite::params![id, chat.generation],
        )?;
    }
    let mut reported = std::mem::take(&mut chat.record.new_child_news);
    if task.state != before_task.state || chat.generation != before.generation {
        let failed = chat.record.child_loss_generation.unwrap_or(chat.generation);
        reported |= news::failure(tx, &task, failed, now_ms())?;
    }
    let parent = task.delegated_by.clone().filter(|_| reported);
    let announce = std::mem::take(&mut chat.record.announce)
        || (task.delegated_by.is_some() && chat.record.stopping != before.record.stopping);
    let tells = std::mem::take(&mut chat.record.tells);
    // The head only grows, and grows with every change of the record.
    let head = chat.record.head.max(before.record.head);
    chat.record.head = before.record.head;
    let record_changed = chat.record != before.record;
    chat.record.head = head + u64::from(record_changed);
    if chat != before {
        chats::update(tx, &chat)?;
    }
    let (waiting, unknown) = chats::waiting(tx, id)?;
    task.chat = Some(ChatSummary {
        generation: chat.generation,
        process: chat.record.process,
        waiting,
        unknown,
    });
    let task_changed = task != before_task;
    if task_changed {
        task.updated_ms = now_ms();
        store::put(tx, &task)?;
    }
    crate::delegation::stop::settled(tx, &task)?;
    // The number names an alert: one that only changed its words is not told again.
    let seq = |task: &AgentTask| task.attention.as_ref().map(|a| a.seq);
    let attention = task.attention.is_some() && seq(&task) != seq(&before_task);
    let timeline =
        (chat.change > before.change || chat.record.head > before.record.head).then(|| {
            TimelineChanged {
                id: id.into(),
                change: chat.change,
                head: chat.record.head,
                live: vec![],
            }
        });
    Ok(Ok(Written {
        value: Some(value),
        tells,
        parent,
        task: (task_changed || announce).then_some(task),
        attention,
        timeline,
    }))
}

/// Before any actor starts, settle every interrupted opening in the same
/// transaction that returns its seat. There are no listeners at startup.
pub(crate) fn restore_wakes(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    let mut stmt = tx.prepare(
        "SELECT c.task,a.generation FROM agents_children c JOIN agents_chats a ON a.id=c.task
         WHERE c.waking IS NOT NULL",
    )?;
    let rows = stmt
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, generation) in rows {
        match write(tx, &id, generation, |tx, chat, task| {
            super::apply::abandoned(tx, chat, task, PauseReason::Restarted)
        })? {
            Ok(_) | Err(Stop::Over | Stop::Unreadable) => {}
            Err(Stop::Panicked | Stop::Failed(_)) => return Err(rusqlite::Error::InvalidQuery),
        }
    }
    tx.execute(
        "UPDATE agents_children SET waking=NULL WHERE waking IS NOT NULL",
        [],
    )?;
    Ok(())
}

impl AgentsService {
    /// Every write of a conversation. The task and the conversation are read again in one
    /// transaction and given to `f`; what changed is stored and announced after the commit.
    pub async fn chat_write<T: Send + 'static>(
        &self,
        id: &str,
        generation: u32,
        f: impl FnOnce(&Transaction<'_>, &mut ChatRow, &mut AgentTask) -> Result<T> + Send + 'static,
    ) -> Result<ChatWrite<T>> {
        self.chat_write_committed(id, generation, f, |_| {}).await
    }

    /// A post-commit action here precedes the next writer, including a
    /// competing change of grant. It must never block the database thread.
    pub(super) async fn chat_write_committed<T: Send + 'static>(
        &self,
        id: &str,
        generation: u32,
        f: impl FnOnce(&Transaction<'_>, &mut ChatRow, &mut AgentTask) -> Result<T> + Send + 'static,
        committed: impl FnOnce(&T) + Send + 'static,
    ) -> Result<ChatWrite<T>> {
        let task = id.to_owned();
        let signals = self.chats.calls.clone();
        let parent = task.clone();
        let hub = self.hub.clone();
        let stops = self.stops_at(Fault::ApplyStored);
        let result = self
            .db
            .write_checked_with_commit(
                move |tx| write(tx, &task, generation, f),
                move |written: &Written<T>, rev| {
                    if stops && written.attention {
                        std::process::abort();
                    }
                    if let Some(value) = written.value.as_ref() {
                        committed(value);
                    }
                    written.announce(&hub, rev);
                    if let Some(signal) = super::locked(&signals)
                        .get(&parent)
                        .and_then(std::sync::Weak::upgrade)
                    {
                        signal.notify_waiters();
                    }
                },
            )
            .await
            .internal("write conversation")?;
        match result {
            Ok((written, _)) => {
                self.chats.tell(id, written.tells);
                Ok(written.value.map_or(ChatWrite::Unreadable, ChatWrite::Done))
            }
            Err(Stop::Over) => Ok(ChatWrite::Over),
            Err(Stop::Unreadable) => Ok(ChatWrite::Unreadable),
            Err(Stop::Panicked) => Ok(ChatWrite::Panicked),
            Err(Stop::Failed(error)) => Err(error),
        }
    }
}
