//! A held seat counts immediately. Only binding it in the task's own transaction
//! makes the charge permanent.
use super::{
    PairPlace, RUNNING, Recheck, STARTS,
    store::{Seen, StoredPair, delegation},
};
use crate::{
    AgentMode, AgentTask, ChatProcess, RunningSeat, TaskRef,
    chat::store::{self as chats, ChatRow, ReadChat},
    reserve::named_family,
    state::AgentState,
    store,
};
use devbox_harness::{
    adapter::older,
    rights::{Rights, delegates_from, reach},
};
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub(crate) use Refusal as No;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    Off,
    Version,
    Stopping,
    NoTurn,
    Child,
    UnknownTarget,
    UnknownChild,
    InTerminal,
    ChildSettings,
    ChildModel,
    ChildFolder,
    NotResting,
    Confirm(Recheck),
    Permission,
    Shared(TaskRef),
    Used,
    Busy,
    Failed(String),
}

#[derive(Debug, PartialEq, Clone)]
pub(crate) struct Caller {
    pub parent: String,
    pub generation: u32,
    pub turn: String,
    pub call: String,
}

pub(crate) struct Seat {
    pub from: Caller,
    pub number: u32,
    pub request: String,
    pub pair: String,
}

/// Keep the confirmation that applies to this child even after the parent
/// removes the target or confirms a different one.
#[derive(Serialize, Deserialize)]
pub(crate) struct Body {
    pub call: String,
    pub turn: String,
    pub generation: u32,
    pub pair: String,
    pub confirmed: StoredPair,
    /// The path and identity of the checkout, independent of its project root.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checkout: Option<(String, String)>,
}

impl Body {
    pub(crate) fn work_id(&self, path: &str) -> Option<&str> {
        let seen = &self.confirmed.seen;
        let (folder, id) = match self.confirmed.pair.place {
            PairPlace::Folder { .. } => (&seen.folder, &seen.folder_id),
            PairPlace::Project { .. } => {
                let (work, id) = self.checkout.as_ref()?;
                (work, id)
            }
        };
        (folder == path).then_some(id)
    }
}

fn read_body(row: &rusqlite::Row<'_>) -> rusqlite::Result<Body> {
    serde_json::from_str(&row.get::<_, String>(0)?).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })
}

pub(crate) fn bound(tx: &Transaction<'_>, task: &str) -> rusqlite::Result<Body> {
    tx.query_row(
        "SELECT body FROM agents_children WHERE task=?1 AND state='bound'",
        [task],
        read_body,
    )
}

pub(crate) fn for_opening(
    tx: &Transaction<'_>,
    id: &str,
    needs_check: bool,
    direct: Option<&str>,
    resume: bool,
) -> rusqlite::Result<Option<Body>> {
    let delegated = if needs_check {
        true
    } else if let Some(instruction) = direct {
        chats::instruction(tx, instruction)?
            .filter(|(owner, _)| owner == id)
            .and_then(|(_, row)| row.stored)
            .ok_or(rusqlite::Error::QueryReturnedNoRows)?
            .by_parent
    } else {
        resume
            && chats::unfinished(tx, id)?
                .into_iter()
                .filter(|row| row.state == crate::InstructionState::Queued)
                .find_map(|row| row.stored)
                .is_some_and(|s| s.by_parent)
    };
    delegated.then(|| bound(tx, id)).transpose()
}

/// A confirmed model edit gets a fresh target ID. Keep existing children attached
/// only when every other part of their grant is unchanged.
pub(super) fn reconfirm_models(
    tx: &Transaction<'_>,
    before: &super::store::DelegationRow,
    choices: &[super::PairChoice],
    after: &super::store::Stored,
) -> rusqlite::Result<()> {
    for (choice, next) in choices.iter().zip(&after.pairs) {
        let Some(id) = choice
            .id
            .as_ref()
            .filter(|id| choice.confirm && **id != next.pair.id)
        else {
            continue;
        };
        let Some(old) = before.stored.pairs.iter().find(|old| old.pair.id == *id) else {
            continue;
        };
        let mut edited = old.clone();
        edited.pair.id.clone_from(&next.pair.id);
        edited.pair.name.clone_from(&next.pair.name);
        edited
            .pair
            .settings
            .model
            .clone_from(&next.pair.settings.model);
        edited
            .pair
            .settings
            .effort
            .clone_from(&next.pair.settings.effort);
        if edited != *next || old.unknown() {
            continue;
        }
        let body = serde_json::to_string(next)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        tx.execute(
            "UPDATE agents_children SET body=json_set(body,'$.pair',?3,'$.confirmed',json(?4))
             WHERE parent=?1 AND state='bound' AND json_extract(body,'$.pair')=?2",
            params![before.parent, id, next.pair.id, body],
        )?;
    }
    Ok(())
}

pub(crate) fn may(tx: &Transaction<'_>, from: &Caller) -> rusqlite::Result<Result<(), No>> {
    let id = &from.parent;
    if !delegation(tx, id)?.is_some_and(|row| row.enabled) {
        return Ok(Err(No::Off));
    }
    let Some(task) = store::get(tx, id)? else {
        return Ok(Err(No::Off));
    };
    if task.imported
        || task.state == AgentState::Closed
        || task.mode != AgentMode::Chat
        || task.was_chat
    {
        return Ok(Err(No::Off));
    }
    if super::is_child(tx, &task)? {
        return Ok(Err(No::Child));
    }
    let ReadChat::Found(chat) = chats::read(tx, id)? else {
        return Ok(Err(No::NoTurn));
    };
    let record = &chat.record;
    let version = named_family(&record.tool)
        .and_then(|family| older(record.version.as_deref()?, delegates_from(family)));
    if version != Some(false) {
        return Ok(Err(No::Version));
    }
    if record.stopping.is_some() {
        return Ok(Err(No::Stopping));
    }
    if chat.generation != from.generation
        || from.turn.is_empty()
        || record.turn.as_ref().is_none_or(|turn| turn.id != from.turn)
        || !tx
            .prepare(
                "SELECT 1 FROM agents_calls WHERE parent=?1 AND generation=?2
             AND call=?3 AND state='asked' AND turn=?4 AND json_extract(body,'$.deferred') IS NULL",
            )?
            .exists(params![id, from.generation, from.call, from.turn])?
    {
        return Ok(Err(No::NoTurn));
    }
    Ok(Ok(()))
}

pub(crate) fn target(
    tx: &Transaction<'_>,
    parent: &str,
    pair: &str,
) -> rusqlite::Result<Result<(String, StoredPair), No>> {
    let Some(row) = delegation(tx, parent)?.filter(|row| row.enabled) else {
        return Ok(Err(No::Off));
    };
    let Some(stored) = row.stored.pairs.into_iter().find(|p| p.pair.id == pair) else {
        return Ok(Err(No::UnknownTarget));
    };
    // Recheck in the hold, bind and follow-up writes. Stopping a child
    // requires the caller's grant but never needs to select a target.
    if super::ends::preview(tx, parent, Some(&row.line))?.is_err() {
        return Ok(Err(super::run::failed()));
    }
    Ok(Ok((row.line, stored)))
}

fn allowed(chat: &ChatRow, target: &StoredPair) -> bool {
    !target.unknown()
        && parent_step(&chat.record)
            .is_some_and(|step| target.pair.step <= step.min(target.pair.cap))
}

pub(super) fn parent_step(record: &crate::ChatRecord) -> Option<Rights> {
    let family = named_family(&record.tool)?;
    let step = |mode: &str| reach(family, mode).map(|r| r.parent);
    let reported = record
        .reported
        .permission
        .as_ref()
        .and_then(|p| p.value.as_deref())
        .and_then(step);
    let chosen = record.chosen.permission.as_deref().and_then(step);
    Some(reported?.min(chosen?))
}

pub(crate) fn hold(
    tx: &Transaction<'_>,
    parent: &mut ChatRow,
    from: &Caller,
    checked: &StoredPair,
) -> rusqlite::Result<Result<Seat, No>> {
    // Keep the original refusal order even if the call expired alongside
    // a settings edit. Both checks use the same transaction and target.
    let pair = checked.pair.id.as_str();
    let current = target(tx, &from.parent, pair)?;
    if let Ok((_, confirmed)) = &current
        && confirmed != checked
    {
        return Ok(Err(No::Confirm(Recheck::Settings)));
    }
    if let Err(no) = may(tx, from)? {
        return Ok(Err(no));
    }
    let (line, confirmed) = match current {
        Ok(found) => found,
        Err(no) => return Ok(Err(no)),
    };
    if !allowed(parent, &confirmed) {
        return Ok(Err(No::Permission));
    }
    let used: u32 = tx.query_row(
        "SELECT used FROM agents_lines WHERE line=?1",
        [&line],
        |r| r.get(0),
    )?;
    if used >= STARTS {
        return Ok(Err(No::Used));
    }
    if running(tx, &line, None)?.len() >= RUNNING as usize {
        return Ok(Err(No::Busy));
    }
    let body = Body {
        checkout: None,
        call: from.call.clone(),
        turn: from.turn.clone(),
        generation: from.generation,
        pair: pair.into(),
        confirmed,
    };
    let encoded = serde_json::to_string(&body)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    let request = format!("delegate-{}", uuid::Uuid::new_v4());
    tx.execute("UPDATE agents_lines SET used=used+1 WHERE line=?1", [&line])?;
    let number = tx.query_row(
        "INSERT INTO agents_children(parent,number,line,state,request,body)
        VALUES (?1,(SELECT COALESCE(MAX(number),0)+1 FROM agents_children WHERE parent=?1),?2,'held',?3,?4)
        RETURNING number",
        params![from.parent, line, request, encoded],
        |r| r.get(0),
    )?;
    parent.record.announce = true;
    Ok(Ok(Seat {
        from: from.clone(),
        number,
        request,
        pair: pair.into(),
    }))
}

pub(crate) fn bind(
    tx: &Transaction<'_>,
    seat: &Seat,
    seen: &Seen,
    child: &mut AgentTask,
) -> rusqlite::Result<Result<(), No>> {
    let from = &seat.from;
    if let Err(no) = may(tx, from)? {
        return Ok(Err(no));
    }
    let (line, current) = match target(tx, &from.parent, &seat.pair)? {
        Ok(found) => found,
        Err(no) => return Ok(Err(no)),
    };
    let held = tx
        .query_row(
            "SELECT body FROM agents_children WHERE parent=?1 AND number=?2
         AND line=?3 AND request=?4 AND state='held'",
            params![from.parent, seat.number, line, seat.request],
            read_body,
        )
        .optional()?;
    let Some(body) = held else {
        return Ok(Err(No::NoTurn));
    };
    if body.turn != from.turn
        || body.generation != from.generation
        || body.call != from.call
        || body.pair != seat.pair
    {
        return Ok(Err(No::NoTurn));
    }
    let ReadChat::Found(chat) = chats::read(tx, &from.parent)? else {
        return Ok(Err(No::NoTurn));
    };
    if !allowed(&chat, &current) {
        return Ok(Err(No::Permission));
    }
    if &current.seen != seen || current != body.confirmed {
        return Ok(Err(No::Confirm(Recheck::Settings)));
    }
    let pair = current.pair;
    if matches!(pair.place, PairPlace::Folder { .. })
        && pair.step > Rights::Reads
        && !pair.shared
        && let Some(worker) =
            super::workers::workers(tx, Path::new(&child.workdir), Some(&line), Some(&child.id))?
                .into_iter()
                .find(|w| w.runs)
    {
        return Ok(Err(No::Shared(worker.task)));
    }
    tx.execute(
        "UPDATE agents_children SET state='bound',task=?1 WHERE request=?2 AND state='held'",
        params![child.id, seat.request],
    )?;
    child.delegated_by = Some(from.parent.clone());
    store::put(tx, child)?;
    Ok(Ok(()))
}

pub(crate) fn give_back(
    tx: &Transaction<'_>,
    parent: &str,
    number: Option<u32>,
) -> rusqlite::Result<u32> {
    let mut stmt = tx.prepare(
        "UPDATE agents_children SET state='returned' WHERE parent=?1
         AND (?2 IS NULL OR number=?2) AND state='held' RETURNING line",
    )?;
    let lines = stmt
        .query_map(params![parent, number], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for line in &lines {
        tx.execute("UPDATE agents_lines SET used=used-1 WHERE line=?1", [line])?;
    }
    Ok(lines.len() as u32)
}

pub(crate) fn restore(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    crate::chat::restore_wakes(tx)?;
    let mut stmt = tx.prepare("SELECT DISTINCT parent FROM agents_children WHERE state='held'")?;
    let parents = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for id in parents {
        give_back(tx, &id, None)?;
    }
    Ok(())
}

pub(crate) fn busy(tx: &Transaction<'_>, task: &str) -> rusqlite::Result<bool> {
    let task = match store::get(tx, task) {
        Ok(Some(task)) => task,
        Ok(None) | Err(rusqlite::Error::FromSqlConversionFailure(..)) => return Ok(true),
        Err(e) => return Err(e),
    };
    if task.state == AgentState::Closed || task.mode == AgentMode::Cli {
        return Ok(false);
    }
    if matches!(
        task.state,
        AgentState::Preparing | AgentState::Running | AgentState::Waiting
    ) {
        return Ok(true);
    }
    if task.delegated_by.is_some()
        && tx.prepare_cached("SELECT 1 FROM agents_children WHERE task=?1 AND state='bound' AND waking IS NOT NULL")?.exists([&task.id])?
    {
        return Ok(true);
    }
    let ReadChat::Found(chat) = chats::read(tx, &task.id)? else {
        return Ok(true);
    };
    let r = &chat.record;
    Ok(
        matches!(r.process, ChatProcess::Starting | ChatProcess::Unknown)
            || (task.state == AgentState::Failed && r.process != ChatProcess::Off)
            || r.turn.is_some()
            || r.awaiting_turn.is_some()
            || r.direct.is_some()
            || r.stopping.is_some()
            || r.compacting.is_some()
            || chats::sending(tx, &task.id)?
            || !chats::open_requests(tx, &task.id)?.is_empty(),
    )
}

/// A generation can span several instructions. Only offer a stop we can check again.
pub(crate) fn stop_choice(
    tx: &Transaction<'_>,
    chat: &ChatRow,
) -> rusqlite::Result<Option<crate::InterruptWhat>> {
    use crate::InterruptWhat;
    let record = &chat.record;
    if record.stopping.is_some() || super::stop::pending(tx, &chat.id)? {
        return Ok(None);
    }
    if let Some(turn) = &record.turn {
        return Ok(Some(InterruptWhat::Turn {
            turn: turn.id.clone(),
        }));
    }
    let sending = tx.query_row(
        "SELECT id FROM agents_instructions WHERE chat=?1 AND state='sending' ORDER BY place LIMIT 1",
        [&chat.id], |row| row.get(0),
    ).optional()?;
    let waiting = record
        .awaiting_turn
        .clone()
        .or(sending)
        .or_else(|| record.direct.clone());
    Ok(waiting.map(|instruction| InterruptWhat::Instruction { instruction }))
}

pub(crate) fn running(
    tx: &Transaction<'_>,
    line: &str,
    but: Option<&str>,
) -> rusqlite::Result<Vec<RunningSeat>> {
    let mut stmt = tx.prepare(
        "SELECT state,task,number FROM agents_children WHERE line=?1
         AND state<>'returned' ORDER BY parent,number",
    )?;
    let rows = stmt.query_map([line], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, u32>(2)?,
        ))
    })?;
    let mut found = Vec::new();
    let mut numbers = Vec::new();
    for row in rows {
        let (state, task, number) = row?;
        if state == "held" {
            numbers.push(number);
            found.push(RunningSeat {
                generation: None,
                stop: None,
                id: String::new(),
                title: String::new(),
                closed: false,
            });
        } else if let Some(id) = task
            && Some(id.as_str()) != but
            && busy(tx, &id)?
        {
            let (title, generation) = match store::get(tx, &id) {
                Ok(Some(task)) => (task.title, task.chat.map(|chat| chat.generation)),
                Ok(None) | Err(rusqlite::Error::FromSqlConversionFailure(..)) => {
                    (String::new(), None)
                }
                Err(e) => return Err(e),
            };
            numbers.push(number);
            let stop = match chats::read(tx, &id)? {
                ReadChat::Found(chat) if generation == Some(chat.generation) => {
                    stop_choice(tx, &chat)?
                }
                _ => None,
            };
            found.push(RunningSeat {
                stop,
                generation,
                id,
                title,
                closed: false,
            });
        }
    }
    distinguish(numbers, found.iter_mut().map(|t| &mut t.title));
    Ok(found)
}

/// A stop confirmation may list several children with the same task title.
pub(super) fn distinguish<'a>(numbers: Vec<u32>, titles: impl Iterator<Item = &'a mut String>) {
    let mut groups = std::collections::BTreeMap::<String, Vec<_>>::new();
    for (number, title) in numbers.into_iter().zip(titles) {
        groups
            .entry(title.clone())
            .or_default()
            .push((number, title));
    }
    for group in groups.into_values().filter(|g| g.len() > 1) {
        for (number, title) in group {
            title.push_str(&format!(" · {number}번"));
        }
    }
}
