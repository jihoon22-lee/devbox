//! `agents.respond` and `agents.interrupt`: what the user answers and stops.

use super::{
    actor::{ActorMessage, Ask, Sends},
    model::*,
    queue::pause,
    store::{self as chats, ChatRow},
    submit::Refusal,
};
use crate::{
    delegation::{seats, stop},
    model::AgentsError,
    service::{AgentsService, Result, now_ms},
};
use devbox_harness::{
    adapter::Command,
    model::{
        ChatAnswer, ChatAsk, ChatChoice, ChatItemBody, ChatRequest, FieldAnswer, OPTION,
        RequestState, check_answer,
    },
};
use devbox_protocol::Done;
use rusqlite::Transaction;
use std::sync::Arc;

/// The answer as it is stored: without the values of secret fields.
fn redacted(ask: &ChatAsk, answer: &ChatAnswer) -> ChatAnswer {
    let mut kept = answer.clone();
    if let (ChatAsk::Question { fields, .. }, ChatAnswer::Fields { fields: given }) =
        (ask, &mut kept)
    {
        for answer in given {
            if fields
                .iter()
                .any(|field| field.secret && field.name == answer.name)
            {
                answer.values.iter_mut().for_each(String::clear);
            }
        }
    }
    kept
}

pub(super) fn same_generation(
    chat: &ChatRow,
    generation: u32,
) -> std::result::Result<(), AgentsError> {
    if generation == chat.generation {
        Ok(())
    } else {
        Err(AgentsError::ChatChanged {
            generation: chat.generation,
        })
    }
}

/// Every check comes before the write. The answer to give the tool, unless it has it already.
pub(super) fn respond(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    p: &RespondRequest,
    linked: bool,
) -> std::result::Result<Option<Command>, Refusal> {
    same_generation(chat, p.generation)?;
    if !linked {
        return Err(AgentsError::ChatOff {}.into());
    }
    let closed = || Refusal::from(AgentsError::RequestClosed {});
    let mut row = chats::item(tx, &chat.id, &p.request)?
        .filter(|row| row.open)
        .ok_or_else(closed)?;
    let ChatItemBody::Request(request) = &mut row.stored.item else {
        return Err(closed());
    };
    let kept = redacted(&request.ask, &p.answer);
    match &request.state {
        RequestState::Open => {}
        // A window that lost the response asks again.
        RequestState::Answering { answer } if redacted(&request.ask, answer) == kept => {
            return Ok(None);
        }
        _ => return Err(closed()),
    }
    let turn = row.stored.turn.as_deref();
    let of_open = turn.is_some() && turn == chat.record.turn.as_ref().map(|open| open.id.as_str());
    let choice = match p.answer {
        ChatAnswer::Choice { choice } => Some(choice),
        ChatAnswer::Fields { .. } => None,
    };
    // While a stop is out nothing is allowed, a subagent's request neither.
    if !request.refused_by(&p.answer)
        && (chat.record.stopping.is_some() || stop::pending(tx, &chat.id)?)
    {
        return Err(closed());
    }
    if p.shown != request.shown() {
        return Err(AgentsError::RequestChanged {}.into());
    }
    check_answer(request, &p.answer).map_err(|field| AgentsError::AnswerInvalid { field })?;
    if choice == Some(ChatChoice::RefuseAndStop) {
        if !of_open {
            pause(tx, chat, PauseReason::Interrupted)?;
        // Where the card does not offer it, the tool declines and goes on.
        } else if request.answers.contains(&ChatChoice::RefuseAndStop) {
            chat.record.stop_answers.push(p.request.clone());
            chat.record.stopping.get_or_insert_with(now_ms);
            pause(tx, chat, PauseReason::Interrupted)?;
        }
    }
    request.state = RequestState::Answering { answer: kept };
    chats::put_item(tx, chat, &row.key, true, &row.stored)?;
    Ok(Some(Command::Answer {
        request: p.request.clone(),
        answer: p.answer.clone(),
    }))
}

/// Every check comes before the write. What to tell the tool, unless there is nothing to tell.
pub(super) fn interrupt(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    p: &InterruptChat,
    linked: bool,
) -> std::result::Result<Option<Command>, Refusal> {
    same_generation(chat, p.generation)?;
    let off = || Refusal::from(AgentsError::ChatOff {});
    match &p.what {
        InterruptWhat::Everything {} | InterruptWhat::Instruction { .. } => {
            let child = tx
                .prepare_cached("SELECT 1 FROM agents_children WHERE task=?1 AND state='bound'")?
                .exists([&chat.id])?;
            // Check the waiting instruction before pausing any reservations.
            if (child && !seats::busy(tx, &chat.id)?)
                || (matches!(p.what, InterruptWhat::Instruction { .. })
                    && (!child || seats::stop_choice(tx, chat)?.as_ref() != Some(&p.what)))
            {
                return Err(AgentsError::TurnOver {}.into());
            }
            let at_ms = now_ms();
            let command = everything(tx, chat, linked, at_ms)?;
            chat.record.halts = Some(stop::stop_with_children(tx, chat, at_ms)?);
            Ok(command)
        }
        InterruptWhat::Turn { turn } => {
            if chat
                .record
                .turn
                .as_ref()
                .is_none_or(|open| open.id != *turn)
            {
                return Err(AgentsError::TurnOver {}.into());
            }
            // A stop asked with an answer does not count: the tool may go on after it.
            if chat.record.interrupting {
                return Ok(None);
            }
            if !linked {
                return Err(off());
            }
            let at_ms = now_ms();
            if let Some(confirmed) = &p.children {
                let running = stop::running(tx, &chat.id)?;
                if running.iter().any(|child| !confirmed.contains(&child.id)) {
                    return Err(AgentsError::ChildrenChanged { running }.into());
                }
            }
            let command = everything(tx, chat, true, at_ms)?;
            chat.record.halts = Some(stop::stop_with_children(tx, chat, at_ms)?);
            Ok(command)
        }
        InterruptWhat::Work { work } => {
            let all = chat.record.work.as_deref().unwrap_or_default();
            if !all
                .iter()
                .any(|running| running.id == *work && running.can_cancel != Some(false))
            {
                return Ok(None);
            }
            if !linked {
                return Err(off());
            }
            Ok(Some(Command::EndWork { work: work.clone() }))
        }
    }
}

/// An opening can finish. Its unsent instruction must remain a reservation.
fn everything(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    linked: bool,
    at_ms: i64,
) -> rusqlite::Result<Option<Command>> {
    super::queue::interrupted(tx, chat)?;
    let record = &mut chat.record;
    if record.interrupting {
        return Ok(None);
    }
    if record.turn.is_some() || record.awaiting_turn.is_some() || chats::sending(tx, &chat.id)? {
        if record.interrupt_delivery == Some(InterruptDelivery::Failed) {
            // The user explicitly asked again.
            record.interrupt_delivery = None;
        }
        record.stopping = Some(at_ms);
        if linked && let Some(turn) = &record.turn {
            record.interrupting = true;
            return Ok(Some(Command::Interrupt {
                turn: turn.id.clone(),
            }));
        }
    }
    Ok(None)
}

/// The user may have sent a new instruction since the parent marked this child.
pub(super) fn halt(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    linked: bool,
) -> rusqlite::Result<Option<Command>> {
    if !stop::pending(tx, &chat.id)? {
        return Ok(None);
    }
    halt_marked(tx, chat, linked)
}

fn halt_marked(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    linked: bool,
) -> rusqlite::Result<Option<Command>> {
    if chat.record.interrupt_delivery == Some(InterruptDelivery::Failed) {
        return Ok(None);
    }
    let at_ms = chat.record.stopping.unwrap_or_else(now_ms);
    everything(tx, chat, linked, at_ms)
}

/// The turn arrived after the stop, or the host is reachable again.
pub(super) fn deferred(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
) -> rusqlite::Result<Option<Command>> {
    let r = &chat.record;
    if let Some(at_ms) = r.stopping
        && !r.interrupting
        && (r.stop_answers.is_empty() || r.interrupt_delivery == Some(InterruptDelivery::Retried))
        && r.turn.is_some()
    {
        return everything(tx, chat, true, at_ms);
    }
    Ok(None)
}

/// A child may open another turn on the same connection while a steer or compaction
/// keeps its marker alive. Check it before choosing any new work.
pub(super) fn due(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    task: &crate::AgentTask,
) -> rusqlite::Result<Vec<Command>> {
    let mut commands = Vec::new();
    if task.delegated_by.is_some() && stop::pending(tx, &chat.id)? {
        commands.extend(halt_marked(tx, chat, true)?);
        refuse_unscoped(tx, chat, &mut commands)?;
    } else {
        commands.extend(deferred(tx, chat)?);
    }
    Ok(commands)
}

/// An adapter can detach a request from the turn. Its end will no longer close the card.
fn refuse_unscoped(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    commands: &mut Vec<Command>,
) -> rusqlite::Result<()> {
    for mut row in chats::open_requests(tx, &chat.id)? {
        if row.stored.turn.is_some() {
            continue;
        }
        let ChatItemBody::Request(request) = &mut row.stored.item else {
            continue;
        };
        if request.state != RequestState::Open {
            continue;
        }
        let open = if let Some(answer) = refusal(request) {
            request.state = RequestState::Answering {
                answer: answer.clone(),
            };
            commands.push(Command::Answer {
                request: row.key.clone(),
                answer,
            });
            true
        } else {
            request.state = RequestState::Gone;
            false
        };
        chats::put_item(tx, chat, &row.key, open, &row.stored)?;
    }
    Ok(())
}

fn refusal(request: &ChatRequest) -> Option<ChatAnswer> {
    for choice in [ChatChoice::Refuse, ChatChoice::RefuseAndStop] {
        if request.answers.contains(&choice) {
            return Some(ChatAnswer::Choice { choice });
        }
    }
    if !matches!(request.ask, ChatAsk::Permission { .. }) {
        return None;
    }
    let option = request.options.iter().find(|option| option.refuses)?;
    if request
        .options
        .iter()
        .any(|other| other.value == option.value && !other.refuses)
    {
        return None;
    }
    let answer = ChatAnswer::Fields {
        fields: vec![FieldAnswer {
            name: OPTION.into(),
            values: vec![option.value.clone()],
        }],
    };
    check_answer(request, &answer).ok()?;
    Some(answer)
}

impl AgentsService {
    pub async fn respond(&self, p: RespondRequest) -> Result<Done> {
        let id = p.id.clone();
        self.chats
            .ask(&id, |reply| ActorMessage::Respond { request: p, reply })
            .await?;
        Ok(self.done())
    }

    pub async fn interrupt(&self, p: InterruptChat) -> Result<Done> {
        let id = p.id.clone();
        self.chats
            .ask(&id, |reply| ActorMessage::Interrupt { request: p, reply })
            .await?;
        Ok(self.done())
    }

    pub(super) fn done(&self) -> Done {
        Done {
            rev: self.db.rev().to_string(),
        }
    }
}

impl Ask<()> {
    pub(super) fn halt() -> Self {
        Ask {
            delegated: None,
            sends: Sends::Nothing,
            // An internal stop follows the child across generations.
            generation: 0,
            trust: None,
            ends: None,
            act: Box::new(|tx, chat, _, linked| Ok(halt(tx, chat, linked)?)),
            answer: Arc::new(|_, _| Ok(())),
        }
    }

    pub(super) fn respond(p: RespondRequest) -> Self {
        Ask {
            delegated: None,
            sends: Sends::Nothing,
            generation: p.generation,
            trust: None,
            ends: None,
            act: Box::new(move |tx, chat, _, linked| respond(tx, chat, &p, linked)),
            answer: Arc::new(|_, _| Ok(())),
        }
    }

    pub(super) fn interrupt(p: InterruptChat) -> Self {
        Ask {
            delegated: None,
            sends: Sends::Nothing,
            generation: p.generation,
            trust: None,
            ends: None,
            act: Box::new(move |tx, chat, _, linked| interrupt(tx, chat, &p, linked)),
            answer: Arc::new(|_, _| Ok(())),
        }
    }
}
