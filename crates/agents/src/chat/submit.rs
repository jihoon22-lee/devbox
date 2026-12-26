//! `agents.submit`: an instruction of the app, stored once under its request number.

use super::{
    actor::{ActorMessage, Ask, Sends},
    model::*,
    queue::{mark_sending, stop, view},
    send_images,
    store::{self as chats, ChatRow, InstructionRow, content_hash},
};
use crate::{
    delegation::again,
    limits::{self, INPUT_BYTES},
    model::{AgentTask, AgentsError},
    service::{AgentsService, Result, now_ms},
    state::AgentState,
};
use devbox_core::Paths;
use devbox_harness::adapter::{ChatCommand, ChatContent, ChatFeatures, Command};
use devbox_protocol::{Fail, Internal};
use rusqlite::{Connection, Transaction};
use std::sync::Arc;

/// The most text the reservations hold together.
const QUEUED_BYTES: usize = 1024 * 1024;

/// Why a request of the app is not carried out.
#[derive(Debug)]
pub(super) enum Refusal {
    Domain(AgentsError),
    Sql(rusqlite::Error),
}

impl From<AgentsError> for Refusal {
    fn from(error: AgentsError) -> Self {
        Self::Domain(error)
    }
}

impl From<rusqlite::Error> for Refusal {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sql(error)
    }
}

fn bytes(content: &ChatContent) -> usize {
    match content {
        ChatContent::Text { text, .. } => text.len(),
        ChatContent::Command { name, args } => name.len() + args.len(),
    }
}

/// Whether a tool that reads commands from its input would read this text as one.
pub(crate) fn reads_as_command(text: &str) -> bool {
    text.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
        .starts_with('/')
}

/// Control characters are fine: the text goes as JSON, not into a terminal.
pub(super) fn check_content(
    content: &ChatContent,
    features: ChatFeatures,
    commands: Option<&[ChatCommand]>,
) -> std::result::Result<(), AgentsError> {
    if bytes(content) > INPUT_BYTES {
        return Err(AgentsError::InputTooLarge {
            limit_bytes: INPUT_BYTES as u32,
        });
    }
    match content {
        ChatContent::Text { text, .. } if text.trim().is_empty() => Err(AgentsError::InvalidInput),
        ChatContent::Text { text, .. } if features.slash_text && reads_as_command(text) => {
            Err(AgentsError::TextMayBeCommand {})
        }
        ChatContent::Command { name, .. }
            if !commands.is_some_and(|known| known.iter().any(|command| command.name == *name)) =>
        {
            Err(AgentsError::CommandUnknown { name: name.clone() })
        }
        _ => Ok(()),
    }
}

/// Room for `content` among the reservations; `replaces` is the one it takes the place of.
pub(super) fn check_room(
    c: &Connection,
    chat: &str,
    content: &ChatContent,
    replaces: Option<&str>,
) -> std::result::Result<(), Refusal> {
    let waiting: usize = chats::unfinished(c, chat)?
        .iter()
        .filter(|row| row.state == InstructionState::Queued && Some(row.id.as_str()) != replaces)
        .filter_map(|row| row.stored.as_ref())
        .map(|stored| bytes(&stored.content))
        .sum();
    if waiting + bytes(content) > QUEUED_BYTES {
        return Err(AgentsError::InputTooLarge {
            limit_bytes: QUEUED_BYTES as u32,
        }
        .into());
    }
    Ok(())
}

/// The row this request number made before, when it asked for the same.
pub(super) fn same(
    c: &Connection,
    p: &SubmitInstruction,
) -> std::result::Result<Option<InstructionRow>, Refusal> {
    let Some((of, row)) = chats::instruction(c, &p.request_id)? else {
        return Ok(None);
    };
    if of != p.id || row.hash != content_hash(&p.content, &p.how)? {
        return Err(AgentsError::InstructionReused {}.into());
    }
    Ok(Some(row))
}

/// Checks and stores a new instruction. Every check comes before the first write. A steering
/// instruction is answered for the actor to write at once; the others wait for `next_step`.
pub(super) fn submit(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    task: &AgentTask,
    p: &SubmitInstruction,
    features: ChatFeatures,
    paths: &Paths,
    linked: bool,
) -> std::result::Result<Option<Command>, Refusal> {
    store_send(
        tx,
        chat,
        task,
        p,
        features,
        paths,
        Origin::Window { linked },
    )
}

enum Origin {
    Window { linked: bool },
    Parent,
}

fn store_send(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    task: &AgentTask,
    p: &SubmitInstruction,
    features: ChatFeatures,
    paths: &Paths,
    origin: Origin,
) -> std::result::Result<Option<Command>, Refusal> {
    // Again: the same request may have arrived while this one was on its way.
    if same(tx, p)?.is_some() {
        return Ok(None);
    }
    if p.generation != chat.generation {
        return Err(AgentsError::ChatChanged {
            generation: chat.generation,
        }
        .into());
    }
    if task.state == AgentState::Failed {
        return Err(AgentsError::ChatOff {}.into());
    }
    check_content(&p.content, features, chat.record.commands.as_deref())?;
    // No tool takes them into a running turn.
    let takes =
        send_images::takes(chat, features.images) && !matches!(p.how, SubmitHow::Steer { .. });
    send_images::check(tx, paths, &chat.id, &p.content, takes)?;
    let rows = chats::unfinished(tx, &chat.id)?;
    match &p.how {
        SubmitHow::Send => {
            let busy = chat.record.turn.is_some()
                || chat.record.awaiting_turn.is_some()
                // An unreadable one never goes out, so it holds nothing up.
                || chat.record.direct.as_ref().is_some_and(|direct| {
                    let readable = |row: &&InstructionRow| row.stored.is_some();
                    rows.iter().filter(readable).any(|row| row.id == *direct)
                })
                || rows
                    .iter()
                    .any(|row| row.state == InstructionState::Sending)
                || !chats::open_requests(tx, &chat.id)?.is_empty();
            if busy {
                return Err(AgentsError::TurnRunning {}.into());
            }
            again::room(tx, &chat.id)?.map_err(AgentsError::from)?;
        }
        SubmitHow::Queue => check_room(tx, &chat.id, &p.content, None)?,
        SubmitHow::Steer { turn } => {
            if task.delegated_by.is_some() && crate::delegation::stop::pending(tx, &chat.id)? {
                return Err(AgentsError::TurnOver {}.into());
            }
            if matches!(p.content, ChatContent::Command { .. }) {
                return Err(AgentsError::InvalidInput.into());
            }
            // A turn that is being stopped takes nothing more.
            let steerable = |open: &&OpenTurn| open.id == *turn && chat.record.stopping.is_none();
            let Some(open) = chat.record.turn.as_ref().filter(steerable) else {
                return Err(AgentsError::TurnOver {}.into());
            };
            if !features.steer || open.quiet {
                return Err(AgentsError::SteerUnavailable {}.into());
            }
            if !matches!(origin, Origin::Window { linked: true }) {
                return Err(AgentsError::ChatOff {}.into());
            }
        }
    }
    let last = rows.iter().map(|row| row.place).max().unwrap_or(0);
    let mut row = InstructionRow {
        id: p.request_id.clone(),
        place: last.max(0) + 1,
        state: InstructionState::Queued,
        version: 1,
        hash: content_hash(&p.content, &p.how)?,
        stored: Some(StoredInstruction {
            by_parent: matches!(origin, Origin::Parent),
            content: p.content.clone(),
            reason: None,
            at_ms: now_ms(),
            in_tool: false,
            sent_with: None,
            sent_ms: None,
        }),
    };
    if let SubmitHow::Steer { turn } = &p.how {
        mark_sending(tx, chat, &mut row)?;
        return Ok(Some(Command::Steer {
            id: row.id,
            turn: turn.clone(),
            content: p.content.clone(),
        }));
    }
    chats::put_instruction(tx, chat, &row)?;
    send_images::keep(tx, &p.content)?;
    if p.how == SubmitHow::Send {
        if task.delegated_by.is_some() {
            crate::delegation::stop::clear(tx, &chat.id)?;
        }
        chat.record.direct = Some(row.id);
    } else if let Some(reason) = chat.record.blocked_reopen {
        stop(&mut chat.record, reason);
    }
    Ok(None)
}

impl AgentsService {
    pub async fn submit(&self, p: SubmitInstruction) -> Result<QueuedInstruction> {
        limits::identity(&p.request_id)?;
        // Before every other check: a window that lost the answer gets the same row, also when
        // the task is closed or opened again by now.
        let asked = p.clone();
        let found = self
            .db
            .read(move |tx| match same(tx, &asked) {
                Ok(row) => Ok(Ok(row)),
                Err(Refusal::Domain(error)) => Ok(Err(error)),
                Err(Refusal::Sql(error)) => Err(error),
            })
            .await
            .internal("read instruction")?
            .map_err(Fail::Domain)?;
        if let Some(row) = found {
            return Ok(view(row));
        }
        let id = p.id.clone();
        self.chats
            .ask(&id, |reply| ActorMessage::Submit { request: p, reply })
            .await
    }
}

impl Ask<QueuedInstruction> {
    pub(super) fn submit(p: SubmitInstruction, features: ChatFeatures, paths: Paths) -> Self {
        Self::submit_to(p, features, paths, None)
    }

    pub(super) fn submit_to(
        p: SubmitInstruction,
        features: ChatFeatures,
        paths: Paths,
        adapter: Option<&dyn devbox_harness::adapter::Adapter>,
    ) -> Self {
        let ended =
            matches!(&p.how, SubmitHow::Steer{turn} if adapter.is_some_and(|a|!a.can_steer(turn)));
        Self::from_request(p, features, paths, ended, None)
    }

    fn from_request(
        mut p: SubmitInstruction,
        features: ChatFeatures,
        paths: Paths,
        ended: bool,
        guard: Option<crate::delegation::run::SendChild>,
    ) -> Self {
        let request = p.request_id.clone();
        Ask {
            sends: match p.how {
                SubmitHow::Send => Sends::Now,
                SubmitHow::Queue => Sends::Reserved,
                SubmitHow::Steer { .. } => Sends::Nothing,
            },
            generation: p.generation,
            trust: p.trust.take(),
            ends: p.confirmed.take().filter(|_| p.stop_running),
            act: Box::new(move |tx, chat, task, linked| {
                // Already stored requests keep their original answer.
                if ended && p.generation == chat.generation && same(tx, &p)?.is_none() {
                    return Err(AgentsError::TurnOver {}.into());
                }
                if let Some(guard) = guard {
                    guard.check(tx, chat, task).map_err(Refusal::from)?;
                    store_send(tx, chat, task, &p, features, &paths, Origin::Parent)
                } else {
                    submit(tx, chat, task, &p, features, &paths, linked)
                }
            }),
            answer: Arc::new(move |tx, _| {
                let row = chats::instruction(tx, &request)?;
                row.map(|(_, row)| view(row))
                    .ok_or(rusqlite::Error::QueryReturnedNoRows)
            }),
        }
    }
}

impl AgentsService {
    pub(crate) async fn submit_child(
        &self,
        request: SubmitInstruction,
        features: ChatFeatures,
        guard: crate::delegation::run::SendChild,
    ) -> Result<QueuedInstruction> {
        limits::identity(&request.request_id)?;
        let id = request.id.clone();
        let ask = Ask::from_request(request, features, self.paths.clone(), false, Some(guard));
        self.chats
            .ask(&id, |reply| ActorMessage::Delegate {
                ask: Box::new(ask),
                reply,
            })
            .await
    }
}
