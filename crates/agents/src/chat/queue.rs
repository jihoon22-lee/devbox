//! The waiting instructions: when they stop, what the app sees of them, what the user changes and
//! which one goes out.

use super::{
    actor::{ActorMessage, Ask, Sends},
    apply::user,
    model::*,
    next::{Next, PendingSetting, Snapshot, next_step},
    send_images, settings,
    store::{self as chats, ChatRow, InstructionRow},
    submit::{Refusal, check_content, check_room},
};
use crate::{
    delegation::{again, stop as child_stop},
    model::{AgentTask, AgentsError},
    service::{AgentsService, Result, now_ms},
    state::AgentState,
};
use devbox_core::Paths;
use devbox_harness::adapter::{ChatContent, ChatFeatures};
use rusqlite::Transaction;
use std::sync::Arc;

/// What `sends` is taken down by for the place of a sent instruction, so that one which comes back
/// stands ahead of every reservation that was never sent.
const SENT: i64 = 1 << 40;

/// Stops for `reason`, unless stopped already. Only `Returned` gives way to a later reason.
pub(crate) fn stop(record: &mut ChatRecord, reason: PauseReason) {
    if matches!(reason, PauseReason::Seats | PauseReason::Folder) {
        record.capacity_pause = Some(reason);
    } else if matches!(record.paused, None | Some(PauseReason::Returned)) {
        record.paused = Some(reason);
    } else if record.paused == Some(PauseReason::Trust) && reason == PauseReason::Interrupted {
        record.interrupted_under_trust = true;
    }
}

/// Stops the reservations, when there are any, after something that ended or changed the work.
/// After the tool ended, also because the user ended it, or the daemon restarted an instruction
/// that is not out yet becomes a reservation too: connecting again must send nothing.
pub fn pause(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    reason: PauseReason,
) -> rusqlite::Result<()> {
    use PauseReason::{Ended, Folder, Restarted, Seats, User};
    if matches!(reason, Ended | Restarted | User | Seats | Folder) {
        reserve_direct(tx, chat)?;
    }
    let direct = chat.record.direct.as_deref();
    let waiting = chats::unfinished(tx, &chat.id)?
        .iter()
        .any(|row| row.state == InstructionState::Queued && Some(row.id.as_str()) != direct);
    if waiting {
        stop(&mut chat.record, reason);
    }
    Ok(())
}

/// Ends a stop once nothing is left in the list, for whatever took the last row away: with an
/// empty list [`pause`] makes none either, and what is reserved next would wait for a reason that
/// is gone. The question about the folder and the user's own stop stay.
pub(super) fn end_empty_stop(tx: &Transaction<'_>, chat: &mut ChatRow) -> rusqlite::Result<()> {
    use PauseReason::{Trust, User};
    let ends = !matches!(chat.record.paused, None | Some(Trust | User));
    if (ends || chat.record.capacity_pause.is_some() || chat.record.interrupted_under_trust)
        && chats::unfinished(tx, &chat.id)?.is_empty()
    {
        chat.record.capacity_pause = None;
        chat.record.interrupted_under_trust = false;
        if ends {
            chat.record.paused = None;
        }
    }
    Ok(())
}

pub(super) fn interrupted(tx: &Transaction<'_>, chat: &mut ChatRow) -> rusqlite::Result<()> {
    reserve_direct(tx, chat)?;
    pause(tx, chat, PauseReason::Interrupted)
}

/// The direct instruction goes to the front of the reservations that were never sent.
fn reserve_direct(tx: &Transaction<'_>, chat: &mut ChatRow) -> rusqlite::Result<()> {
    let Some(direct) = chat.record.direct.take() else {
        return Ok(());
    };
    let mut rows = chats::unfinished(tx, &chat.id)?;
    if let Some((first, at)) = direct_promotion(&rows, &direct) {
        rows[at].place = rows[first].place - 1;
        chats::put_instruction(tx, chat, &rows[at])?;
    }
    Ok(())
}

/// In place order, move the direct instruction from `at` to `first`, after any returned rows.
pub(super) fn direct_promotion(rows: &[InstructionRow], direct: &str) -> Option<(usize, usize)> {
    let first = rows
        .iter()
        .position(|row| row.state == InstructionState::Queued && row.place > -SENT / 2)?;
    let at = rows.iter().position(|row| row.id == direct)?;
    (rows[at].place > rows[first].place).then_some((first, at))
}

/// The number `sends` had when `row` was sent.
pub(super) fn sent_number(row: &InstructionRow) -> u64 {
    u64::try_from(row.place + SENT).unwrap_or(0)
}

pub(super) fn view(row: InstructionRow) -> QueuedInstruction {
    // A body this version cannot read still shows with its state, so it can be removed.
    let (content, reason, at_ms) = match row.stored {
        Some(stored) => (stored.content, stored.reason, stored.at_ms),
        None => (
            ChatContent::Text {
                text: String::new(),
                images: vec![],
            },
            None,
            0,
        ),
    };
    QueuedInstruction {
        id: row.id,
        content,
        state: row.state,
        reason,
        version: row.version,
        at_ms,
    }
}

pub(super) fn chat_queue(tx: &Transaction<'_>, chat: &ChatRow) -> rusqlite::Result<ChatQueue> {
    let items: Vec<_> = chats::unfinished(tx, &chat.id)?
        .into_iter()
        .map(view)
        .collect();
    let unknown = items
        .iter()
        .any(|row| row.state == InstructionState::Unknown);
    let stored = chat.record.paused.or(chat.record.capacity_pause);
    // While a changed setting asks about the folder. An earlier stop is the user's to end as well.
    let asks = settings::asks_trust(&chat.record);
    let blocked = chat.record.blocked_reopen;
    let held = settings::held(&chat.record);
    Ok(ChatQueue {
        reopening: blocked.is_some() && !held && !unknown,
        paused: if held {
            // The folder's question comes before the change that waits for it.
            stored
                .filter(|reason| *reason == PauseReason::Trust)
                .or(Some(PauseReason::Setting))
        } else if unknown {
            Some(PauseReason::Unknown)
        } else if blocked.is_some() {
            blocked
        } else if asks && matches!(stored, None | Some(PauseReason::Returned)) {
            Some(PauseReason::Trust)
        } else {
            stored
        },
        direct: chat.record.direct.clone(),
        items,
    })
}

/// [`Next`], with the instruction to send.
#[derive(Debug)]
pub(super) enum Decided {
    Nothing,
    Open,
    Set,
    Reopen,
    Send(Box<InstructionRow>),
}

/// What [`next_step`] says of the stored conversation. `held`: the task is being ended.
pub(super) fn decide(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    task: &AgentTask,
    held: bool,
) -> rusqlite::Result<Decided> {
    if task.delegated_by.is_some() && child_stop::pending(tx, &chat.id)? {
        interrupted(tx, chat)?;
        return Ok(Decided::Nothing);
    }
    if chat.record.blocked_reopen.is_some() {
        return Ok(Decided::Nothing);
    }
    let setting = settings::setting(&chat.record);
    let next = decide_over(tx, chat, task, held, setting)?;
    if !matches!(next, Decided::Open | Decided::Send(_) | Decided::Reopen) {
        return Ok(next);
    }
    // The actor marks an opening in this write. A queued row never becomes direct.
    if chat.record.direct.is_none()
        && let Err(full) = again::room(tx, &chat.id)?
    {
        if setting == Some(PendingSetting::Reopen) {
            block_reopening(tx, chat, full.pause())?;
        } else {
            stop(&mut chat.record, full.pause());
        }
        return Ok(Decided::Nothing);
    }
    Ok(next)
}

/// A setting and the reservations behind it each need their own stop.
/// Cancellation or a direct send can end only the setting's stop.
pub(super) fn block_reopening(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    reason: PauseReason,
) -> rusqlite::Result<()> {
    chat.record.blocked_reopen.get_or_insert(reason);
    pause(tx, chat, reason)
}

/// Only the actor admitting Send or Continue may use this forecast to claim a ticket.
pub(super) fn retry(
    tx: &Transaction<'_>,
    chat: &ChatRow,
    task: &AgentTask,
) -> rusqlite::Result<bool> {
    if task.delegated_by.is_some() && child_stop::pending(tx, &chat.id)? {
        return Ok(false);
    }
    let setting = settings::setting(&chat.record);
    Ok(matches!(
        decide_over(tx, chat, task, false, setting)?,
        Decided::Open | Decided::Reopen
    ))
}

/// Whether an instruction goes out as soon as no changed setting is in its way.
pub(super) fn follows(
    tx: &Transaction<'_>,
    chat: &ChatRow,
    task: &AgentTask,
) -> rusqlite::Result<bool> {
    // An off child holds its place through the ticket until the new generation.
    if chat.record.blocked_reopen.is_some()
        || (task.delegated_by.is_some() && chat.record.process == ChatProcess::Off)
    {
        return Ok(false);
    }
    if task.delegated_by.is_some() && child_stop::pending(tx, &chat.id)? {
        return Ok(false);
    }
    let next = decide_over(tx, chat, task, false, None)?;
    // While a setting is on its way this forecast also makes the task Running.
    Ok(matches!(next, Decided::Send(_) | Decided::Open)
        && (chat.record.direct.is_some()
            || task.delegated_by.is_none()
            || again::room(tx, &chat.id)?.is_ok()))
}

fn decide_over(
    tx: &Transaction<'_>,
    chat: &ChatRow,
    task: &AgentTask,
    held: bool,
    setting: Option<PendingSetting>,
) -> rusqlite::Result<Decided> {
    let record = &chat.record;
    // What needs no body first: most writes end here while an answer streams. A changed setting
    // does not wait for reservations that are stopped.
    let paused = record.paused.or(record.capacity_pause);
    let stopped = paused.is_some() && record.direct.is_none() && setting.is_none();
    if record.turn.is_some() || record.awaiting_turn.is_some() || stopped {
        return Ok(Decided::Nothing);
    }
    let sending = record.compacting.is_some() || chats::sending(tx, &chat.id)?;
    if sending {
        return Ok(Decided::Nothing);
    }
    let rows = chats::unfinished(tx, &chat.id)?;
    let unknown = rows
        .iter()
        .any(|row| row.state == InstructionState::Unknown);
    // One whose body cannot be read is shown, and never goes out: what is behind it goes on.
    let readable = rows.iter().filter(|row| row.stored.is_some());
    let queue: Vec<_> = readable.cloned().map(view).collect();
    let direct = record
        .direct
        .as_deref()
        .filter(|id| queue.iter().any(|row| row.id == *id));
    let next = next_step(&Snapshot {
        process: record.process,
        held: held || record.failure.is_some() || task.state == AgentState::Failed,
        turn: record.turn.is_some(),
        requests: chats::open_requests(tx, &chat.id)?.len(),
        sending,
        paused,
        unknown,
        queue: &queue,
        direct,
        setting,
    });
    Ok(match next {
        Next::Send(id) => {
            let row = rows.into_iter().find(|row| row.id == id);
            row.map_or(Decided::Nothing, |row| Decided::Send(Box::new(row)))
        }
        Next::Open => Decided::Open,
        Next::Set => Decided::Set,
        Next::Reopen => Decided::Reopen,
        Next::Wait => Decided::Nothing,
    })
}

/// Stores that `row` is on its way, before anything is written to the tool.
pub(super) fn mark_sending(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    row: &mut InstructionRow,
) -> rusqlite::Result<()> {
    // A new instruction can finish or be refused before it ever opens a turn.
    // A steer belongs to the open turn. A quiet compaction sends no instruction.
    if chat.record.turn.is_none() {
        chat.record.child_instruction = row
            .stored
            .as_ref()
            .filter(|s| s.by_parent)
            .map(|_| row.id.clone());
        chat.record.last_child_turn = None;
        chat.record.child_not_sent = None;
    }
    chat.record.sends += 1;
    row.state = InstructionState::Sending;
    row.place = i64::try_from(chat.record.sends).unwrap_or(SENT) - SENT;
    if let Some(stored) = &mut row.stored {
        stored.at_ms = now_ms();
        stored.sent_ms = Some(stored.at_ms);
        stored.reason = None;
        stored.in_tool = false;
    }
    chat.record.direct.take_if(|direct| *direct == row.id);
    chats::put_instruction(tx, chat, row)
}

/// What the user changes. Every check comes before the first write.
pub(super) fn change(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    task: &AgentTask,
    p: &ChangeQueue,
    features: ChatFeatures,
    paths: &Paths,
) -> std::result::Result<(), Refusal> {
    if p.generation != chat.generation {
        return Err(AgentsError::ChatChanged {
            generation: chat.generation,
        }
        .into());
    }
    // The row the user saw, in one of `states`.
    let seen = |instruction: &str, version: Option<u32>, states: &[InstructionState]| {
        let row = chats::instruction(tx, instruction)?
            .filter(|(of, row)| {
                *of == p.id
                    && states.contains(&row.state)
                    && version.is_none_or(|version| version == row.version)
            })
            .map(|(_, row)| row);
        row.ok_or_else(|| Refusal::from(AgentsError::InstructionChanged {}))
    };
    const EDITABLE: [InstructionState; 2] = [InstructionState::Queued, InstructionState::Refused];
    match &p.change {
        QueueChange::Edit {
            instruction,
            version,
            content,
        } => {
            let mut row = seen(instruction, Some(*version), &EDITABLE)?;
            check_content(content, features, chat.record.commands.as_deref())?;
            check_room(
                &chats::unfinished(tx, &chat.id)?,
                content,
                Some(instruction),
            )?;
            let takes = send_images::takes(chat, features.images);
            send_images::check(tx, paths, &chat.id, content, takes)?;
            row.state = InstructionState::Queued;
            row.version += 1;
            row.stored = Some(StoredInstruction {
                by_parent: false,
                content: content.clone(),
                reason: None,
                at_ms: now_ms(),
                in_tool: false,
                sent_with: None,
                sent_ms: None,
            });
            chats::put_instruction(tx, chat, &row)?;
            send_images::keep(tx, content)?;
        }
        QueueChange::Remove {
            instruction,
            version,
        } => {
            let mut row = seen(instruction, Some(*version), &EDITABLE)?;
            row.state = InstructionState::Withdrawn;
            if chat.record.child_instruction.as_ref() == Some(instruction) {
                chat.record.child_not_sent = Some(crate::delegation::send::NotSent::Removed);
                chat.record.new_child_news = true;
            }
            chat.record.direct.take_if(|direct| direct == instruction);
            chats::put_instruction(tx, chat, &row)?;
            end_empty_stop(tx, chat)?;
        }
        QueueChange::Pause => stop(&mut chat.record, PauseReason::User),
        QueueChange::Resume => {
            if task.state == AgentState::Failed {
                return Err(AgentsError::ChatOff {}.into());
            }
            let paused = chat.record.paused;
            let capacity = chat.record.capacity_pause;
            if chat.record.blocked_reopen.is_none() {
                chat.record.paused = None;
                chat.record.capacity_pause = None;
            }
            if task.delegated_by.is_some() {
                let next = decide_over(tx, chat, task, false, settings::setting(&chat.record))?;
                if matches!(next, Decided::Open | Decided::Send(_) | Decided::Reopen)
                    && let Err(full) = again::room(tx, &chat.id)?
                {
                    chat.record.paused = paused;
                    chat.record.capacity_pause = capacity;
                    return Err(AgentsError::from(full).into());
                }
            }
            if chat.record.paused.is_none() {
                chat.record.interrupted_under_trust = false;
            }
        }
        QueueChange::Settle {
            instruction,
            delivered,
        } => {
            let mut row = seen(instruction, None, &[InstructionState::Unknown])?;
            row.state = if *delivered {
                InstructionState::Accepted
            } else {
                InstructionState::Withdrawn
            };
            let at_ms = now_ms();
            if let Some(stored) = &mut row.stored {
                stored.at_ms = at_ms;
            }
            chats::put_instruction(tx, chat, &row)?;
            end_empty_stop(tx, chat)?;
            // Without an item the text would be nowhere.
            if let (true, Some(stored)) = (*delivered, row.stored) {
                if let Some(conversation) = &mut chat.record.conversation {
                    conversation.used = true;
                }
                user(tx, chat, &row.id, stored.content, at_ms, None)?;
            }
        }
    }
    Ok(())
}

impl AgentsService {
    pub async fn change_queue(&self, p: ChangeQueue) -> Result<ChatQueue> {
        let id = p.id.clone();
        self.chats
            .ask(&id, |reply| ActorMessage::Queue { request: p, reply })
            .await
    }
}

impl Ask<ChatQueue> {
    pub(super) fn change(mut p: ChangeQueue, features: ChatFeatures, paths: Paths) -> Self {
        Ask {
            delegated: None,
            sends: match p.change {
                QueueChange::Resume => Sends::Waiting,
                QueueChange::Settle { .. } => Sends::Settled,
                _ => Sends::Nothing,
            },
            generation: p.generation,
            trust: p.trust.take(),
            ends: p.confirmed.take().filter(|_| p.stop_running),
            act: Box::new(move |tx, chat, task, _| {
                change(tx, chat, task, &p, features, &paths).map(|()| None)
            }),
            answer: Arc::new(chat_queue),
        }
    }
}
