//! A line outlives any one parent. Its spent starts never belong to a task
//! that can be deleted, and a continuation never inherits permission.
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
use rusqlite::{Transaction, params};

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

/// Compare the conversation actually carried into the new chat, including a
/// fallback to the original one when the terminal left no usable record.
fn same_conversation(tx: &Transaction<'_>, before: &str, now: &str) -> rusqlite::Result<bool> {
    let read = |id: &str| match chats::read(tx, id)? {
        ReadChat::Found(chat) => Ok(chat.record),
        _ => Err(rusqlite::Error::QueryReturnedNoRows),
    };
    let old = read(before)?;
    let new = read(now)?;
    Ok(old.tool == new.tool
        && old
            .conversation
            .zip(new.conversation)
            .is_some_and(|(a, b)| !a.id.is_empty() && a.id == b.id))
}

/// Both the task and its chat have been inserted. A refusal rolls back the
/// reservation, including the transfer of the seat.
pub(crate) fn carried_on(
    tx: &Transaction<'_>,
    before: &AgentTask,
    now: &mut AgentTask,
) -> rusqlite::Result<Result<(), Full>> {
    if let Some(parent) = &before.delegated_by {
        if !before.was_chat || !same_conversation(tx, &before.id, &now.id)? {
            return Ok(Ok(()));
        }
        // The old task keeps its parent for history. Only the task currently
        // named by the seat can pass that seat on.
        let moved = tx.execute(
            "UPDATE agents_children SET task=?1,halt_ms=NULL,waking=NULL
             WHERE parent=?2 AND task=?3 AND state='bound'",
            params![now.id, parent, before.id],
        )?;
        if moved != 0 {
            now.delegated_by = Some(parent.clone());
            store::put(tx, now)?;
            return again::room(tx, &now.id);
        }
    } else {
        tx.execute(
            r#"INSERT INTO agents_delegation(parent,line,version,enabled,body)
               SELECT ?1,line,1,0,'{"next":1,"pairs":[],"refused":null}'
               FROM agents_delegation WHERE parent=?2"#,
            params![now.id, before.id],
        )?;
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
        if let Err(full) = carried_on(tx, &before, now)? {
            return Ok(Err(full.into()));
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
                "UPDATE agents_delegation SET enabled=1,body=?2 WHERE parent=?1",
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
pub(crate) fn forget(tx: &Transaction<'_>, task: &str) -> rusqlite::Result<()> {
    let lines = tx
        .prepare(
            "SELECT line FROM agents_delegation WHERE parent=?1
         UNION SELECT line FROM agents_children WHERE parent=?1",
        )?
        .query_map([task], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    tx.execute(
        "DELETE FROM agents_news WHERE parent=?1 OR (parent,number) IN
         (SELECT parent,number FROM agents_children WHERE task=?1)",
        [task],
    )?;
    tx.execute("DELETE FROM agents_calls WHERE parent=?1", [task])?;
    tx.execute(
        "UPDATE agents_children SET task=NULL,body='{}',halt_ms=NULL,waking=NULL
         WHERE task=?1",
        [task],
    )?;
    tx.execute("DELETE FROM agents_children WHERE parent=?1", [task])?;
    tx.execute("DELETE FROM agents_delegation WHERE parent=?1", [task])?;
    for line in lines {
        forget_unused_line(tx, &line)?;
    }
    // Include earlier tasks that passed their seat on. Preserve fields this
    // version does not know by removing only the matching references.
    for field in ["$.delegatedBy", "$.continues"] {
        tx.execute(
            "UPDATE agents_tasks SET body=json_remove(body,?2)
             WHERE instr(body,?1)>0 AND json_valid(body) AND json_extract(body,?2)=?1",
            [task, field],
        )?;
    }
    // A folder conflict can name another task and include its title.
    tx.execute(
        "UPDATE agents_delegation SET body=json_remove(body,'$.refused')
         WHERE instr(body,?1)>0 AND json_valid(body)
           AND json_extract(body,'$.refused.why.task.id')=?1",
        [task],
    )?;
    Ok(())
}
