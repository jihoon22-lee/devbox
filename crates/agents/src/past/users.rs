//! Which tasks have a conversation of a tool. The rows are read as JSON, so a task that this
//! version cannot read has its conversation all the same.

use super::TaskRef;
use crate::{
    model::{AgentTask, AgentsError},
    reserve::{REGISTERED, named_tool},
    store,
};
use devbox_core::log::place_only;
use devbox_harness::adapter::{Conversation, Tool};
use rusqlite::{OptionalExtension, Params, Row, Transaction, params};
use std::{
    collections::HashSet,
    panic::{AssertUnwindSafe, catch_unwind},
};

/// What the tool named `tool` says about stored text. One that stumbles over it says nothing.
pub(super) fn asked<T>(tool: &str, ask: impl FnOnce(&dyn Tool) -> Option<T>) -> Option<T> {
    let tool = named_tool(tool)?;
    let _place = place_only();
    catch_unwind(AssertUnwindSafe(|| ask(tool))).ok().flatten()
}

/// What the terminal program of the tool calls the conversation that the store has as `id`.
pub(crate) fn cli_id(tool: &str, id: &str) -> Option<String> {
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

/// A conversation of a tool, and the names it goes by: that of the store, and that of the tool's
/// terminal program.
struct Talk<'a> {
    tool: &'a str,
    names: Vec<String>,
}

impl<'a> Talk<'a> {
    fn new(tool: &'a str, id: &str) -> Self {
        let names = [Some(id.to_owned()), cli_id(tool, id)];
        Self {
            tool,
            names: names.into_iter().flatten().collect(),
        }
    }

    fn goes_by(&self, id: &str) -> bool {
        self.names.iter().any(|name| name == id)
    }

    /// What the rows of every task that has it hold somewhere: the terminal's name is a part of
    /// the one in the store. `None` when JSON would write it in another way.
    fn mark(&self) -> Option<&str> {
        let as_it_is = |byte| byte >= b' ' && byte != b'"' && byte != b'\\';
        let name = self.names.last()?;
        (!name.is_empty() && name.bytes().all(as_it_is)).then_some(name)
    }
}

/// Whether a task says this ID anywhere, which is told far sooner than who has the conversation:
/// a page asks for twenty, and most of them were never in Devbox.
pub(crate) fn mentioned(tx: &Transaction<'_>, tool: &str, id: &str) -> rusqlite::Result<bool> {
    let talk = Talk::new(tool, id);
    let Some(id) = talk.mark() else {
        return Ok(true);
    };
    tx.prepare_cached(
        "SELECT EXISTS(SELECT 1 FROM agents_chats WHERE instr(body,?1)>0) OR EXISTS(SELECT 1 FROM agents_tasks WHERE instr(body,?1)>0)",
    )?
    .query_row([id], |row| row.get(0))
}

/// What a task says about its conversation.
#[derive(Clone)]
struct User {
    task: TaskRef,
    in_terminal: bool,
    session: Option<String>,
    /// `None` for one that was always in a terminal.
    tool: Option<String>,
    conversation: Option<String>,
    /// The kind of the failure its tool could not open it for.
    failure: Option<String>,
    /// The row of its conversation is no JSON, so that nobody knows which one it has.
    torn: bool,
    continues: Option<String>,
    profile: Option<String>,
}

impl User {
    fn of_tool(&self, talk: &Talk<'_>) -> bool {
        match &self.tool {
            Some(of) => of == talk.tool,
            // Its row does not name the tool. The IDs of the known ones are never the same;
            // nobody knows what those of a registered one look like.
            None => !talk.tool.starts_with(REGISTERED),
        }
    }

    fn stored(&self, talk: &Talk<'_>) -> bool {
        let called = |id: &String| {
            talk.goes_by(id) || cli_id(talk.tool, id).is_some_and(|id| talk.goes_by(&id))
        };
        self.conversation.as_ref().is_some_and(called)
    }

    fn has(&self, talk: &Talk<'_>) -> bool {
        self.of_tool(talk)
            && match &self.session {
                // The program there may have gone on to another conversation.
                Some(session) if self.in_terminal => talk.goes_by(session),
                _ => self.stored(talk),
            }
    }

    /// The same, or it had it before its terminal went on to another one.
    fn had(&self, talk: &Talk<'_>) -> bool {
        self.has(talk) || self.of_tool(talk) && self.stored(talk)
    }

    /// Whether its conversation may be any.
    fn hides_it(&self) -> bool {
        self.torn && !(self.in_terminal && self.session.is_some())
    }
}

/// The first of the tasks that `ids` lists which is `wanted`. Each one is read when its turn
/// comes: the row of a conversation can be long. One without the `mark` is not even parsed.
fn first(
    tx: &Transaction<'_>,
    ids: &str,
    params: impl Params,
    mark: Option<&str>,
    mut wanted: impl FnMut(&User) -> bool,
) -> rusqlite::Result<Option<User>> {
    let ids: Vec<String> = tx
        .prepare_cached(ids)?
        .query_map(params, |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut read = tx.prepare_cached(&format!(
        "SELECT {},{},{},{},{},{},c.id IS NOT NULL AND NOT json_valid(c.body),{},{} FROM agents_tasks t LEFT JOIN agents_chats c ON c.id=t.id WHERE t.id=?1 AND (?2 IS NULL OR instr(t.body,?2)>0 OR instr(c.body,?2)>0)",
        named(),
        at("t.body", "mode"),
        at("t.body", "sessionId"),
        at("c.body", "tool"),
        at("c.body", "conversation.id"),
        at("c.body", "failure.why.type"),
        at("t.body", "continues"),
        at("t.body", "profile"),
    ))?;
    for id in ids {
        let user = read.query_row(params![id, mark], |row| {
            Ok(User {
                task: task_ref(row)?,
                in_terminal: row.get::<_, Option<String>>(3)?.as_deref() != Some("chat"),
                session: row.get(4)?,
                tool: row.get(5)?,
                conversation: row.get(6)?,
                failure: row.get(7)?,
                torn: row.get(8)?,
                continues: row.get(9)?,
                profile: row.get(10)?,
            })
        });
        if let Some(user) = user.optional()?.filter(&mut wanted) {
            return Ok(Some(user));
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
    let talk = Talk::new(tool, id);
    let open = "SELECT id FROM agents_tasks WHERE state!='closed' AND id IS NOT ?1 ORDER BY rowid";
    let mut hidden = Vec::new();
    let found = first(tx, open, [except], None, |user| {
        if user.hides_it() {
            hidden.push(user.clone());
        }
        user.has(&talk)
    })?;
    if let Some(user) = found {
        return Ok(Some(user.task));
    }
    // One of these may have it, and something speaks for that.
    for user in &hidden {
        if goes_on_with(tx, user, &talk)? {
            return Ok(Some(user.task.clone()));
        }
    }
    // Who asks for itself has the conversation already, and a tool in common says nothing then.
    if hidden.is_empty() || except.is_some() {
        return Ok(None);
    }
    let mut alike = None;
    let closed = "SELECT id FROM agents_tasks WHERE state='closed'";
    first(tx, closed, [], None, |past| {
        let same = |user: &&User| user.profile.is_some() && user.profile == past.profile;
        alike = hidden.iter().find(same);
        alike.is_some() && past.had(&talk)
    })
    .map(|past| past.and(alike).map(|user| user.task.clone()))
}

/// Nobody but the task `own` may start a tool on the conversation as long as that one has it.
pub(crate) fn free(
    tx: &Transaction<'_>,
    tool: &str,
    id: &str,
    own: Option<&str>,
) -> rusqlite::Result<Result<(), AgentsError>> {
    Ok(match holder(tx, tool, id, own)? {
        Some(TaskRef { id, title, .. }) => Err(AgentsError::ConversationHeld { task: id, title }),
        None => Ok(()),
    })
}

/// Whether the task that `user` carries on had the conversation. One in between may be as
/// unreadable as `user` itself.
fn goes_on_with(tx: &Transaction<'_>, user: &User, talk: &Talk<'_>) -> rusqlite::Result<bool> {
    let mut seen = HashSet::new();
    let mut next = user.continues.clone();
    while let Some(id) = next.take_if(|id| seen.insert(id.clone())) {
        let named = "SELECT id FROM agents_tasks WHERE id=?1";
        let Some(before) = first(tx, named, [id], None, |_| true)? else {
            break;
        };
        if before.had(talk) {
            return Ok(true);
        }
        next = before.continues.filter(|_| before.torn);
    }
    Ok(false)
}

/// Of the closed tasks that had the conversation, the one that closed last.
pub(crate) fn last_user(
    tx: &Transaction<'_>,
    tool: &str,
    id: &str,
) -> rusqlite::Result<Option<AgentTask>> {
    let talk = Talk::new(tool, id);
    // There can be thousands, and this is asked in a write. It ends at the newest that has it.
    let closed =
        "SELECT id FROM agents_tasks WHERE state='closed' ORDER BY closed_ms DESC,rowid DESC";
    match first(tx, closed, [], talk.mark(), |user| user.has(&talk))? {
        Some(user) => store::get(tx, &user.task.id),
        None => Ok(None),
    }
}

/// Whether the tool did not find the conversation when a task was to open it.
pub(super) fn is_lost(tx: &Transaction<'_>, tool: &str, id: &str) -> rusqlite::Result<bool> {
    let some = "SELECT id FROM agents_chats WHERE instr(body,'\"gone\"')>0";
    let talk = Talk::new(tool, id);
    let lost = first(tx, some, [], None, |user| {
        user.failure.as_deref() == Some("gone") && user.has(&talk)
    });
    Ok(lost?.is_some())
}

/// The task `id`, unless its record was deleted.
pub(crate) fn named_task(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Option<TaskRef>> {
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
