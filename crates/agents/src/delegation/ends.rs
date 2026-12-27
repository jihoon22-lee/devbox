//! A line outlives any one parent. Its spent starts never belong to a task
//! that can be deleted, and a continuation never inherits permission.
mod legacy;

use super::{
    again::{self, Full},
    settings,
    store::{Stored, forget_unused_line},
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
    // An earlier entry can predate the first grant. A terminal may still
    // name that conversation by the adapter's CLI spelling.
    let lines = tx
        .prepare(
            "SELECT d.line, MAX(d.version>0 OR l.used>0) FROM agents_delegation d
         JOIN agents_lines l ON l.line=d.line
         JOIN agents_chats c ON c.id=d.parent
         JOIN agents_tasks t ON t.id=d.parent
         JOIN agents_tasks origin ON origin.id=?1
         WHERE d.parent=?1 OR (json_valid(c.body) AND json_valid(t.body)
           AND json_extract(t.body,'$.workdir') IS json_extract(origin.body,'$.workdir')
           AND json_extract(t.body,'$.projectId') IS json_extract(origin.body,'$.projectId')
           AND json_extract(t.body,'$.profile') IS json_extract(origin.body,'$.profile')
           AND json_extract(t.body,'$.delegatedBy') IS NULL
           AND NOT coalesce(json_extract(t.body,'$.imported'),0)
           AND NOT EXISTS (SELECT 1 FROM agents_children WHERE task=d.parent)
           AND json_extract(c.body,'$.tool')=?2 AND (
             json_extract(c.body,'$.conversation.id')=?3 OR (
               json_extract(t.body,'$.wasChat')=1 AND json_extract(t.body,'$.mode')='cli'
               AND json_extract(t.body,'$.sessionId')=?4)))
         GROUP BY d.line LIMIT 2",
        )?
        .query_map(
            params![before.id, tool, talk, terminal_id(tool, talk)],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, u32>(1)?)),
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    legacy::Family::continue_from(tx, &before.id, now, lines)
}

// An old installation may have deleted the predecessor already. As a final
// fallback, keep a spent line with another entry for the same full identity.
// Explicit predecessors were checked against the adapter by Family::preserve.
fn keep_budget(tx: &Transaction<'_>, task: &str, line: &str) -> rusqlite::Result<Option<String>> {
    let identity = tx
        .query_row(
            "SELECT json_extract(c.body,'$.tool'),json_extract(c.body,'$.conversation.id')
         FROM agents_chats c JOIN agents_tasks t ON t.id=c.id
         WHERE c.id=?1 AND json_valid(c.body) AND json_valid(t.body)
         AND json_type(c.body,'$.tool')='text' AND json_type(c.body,'$.conversation.id')='text'
         AND EXISTS (SELECT 1 FROM agents_lines WHERE line=?2 AND used>0)
         AND NOT EXISTS (SELECT 1 FROM agents_delegation WHERE line=?2)",
            params![task, line],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()?;
    let Some((tool, talk)) = identity.filter(|(_, id)| !id.is_empty()) else {
        return Ok(None);
    };
    let survivor = tx
        .query_row(
            "SELECT c.id FROM agents_tasks old JOIN agents_chats c ON c.id<>old.id
         JOIN agents_tasks t ON t.id=c.id
         WHERE old.id=?1 AND json_valid(old.body) AND json_valid(c.body) AND json_valid(t.body)
           AND json_extract(t.body,'$.workdir') IS json_extract(old.body,'$.workdir')
           AND json_extract(t.body,'$.projectId') IS json_extract(old.body,'$.projectId')
           AND json_extract(t.body,'$.profile') IS json_extract(old.body,'$.profile')
           AND json_extract(old.body,'$.continues') IS NOT c.id
           AND json_extract(c.body,'$.tool')=?2
           AND json_extract(c.body,'$.conversation.id')=?3
           AND json_extract(t.body,'$.delegatedBy') IS NULL
           AND NOT coalesce(json_extract(t.body,'$.imported'),0)
           AND NOT EXISTS (SELECT 1 FROM agents_children WHERE task=c.id)
           AND NOT EXISTS (SELECT 1 FROM agents_delegation WHERE parent=c.id)
         LIMIT 1",
            params![task, tool, talk],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    if let Some(id) = &survivor {
        link_budget(tx, id, line, 1)?;
    }
    Ok(survivor)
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
        if now.continues.is_some() {
            let body = serde_json::to_string(stored)
                .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
            if tx.execute(
                "UPDATE agents_delegation SET enabled=1,version=1,body=?2 WHERE parent=?1",
                params![now.id, body],
            )? != 0
            {
                return Ok(Ok(()));
            }
        }
        settings::new_line(tx, &now.id, stored)?;
    }
    Ok(Ok(()))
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
        changed.extend(keep_budget(tx, task, &line)?);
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
