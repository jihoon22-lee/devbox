//! A line outlives any one parent. Its spent starts never belong to a task
//! that can be deleted, and a continuation never inherits permission.
mod legacy;
pub(super) use legacy::sibling_lines;

use super::{
    again::{self, Full},
    settings,
    store::{DelegationRow, Stored, forget_unused_line},
};
use crate::{
    AgentMode, AgentTask, AgentsError,
    chat::store::{self as chats, ReadChat},
    state::AgentState,
    store,
};
use rusqlite::{OptionalExtension, Transaction, params};
use std::path::{Path, PathBuf};

pub(crate) fn parent_ends(tx: &Transaction<'_>, parent: &str) -> rusqlite::Result<()> {
    settings::switch_off(tx, parent)?;
    Ok(())
}

pub(crate) fn in_terminal(task: &AgentTask) -> bool {
    task.delegated_by.is_some()
        && task.state != AgentState::Closed
        && task.mode == AgentMode::Cli
        && task.was_chat
}

pub(crate) fn moved(tx: &Transaction<'_>, task: &AgentTask) -> rusqlite::Result<()> {
    parent_ends(tx, &task.id)?;
    if in_terminal(task) {
        tx.execute(
            "UPDATE agents_children SET halt_ms=NULL,waking=NULL WHERE task=?1",
            [&task.id],
        )?;
    }
    Ok(())
}

fn identity(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<(String, String)> {
    let ReadChat::Found(chat) = chats::read(tx, id)? else {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    };
    let talk = chat
        .record
        .conversation
        .filter(|c| !c.id.is_empty())
        .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
    Ok((chat.record.tool, talk.id))
}

// Version zero is a link to the counter before the first grant, not a grant.
// No settings, instructions or tool permissions go to an earlier or later task.
fn link_budget(
    tx: &Transaction<'_>,
    parent: &str,
    line: &str,
    version: u32,
) -> rusqlite::Result<()> {
    tx.execute(
        r#"INSERT INTO agents_delegation(parent,line,version,enabled,body)
           VALUES (?1,?2,?3,0,'{"next":1,"pairs":[],"refused":null}')"#,
        params![parent, line, version],
    )?;
    Ok(())
}

// Pi and omp use a shorter ID in the CLI. It cannot identify a record's
// file and folder, so only the full stored value can match those tools.
fn terminal_id<'a>(tool: &str, talk: &'a str) -> Option<&'a str> {
    (crate::past::users::cli_id(tool, talk).as_deref() == Some(talk)).then_some(talk)
}

// Keep a durable, permission-free link even before the first grant. An intermediate
// history entry can be deleted before a later terminal continuation spends a start.
fn carry_budget(
    tx: &Transaction<'_>,
    before: &AgentTask,
    now: &str,
    tool: &str,
    talk: &str,
) -> rusqlite::Result<()> {
    let ReadChat::Found(previous) = chats::read(tx, &before.id)? else {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    };
    if previous.record.tool != tool
        || before.was_chat && before.mode != AgentMode::Cli
        || crate::past::present(before, &previous.record).is_none_or(|current| current.id != talk)
    {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }
    legacy::Family::continue_from(tx, &before.id, now)
}

/// A history selection can predate several terminal moves. The seat belongs
/// to the last holder, even when the user selected the first one.
pub(super) fn terminal_seat(
    tx: &Transaction<'_>,
    before: &AgentTask,
    tool: &str,
    talk: &str,
) -> rusqlite::Result<Option<String>> {
    let Some(parent) = before.delegated_by.as_ref().filter(|_| before.was_chat) else {
        return Ok(None);
    };
    let (old, original) = identity(tx, &before.id)?;
    if old != tool || talk.is_empty() {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }
    // A different conversation started by the user in the terminal is independent.
    if original != talk {
        return Ok(None);
    }
    let mut seats = tx.prepare(
        "SELECT task FROM agents_children
        WHERE parent=?1 AND state='bound' AND task IS NOT NULL",
    )?;
    let mut holder = None;
    for id in seats.query_map([parent], |row| row.get::<_, String>(0))? {
        let id = id?;
        let candidate = store::get(tx, &id)?.ok_or(rusqlite::Error::QueryReturnedNoRows)?;
        if !candidate.was_chat {
            continue;
        }
        let (of, conversation) = identity(tx, &id)?;
        if of != tool || conversation != talk {
            continue;
        }
        // For a different history entry the earlier terminal check must
        // have covered this holder too, including its current session.
        if holder.is_some()
            || candidate.delegated_by.as_ref() != Some(parent)
            || candidate.mode != AgentMode::Cli
            || candidate.state != AgentState::Closed
            || candidate.workdir != before.workdir
            || (id != before.id
                && (candidate.session_id.is_none()
                    || candidate.session_id != crate::past::users::cli_id(tool, talk)
                    || crate::past::users::last_user(tx, tool, talk)?
                        .is_none_or(|last| last.id != id)))
        {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        holder = Some(id);
    }
    Ok(Some(holder.ok_or(rusqlite::Error::QueryReturnedNoRows)?))
}

pub(super) fn uncertain() -> AgentsError {
    AgentsError::PastUnavailable {
        reason: crate::PastReason::Unreadable,
    }
}

/// Both the task and its chat have been inserted. A refusal rolls back the
/// reservation, including the transfer of the seat.
pub(crate) fn carried_on(
    tx: &Transaction<'_>,
    before: &AgentTask,
    now: &mut AgentTask,
) -> rusqlite::Result<Result<(), Full>> {
    let (tool, talk) = identity(tx, &now.id)?;
    if let Some(holder) = terminal_seat(tx, before, &tool, &talk)? {
        let moved = tx.execute(
            "UPDATE agents_children SET task=?1,halt_ms=NULL,waking=NULL,body=json_remove(body,'$.told')
             WHERE parent=?2 AND task=?3 AND state='bound'",
            params![now.id, before.delegated_by, holder],
        )?;
        if moved != 1 {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        now.delegated_by = before.delegated_by.clone();
        store::put(tx, now)?;
        return again::room(tx, &now.id);
    }
    if !before.imported && !now.imported && !super::is_child(tx, before)? {
        carry_budget(tx, before, &now.id, &tool, &talk)?;
    }
    Ok(Ok(()))
}

/// Explicitly confirmed settings belong to this start, even if its line
/// already existed. In either case the first version is one.
pub(crate) fn start(
    tx: &Transaction<'_>,
    now: &mut AgentTask,
    confirmed: Option<&Stored>,
) -> rusqlite::Result<Result<(), AgentsError>> {
    if let Some(id) = &now.continues {
        let before = store::get(tx, id)?.ok_or(rusqlite::Error::QueryReturnedNoRows)?;
        match carried_on(tx, &before, now) {
            Ok(Ok(())) => {}
            Ok(Err(full)) => return Ok(Err(full.into())),
            Err(
                rusqlite::Error::QueryReturnedNoRows
                | rusqlite::Error::FromSqlConversionFailure(..),
            ) => return Ok(Err(uncertain())),
            Err(error) => return Err(error),
        }
    }
    if let Some(stored) = confirmed {
        if now.delegated_by.is_some() {
            return Ok(Err(AgentsError::DelegationChild {}));
        }
        save_first(tx, &now.id, stored, now.continues.is_some())?;
    }
    Ok(Ok(()))
}

fn checked_budget<T>(result: rusqlite::Result<T>) -> rusqlite::Result<Result<T, AgentsError>> {
    match result {
        Err(
            rusqlite::Error::QueryReturnedNoRows | rusqlite::Error::FromSqlConversionFailure(..),
        ) => Ok(Err(uncertain())),
        other => other.map(Ok),
    }
}

pub(super) fn preview(
    tx: &Transaction<'_>,
    id: &str,
    line: Option<&str>,
) -> rusqlite::Result<Result<Option<u32>, AgentsError>> {
    checked_budget(legacy::Family::preview(tx, id, line))
}

pub(super) struct Budget {
    pub used: u32,
    pub uncertain: bool,
}

// An existing grant must remain visible for revocation and stopping children.
// With conflicting legacy lines only the local count is known. Mark it as such
// so neither view presents it as the family's remaining allowance.
pub(super) fn budget(
    tx: &Transaction<'_>,
    task: &AgentTask,
    row: Option<&DelegationRow>,
) -> rusqlite::Result<Budget> {
    let line = row.map(|row| row.line.as_str());
    let resolved =
        if task.state == AgentState::Closed || task.imported || task.delegated_by.is_some() {
            Ok(None)
        } else {
            preview(tx, &task.id, line)?
        };
    let used = match (&resolved, line) {
        (Ok(Some(used)), _) => *used,
        (_, Some(line)) => {
            tx.query_row("SELECT used FROM agents_lines WHERE line=?1", [line], |r| {
                r.get(0)
            })?
        }
        (_, None) => 0,
    };
    Ok(Budget {
        used,
        uncertain: resolved.is_err(),
    })
}

/// An already open v1.1.0 chat can receive its first grant without resuming
/// or deleting a task. Recover its counter inside the checked settings write.
pub(super) fn first_grant(
    tx: &Transaction<'_>,
    id: &str,
    stored: &Stored,
) -> crate::service::Result<()> {
    use devbox_protocol::Internal;
    checked_budget(legacy::Family::before_grant(tx, id))
        .internal("recover delegation budget")??;
    save_first(tx, id, stored, true).internal("create delegation")
}

fn save_first(
    tx: &Transaction<'_>,
    id: &str,
    stored: &Stored,
    may_have_line: bool,
) -> rusqlite::Result<()> {
    let body = serde_json::to_string(stored)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    if may_have_line
        && tx.execute(
            "UPDATE agents_delegation SET enabled=1,version=1,body=?2 WHERE parent=?1",
            params![id, body],
        )? != 0
    {
        return Ok(());
    }
    let line = uuid::Uuid::new_v4().to_string();
    tx.execute("INSERT INTO agents_lines(line,used) VALUES (?1,0)", [&line])?;
    tx.execute(
        "INSERT INTO agents_delegation(parent,line,version,enabled,body) VALUES (?1,?2,1,1,?3)",
        params![id, line, body],
    )?;
    Ok(())
}

/// Remove dependants first. A deleted child's number still denotes a spent
/// start. No instruction, settings or outstanding stop survives in that seat.
pub(crate) fn forget(tx: &Transaction<'_>, task: &str) -> rusqlite::Result<Vec<Survivor>> {
    // Resolve legacy edges before any deletion can sever a switched conversation.
    let mut changed = legacy::Family::preserve(tx, task)?;
    let lines = tx
        .prepare(
            "SELECT line FROM agents_delegation WHERE parent=?1
         UNION SELECT line FROM agents_children WHERE parent=?1",
        )?
        .query_map([task], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    tx.execute("DELETE FROM agents_news WHERE parent=?1 OR task=?1", [task])?;
    tx.execute("DELETE FROM agents_calls WHERE parent=?1", [task])?;
    for id in tx
        .prepare(
            "UPDATE agents_children SET task=NULL,body='{}',halt_ms=NULL,waking=NULL
         WHERE task=?1 RETURNING parent",
        )?
        .query_map([task], |r| r.get(0))?
    {
        changed.insert(id?);
    }
    tx.execute("DELETE FROM agents_children WHERE parent=?1", [task])?;
    tx.execute("DELETE FROM agents_delegation WHERE parent=?1", [task])?;
    for line in lines {
        forget_unused_line(tx, &line)?;
    }
    // Include earlier tasks that passed their seat on. Preserve fields this
    // version does not know by removing only the matching references.
    for field in ["$.delegatedBy", "$.continues"] {
        for id in tx
            .prepare(
                "UPDATE agents_tasks SET body=json_remove(body,?2)
             WHERE instr(body,?1)>0 AND json_valid(body) AND json_extract(body,?2)=?1 RETURNING id",
            )?
            .query_map([task, field], |r| r.get(0))?
        {
            changed.insert(id?);
        }
    }
    // A folder conflict can name another task and include its title.
    for id in tx
        .prepare(
            "UPDATE agents_delegation SET body=json_remove(body,'$.refused')
         WHERE instr(body,?1)>0 AND json_valid(body)
           AND json_extract(body,'$.refused.why.task.id')=?1 RETURNING parent",
        )?
        .query_map([task], |r| r.get(0))?
    {
        changed.insert(id?);
    }
    changed.remove(task);
    changed
        .into_iter()
        .map(|id| Survivor::record(tx, id))
        .collect()
}

/// The worktree is still the directory that is read. Only the folder
/// confirmation is owned by the project named in the original target.
impl crate::AgentsService {
    pub(crate) async fn target_owner(
        &self,
        place: &super::PairPlace,
        work: &Path,
    ) -> crate::service::Result<PathBuf> {
        let super::PairPlace::Project { project_id, .. } = place else {
            return Ok(work.to_owned());
        };
        let project = self
            .projects
            .get(project_id)
            .await
            .map_err(|_| uncertain())?
            .ok_or_else(uncertain)?;
        Ok(project.path.into())
    }

    pub(crate) async fn return_owner(
        &self,
        from: &crate::past::Carried,
        work: &Path,
    ) -> crate::service::Result<PathBuf> {
        let (id, tool, talk) = (
            from.task.clone(),
            from.tool.clone(),
            from.conversation.id.clone(),
        );
        let target = self
            .db
            .read(move |tx| {
                let before = store::get(tx, &id)?.ok_or(rusqlite::Error::QueryReturnedNoRows)?;
                terminal_seat(tx, &before, &tool, &talk)?
                    .map(|id| super::seats::bound(tx, &id).map(|seat| seat.confirmed.pair.place))
                    .transpose()
            })
            .await
            .map_err(|_| uncertain())?;
        match target {
            Some(place) => self.target_owner(&place, work).await,
            None => Ok(work.to_owned()),
        }
    }

    pub(crate) async fn continued_owner(
        &self,
        task: &AgentTask,
        work: &Path,
    ) -> crate::service::Result<PathBuf> {
        // The predecessor may have been deleted since the return. A worktree
        // carried on as a directory keeps its project link in that case.
        if task.delegated_by.is_none() || (task.continues.is_none() && task.project_id.is_none()) {
            return Ok(work.to_owned());
        }
        let id = task.id.clone();
        let seat = self
            .db
            .read(move |tx| super::seats::bound(tx, &id))
            .await
            .map_err(|_| uncertain())?;
        self.target_owner(&seat.confirmed.pair.place, work).await
    }
}

/// The conversation reader follows the head, independently of the task list.
pub(crate) struct Survivor {
    id: String,
    timeline: Option<crate::TimelineChanged>,
}

impl Survivor {
    fn record(tx: &Transaction<'_>, id: String) -> rusqlite::Result<Self> {
        let timeline = tx
            .query_row(
                "UPDATE agents_chats SET body=json_set(body,'$.head',
                    coalesce(json_extract(body,'$.head'),0)+1)
                 WHERE id=?1 AND json_valid(body) RETURNING change,json_extract(body,'$.head')",
                [&id],
                |r| {
                    Ok(crate::TimelineChanged {
                        id: id.clone(),
                        change: r.get(0)?,
                        head: r.get(1)?,
                        live: vec![],
                    })
                },
            )
            .optional()?;
        Ok(Self { id, timeline })
    }

    pub(crate) fn announce(&self, hub: &devbox_core::Hub, rev: u64) {
        crate::events::changed_id(hub, &self.id, rev);
        if let Some(timeline) = &self.timeline {
            hub.publish::<crate::AgentsTimelineChangedTopic>(rev, timeline);
        }
    }
}
