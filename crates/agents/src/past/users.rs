//! Which tasks have a conversation of a tool. The rows are read as JSON, so a task that this
//! version cannot read has its conversation all the same.

use super::TaskRef;
use crate::{
    model::AgentTask,
    reserve::{REGISTERED, named_tool},
    store,
};
use devbox_core::log::place_only;
use devbox_harness::adapter::{Conversation, Tool};
use rusqlite::{OptionalExtension, Params, Row, Transaction};
use std::panic::{AssertUnwindSafe, catch_unwind};

/// What the tool named `tool` says about stored text. One that stumbles over it says nothing.
pub(super) fn asked<T>(tool: &str, ask: impl FnOnce(&dyn Tool) -> Option<T>) -> Option<T> {
    let tool = named_tool(tool)?;
    let _place = place_only();
    catch_unwind(AssertUnwindSafe(|| ask(tool))).ok().flatten()
}

fn cli_id(tool: &str, id: &str) -> Option<String> {
    let conversation = Conversation {
        id: id.to_owned(),
        used: true,
    };
    asked(tool, |tool| tool.cli_id(&conversation))
}

/// The text at `path` of the JSON in the column `body`, `NULL` when that is no JSON.
fn at(body: &str, path: &str) -> String {
    format!("CASE WHEN json_valid({body}) THEN CAST(json_extract({body},'$.{path}') AS TEXT) END")
}

/// The columns of [`task_ref`].
fn named() -> String {
    format!("t.id,{},t.state='closed'", at("t.body", "title"))
}

fn task_ref(row: &Row<'_>) -> rusqlite::Result<TaskRef> {
    Ok(TaskRef {
        id: row.get(0)?,
        title: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
        closed: row.get(2)?,
    })
}

/// What a task says about its conversation.
struct User {
    task: TaskRef,
    in_terminal: bool,
    session: Option<String>,
    /// `None` for one that was always in a terminal.
    tool: Option<String>,
    conversation: Option<String>,
    /// The kind of the failure its tool could not open it for.
    failure: Option<String>,
}

impl User {
    /// Whether it has the conversation of `tool` that goes by `names`.
    fn has(&self, tool: &str, names: &[String]) -> bool {
        let same_tool = match &self.tool {
            Some(of) => of == tool,
            // Its row does not name the tool. The IDs of the known ones are never the same;
            // nobody knows what those of a registered one look like.
            None => !tool.starts_with(REGISTERED),
        };
        let named = |id: &String| names.contains(id);
        same_tool
            && match (&self.session, &self.conversation) {
                // The program there may have gone on to another conversation.
                (Some(session), _) if self.in_terminal => named(session),
                (_, Some(id)) => named(id) || cli_id(tool, id).as_ref().is_some_and(named),
                (_, None) => false,
            }
    }
}

/// The first of the tasks that `ids` lists which has the conversation and is `wanted`. Each one is
/// read when its turn comes: the row of a conversation can be long.
fn first(
    tx: &Transaction<'_>,
    (tool, id): (&str, &str),
    ids: &str,
    params: impl Params,
    wanted: fn(&User) -> bool,
) -> rusqlite::Result<Option<TaskRef>> {
    let names: Vec<String> = [Some(id.to_owned()), cli_id(tool, id)]
        .into_iter()
        .flatten()
        .collect();
    let ids: Vec<String> = tx
        .prepare_cached(ids)?
        .query_map(params, |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut read = tx.prepare_cached(&format!(
        "SELECT {},{},{},{},{},{} FROM agents_tasks t LEFT JOIN agents_chats c ON c.id=t.id WHERE t.id=?1",
        named(),
        at("t.body", "mode"),
        at("t.body", "sessionId"),
        at("c.body", "tool"),
        at("c.body", "conversation.id"),
        at("c.body", "failure.why.type"),
    ))?;
    for id in ids {
        let user = read.query_row([id], |row| {
            Ok(User {
                task: task_ref(row)?,
                in_terminal: row.get::<_, Option<String>>(3)?.as_deref() != Some("chat"),
                session: row.get(4)?,
                tool: row.get(5)?,
                conversation: row.get(6)?,
                failure: row.get(7)?,
            })
        })?;
        if wanted(&user) && user.has(tool, &names) {
            return Ok(Some(user.task));
        }
    }
    Ok(None)
}

/// The task that has the conversation `id` of the tool that the store calls `tool`: one that is
/// not closed. Whether its process runs does not count, because its next instruction starts it.
/// Neither does the task `except`.
pub(crate) fn holder(
    tx: &Transaction<'_>,
    tool: &str,
    id: &str,
    except: Option<&str>,
) -> rusqlite::Result<Option<TaskRef>> {
    let open = "SELECT id FROM agents_tasks WHERE state!='closed' AND id IS NOT ?1 ORDER BY rowid";
    first(tx, (tool, id), open, [except], |_| true)
}

/// Of the closed tasks that had the conversation, the one that closed last.
pub(crate) fn last_user(
    tx: &Transaction<'_>,
    tool: &str,
    id: &str,
) -> rusqlite::Result<Option<AgentTask>> {
    let closed =
        "SELECT id FROM agents_tasks WHERE state='closed' ORDER BY closed_ms DESC,rowid DESC";
    match first(tx, (tool, id), closed, [], |_| true)? {
        Some(task) => store::get(tx, &task.id),
        None => Ok(None),
    }
}

/// Whether the tool did not find the conversation when a task was to open it.
pub(super) fn is_lost(tx: &Transaction<'_>, tool: &str, id: &str) -> rusqlite::Result<bool> {
    let some = "SELECT id FROM agents_chats WHERE instr(body,'\"gone\"')>0";
    let lost = first(tx, (tool, id), some, [], |user| {
        user.failure.as_deref() == Some("gone")
    });
    Ok(lost?.is_some())
}

/// The task `id`, unless its record was deleted.
pub(super) fn named_task(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Option<TaskRef>> {
    let sql = format!("SELECT {} FROM agents_tasks t WHERE t.id=?1", named());
    tx.query_row(&sql, [id], task_ref).optional()
}

/// The tasks that carry the conversation of the task `id` on, the newest first.
pub(super) fn after(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Vec<TaskRef>> {
    // Only a row that holds the ID is parsed.
    tx.prepare(&format!(
        "SELECT {} FROM agents_tasks t WHERE instr(t.body,?1)>0 AND {}=?1 ORDER BY t.rowid DESC LIMIT 20",
        named(),
        at("t.body", "continues"),
    ))?
    .query_map([id], task_ref)?
    .collect()
}
