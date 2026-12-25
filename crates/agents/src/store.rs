use crate::model::{AgentTask, TaskLocation};
use rusqlite::{OptionalExtension, Transaction, params, params_from_iter, types::Type};

pub const MIGRATION_1: &str = "
CREATE TABLE agents_tasks (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL,
  state TEXT NOT NULL,
  updated_ms INTEGER NOT NULL,
  closed_ms INTEGER,
  body TEXT NOT NULL
);
CREATE INDEX agents_tasks_project ON agents_tasks(project_id);
CREATE INDEX agents_tasks_state ON agents_tasks(state);";

/// Lets a task have no project and records where each one works. A body that is not a JSON object
/// is copied byte for byte. `rowid` is copied because `IdleCursor` walks in its order.
pub const MIGRATION_4: &str = "
CREATE TABLE agents_tasks_4 (
  id TEXT PRIMARY KEY, project_id TEXT, state TEXT NOT NULL, updated_ms INTEGER NOT NULL,
  closed_ms INTEGER, body TEXT NOT NULL, request_id TEXT UNIQUE, request_hash TEXT);
INSERT INTO agents_tasks_4(rowid,id,project_id,state,updated_ms,closed_ms,body)
  SELECT rowid,id,project_id,state,updated_ms,closed_ms,
    CASE WHEN json_valid(body) THEN CASE WHEN json_type(body)='object' THEN json_set(body,'$.location',
      CASE WHEN json_extract(body,'$.worktreePath') IS NULL THEN 'project' ELSE 'worktree' END)
    ELSE body END ELSE body END
  FROM agents_tasks;
CREATE TABLE agents_runtime_4 (id TEXT PRIMARY KEY REFERENCES agents_tasks_4(id), body TEXT NOT NULL);
INSERT INTO agents_runtime_4(rowid,id,body) SELECT rowid,id,body FROM agents_runtime;
CREATE TABLE agents_closed_reviews_4 (id TEXT PRIMARY KEY REFERENCES agents_tasks_4(id), body TEXT NOT NULL);
INSERT INTO agents_closed_reviews_4(rowid,id,body) SELECT rowid,id,body FROM agents_closed_reviews;
DROP TABLE agents_runtime; DROP TABLE agents_closed_reviews; DROP TABLE agents_tasks;
ALTER TABLE agents_tasks_4 RENAME TO agents_tasks;
ALTER TABLE agents_runtime_4 RENAME TO agents_runtime;
ALTER TABLE agents_closed_reviews_4 RENAME TO agents_closed_reviews;
CREATE INDEX agents_tasks_project ON agents_tasks(project_id);
CREATE INDEX agents_tasks_state ON agents_tasks(state);";

/// Conversations and their timeline, and what Devbox remembers about tools and folders.
pub const MIGRATION_5: &str = "
CREATE TABLE agents_chats (
  id TEXT PRIMARY KEY REFERENCES agents_tasks(id), generation INTEGER NOT NULL, applied_seq INTEGER NOT NULL,
  change INTEGER NOT NULL, body TEXT NOT NULL, adapter TEXT);
CREATE TABLE agents_items (
  chat TEXT NOT NULL REFERENCES agents_chats(id), position INTEGER NOT NULL, key TEXT NOT NULL,
  change INTEGER NOT NULL, kind TEXT NOT NULL, open INTEGER NOT NULL, body TEXT NOT NULL,
  UNIQUE (chat, position), UNIQUE (chat, key));
CREATE UNIQUE INDEX agents_items_change ON agents_items(chat, change);
CREATE INDEX agents_items_open ON agents_items(chat) WHERE open=1;
CREATE TABLE agents_instructions (
  id TEXT PRIMARY KEY, chat TEXT NOT NULL REFERENCES agents_chats(id), place INTEGER NOT NULL, state TEXT NOT NULL,
  version INTEGER NOT NULL, hash TEXT NOT NULL, body TEXT NOT NULL);
CREATE INDEX agents_instructions_place ON agents_instructions(chat, place);
CREATE TABLE agents_folder_trust (
  tool TEXT NOT NULL, path TEXT NOT NULL, inode TEXT NOT NULL, answer TEXT NOT NULL, files TEXT NOT NULL,
  answered_ms INTEGER NOT NULL, PRIMARY KEY (tool, path)) WITHOUT ROWID;
CREATE TABLE agents_tool_worked (tool TEXT PRIMARY KEY, version TEXT NOT NULL, at_ms INTEGER NOT NULL) WITHOUT ROWID;";

/// Every table of start profiles and past conversations at once. No row of before is written.
/// Skip JSON parsing on every append to a growing item (see ChatItemBody::append).
/// Its turn enters the indexes when it closes. A broken body has no turn.
/// The two report indexes walk by position and check for earlier reports of a turn.
///
/// In `agents_deleted`, `worktree_path` is the work folder that devbox made for the task, and
/// `directory` the folder that a `directory` task was started in ([`directory_task_in`]).
pub const MIGRATION_6: &str = "
ALTER TABLE agents_items ADD COLUMN turn TEXT GENERATED ALWAYS AS
  (CASE WHEN open<>0 AND kind IN ('answer','thinking','plan','command','tool','preparation') THEN NULL
        WHEN json_valid(body) THEN json_extract(body,'$.turn') END) VIRTUAL;
CREATE INDEX agents_items_any_turn ON agents_items(chat, turn, position) WHERE turn IS NOT NULL;
CREATE INDEX agents_items_latest ON agents_items(chat, position) WHERE turn IS NOT NULL;
CREATE INDEX agents_items_report_position ON agents_items(chat, position, turn)
  WHERE kind IN ('files','command') AND turn IS NOT NULL;
CREATE INDEX agents_items_turn ON agents_items(chat, turn, position) WHERE kind IN ('files','command');
CREATE TABLE agents_presets (
  id TEXT PRIMARY KEY, name TEXT NOT NULL UNIQUE COLLATE NOCASE, version INTEGER NOT NULL, body TEXT NOT NULL) WITHOUT ROWID;
CREATE TABLE agents_deleted (
  id TEXT PRIMARY KEY, request_id TEXT UNIQUE, project_id TEXT, branch TEXT, worktree_path TEXT,
  directory TEXT, deleted_ms INTEGER NOT NULL) WITHOUT ROWID;
CREATE INDEX agents_deleted_project ON agents_deleted(project_id) WHERE project_id IS NOT NULL;
CREATE TABLE agents_images (
  id TEXT PRIMARY KEY, chat TEXT NOT NULL REFERENCES agents_tasks(id), name TEXT NOT NULL, mime TEXT,
  size INTEGER NOT NULL, sha256 TEXT NOT NULL, done INTEGER NOT NULL DEFAULT 0, used INTEGER NOT NULL DEFAULT 0,
  at_ms INTEGER NOT NULL) WITHOUT ROWID;
CREATE INDEX agents_images_chat ON agents_images(chat);
CREATE TABLE agents_images_upkeep (one INTEGER PRIMARY KEY CHECK (one = 1), ran_ms INTEGER NOT NULL);
CREATE TABLE agents_keep (one INTEGER PRIMARY KEY CHECK (one = 1), days INTEGER, ran_ms INTEGER NOT NULL, chosen_ms INTEGER NOT NULL);";

/// Delegation, the shared count across continuations and each generation's calls.
pub const MIGRATION_7: &str = "
CREATE TABLE agents_lines (line TEXT PRIMARY KEY, used INTEGER NOT NULL CHECK (used >= 0)) WITHOUT ROWID;
CREATE TABLE agents_delegation (
  parent TEXT PRIMARY KEY REFERENCES agents_tasks(id), line TEXT NOT NULL REFERENCES agents_lines(line),
  version INTEGER NOT NULL, enabled INTEGER NOT NULL CHECK (enabled IN (0,1)), body TEXT NOT NULL) WITHOUT ROWID;
CREATE INDEX agents_delegation_line ON agents_delegation(line);
CREATE TABLE agents_children (
  parent TEXT NOT NULL REFERENCES agents_tasks(id), number INTEGER NOT NULL,
  line TEXT NOT NULL REFERENCES agents_lines(line),
  state TEXT NOT NULL CHECK (state IN ('held','bound','returned')),
  task TEXT UNIQUE REFERENCES agents_tasks(id), request TEXT NOT NULL UNIQUE,
  halt_ms INTEGER, waking TEXT, body TEXT NOT NULL, PRIMARY KEY (parent, number)) WITHOUT ROWID;
CREATE INDEX agents_children_line ON agents_children(line);
CREATE TABLE agents_calls (
  parent TEXT NOT NULL REFERENCES agents_tasks(id), generation INTEGER NOT NULL, call TEXT NOT NULL,
  turn TEXT,
  hash TEXT NOT NULL, state TEXT NOT NULL CHECK (state IN ('asked','answered','told','over')),
  body TEXT NOT NULL, PRIMARY KEY (parent, generation, call)) WITHOUT ROWID;
CREATE TABLE agents_news (
  id INTEGER PRIMARY KEY AUTOINCREMENT, parent TEXT NOT NULL REFERENCES agents_tasks(id), number INTEGER NOT NULL,
  what TEXT NOT NULL, mark TEXT NOT NULL, at_ms INTEGER NOT NULL, taken INTEGER NOT NULL DEFAULT 0,
  UNIQUE (parent, number, what, mark));";

pub fn put(tx: &Transaction<'_>, task: &AgentTask) -> rusqlite::Result<()> {
    let body = serde_json::to_string(task)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    if body.len() > crate::limits::STORED_TASK_BYTES {
        return Err(rusqlite::Error::ToSqlConversionFailure(Box::new(
            std::io::Error::other("agent task serialized byte limit"),
        )));
    }
    let state = serde_json::to_string(&task.state)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    tx.execute("INSERT INTO agents_tasks(id,project_id,state,updated_ms,closed_ms,body) VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(id) DO UPDATE SET project_id=excluded.project_id,state=excluded.state,updated_ms=excluded.updated_ms,closed_ms=excluded.closed_ms,body=excluded.body", params![task.id,task.project_id,state.trim_matches('"'),task.updated_ms,task.closed_ms,body])?;
    Ok(())
}

/// What an `agents.start` request made before.
#[derive(Debug)]
pub enum Requested {
    No,
    /// Its task, with the hash of what it asked for.
    Task(Box<AgentTask>, String),
    /// A task whose record was deleted.
    Deleted,
}

pub(crate) fn requested(tx: &Transaction<'_>, request_id: &str) -> rusqlite::Result<Requested> {
    let found = tx
        .query_row(
            "SELECT body,request_hash,id FROM agents_tasks WHERE request_id=?1",
            [request_id],
            |row| Ok(Requested::Task(Box::new(decode(row)?), row.get(1)?)),
        )
        .optional()?;
    if let Some(found) = found {
        return Ok(found);
    }
    let deleted: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM agents_deleted WHERE request_id=?1)",
        [request_id],
        |row| row.get(0),
    )?;
    Ok(if deleted {
        Requested::Deleted
    } else {
        Requested::No
    })
}

/// Takes every row of `task`, which is stored as `id`, out, those that refer to others first, and
/// leaves the one that says so. It has no title and no text, but the names of the branch and the
/// folder can hold English words of the title.
pub(crate) fn delete(
    tx: &Transaction<'_>,
    id: &str,
    task: &AgentTask,
    now: i64,
) -> rusqlite::Result<()> {
    if task.id != id {
        return Err(rusqlite::Error::InvalidQuery);
    }
    let directory = (task.location == TaskLocation::Directory).then_some(&task.workdir);
    tx.execute(
        "INSERT INTO agents_deleted(id,request_id,project_id,branch,worktree_path,directory,deleted_ms)
  SELECT id,request_id,project_id,?2,?3,?4,?5 FROM agents_tasks WHERE id=?1",
        params![id, task.branch, task.worktree_path, directory, now],
    )?;
    for rows in [
        "agents_items WHERE chat=?1",
        "agents_instructions WHERE chat=?1",
        "agents_images WHERE chat=?1",
        "agents_closed_reviews WHERE id=?1",
        "agents_runtime WHERE id=?1",
        "agents_chats WHERE id=?1",
        "agents_tasks WHERE id=?1",
    ] {
        tx.execute(&format!("DELETE FROM {rows}"), [id])?;
    }
    Ok(())
}

/// Whether the record of the task was deleted.
pub(crate) fn is_deleted(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<bool> {
    tx.prepare_cached("SELECT EXISTS(SELECT 1 FROM agents_deleted WHERE id=?1)")?
        .query_row([id], |row| row.get(0))
}

/// The tasks whose records were deleted, or the one of them, each with the work folder that devbox
/// made for it.
pub(crate) fn deleted_folders(
    tx: &Transaction<'_>,
    one: Option<&str>,
) -> rusqlite::Result<Vec<(String, Option<String>)>> {
    let only = one.map_or("", |_| " WHERE id=?1");
    tx.prepare(&format!(
        "SELECT id,worktree_path FROM agents_deleted{only}"
    ))?
    .query_map(params_from_iter(one), |row| Ok((row.get(0)?, row.get(1)?)))?
    .collect()
}

/// The branches of the project's tasks whose records were deleted.
pub(crate) fn deleted_branches(
    tx: &Transaction<'_>,
    project: &str,
) -> rusqlite::Result<Vec<String>> {
    tx.prepare("SELECT branch FROM agents_deleted WHERE project_id=?1 AND branch IS NOT NULL")?
        .query_map([project], |row| row.get(0))?
        .collect()
}

/// Whether another task was started in `folder` as a `directory` task. Closed and deleted ones
/// count too: the conversation of their tool is still on the disk. The `CASE` keeps one broken
/// body from failing the question.
pub(crate) fn directory_task_in(
    tx: &Transaction<'_>,
    id: &str,
    folder: &str,
) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM agents_tasks WHERE id!=?1 AND CASE WHEN json_valid(body)
  THEN json_extract(body,'$.location')='directory' AND json_extract(body,'$.workdir')=?2 ELSE 0 END)
  OR EXISTS(SELECT 1 FROM agents_deleted WHERE id!=?1 AND directory=?2)",
        [id, folder],
        |row| row.get(0),
    )
}

/// Kept in columns of their own, which `put` leaves alone.
pub(crate) fn set_request(
    tx: &Transaction<'_>,
    id: &str,
    request_id: &str,
    hash: &str,
) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE agents_tasks SET request_id=?2,request_hash=?3 WHERE id=?1",
        params![id, request_id, hash],
    )?;
    Ok(())
}

/// The body in column 0 of a row that also selects `id`. The parser's own message can quote the
/// title or an instruction and errors are logged, so only the row and the column are named.
pub(crate) fn decode(row: &rusqlite::Row<'_>) -> rusqlite::Result<AgentTask> {
    let body: String = row.get(0)?;
    let id: String = row.get("id")?;
    let task: AgentTask = serde_json::from_str(&body).map_err(|_| {
        let error = std::io::Error::other(format!("unreadable body of agent task {id}"));
        rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error))
    })?;
    if task.id != id {
        tracing::warn!("agent task skipped because its key and body disagree");
        return Err(rusqlite::Error::InvalidQuery);
    }
    Ok(task)
}

pub fn get(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Option<AgentTask>> {
    tx.query_row("SELECT body,id FROM agents_tasks WHERE id=?1", [id], decode)
        .optional()
}

/// Include active tasks and closed tasks whose closure is at or after the cutoff.
pub fn list(
    tx: &Transaction<'_>,
    include_closed_since_ms: i64,
) -> rusqlite::Result<Vec<AgentTask>> {
    let mut stmt = tx.prepare("SELECT body,id FROM agents_tasks WHERE state != 'closed' OR closed_ms >= ?1 ORDER BY updated_ms DESC, id")?;
    stmt.query_map([include_closed_since_ms], decode)?.collect()
}

/// The rows that the watchers of command-line tasks read. A conversation has no terminal to watch
/// until it moves to one, and its rows stay then. A body that is no JSON must not take the status
/// of the other tasks with it.
const IN_TERMINAL: &str = "CASE WHEN json_valid(body) THEN \
    (NOT EXISTS (SELECT 1 FROM agents_chats c WHERE c.id=agents_tasks.id) \
    OR json_extract(body,'$.mode') IS NOT 'chat') ELSE 0 END";

/// A body may be valid JSON from a newer version. Keep database errors, skip unreadable tasks.
fn watch_tasks(tx: &Transaction<'_>, sql: &str) -> rusqlite::Result<Vec<AgentTask>> {
    let mut stmt = tx.prepare_cached(sql)?;
    let mut rows = stmt.query([])?;
    let mut tasks = Vec::new();
    while let Some(row) = rows.next()? {
        if let Ok(task) = decode(row) {
            tasks.push(task);
        }
    }
    Ok(tasks)
}

/// Only open tasks need lifecycle exit recovery and Codex metadata polling.
pub(crate) fn open_tasks(tx: &Transaction<'_>) -> rusqlite::Result<Vec<AgentTask>> {
    watch_tasks(
        tx,
        &format!(
            "SELECT body,id FROM agents_tasks WHERE state != 'closed' AND {IN_TERMINAL} ORDER BY updated_ms DESC, id",
        ),
    )
}

/// Only active turns and existing output waits are polled every pass.
pub(crate) fn active_watch_tasks(tx: &Transaction<'_>) -> rusqlite::Result<Vec<AgentTask>> {
    watch_tasks(
        tx,
        &format!(
            "SELECT body,id FROM agents_tasks WHERE state IN ('running','waiting') AND {IN_TERMINAL} ORDER BY updated_ms DESC, id",
        ),
    )
}

/// A fixed end for each round prevents newly created idle tasks from starving older ones.
#[derive(Clone, Copy, Default)]
pub(crate) struct IdleCursor {
    after: i64,
    through: i64,
}

impl IdleCursor {
    /// The state index includes rowid. Seek the next row in this round, then wrap and start
    /// another round if it ended (even when the last row was removed). Stop at the first readable task.
    pub(crate) fn next(self, tx: &Transaction<'_>) -> rusqlite::Result<Option<(Self, AgentTask)>> {
        let mut stmt = tx.prepare_cached(&format!(
            "SELECT body,rowid,id FROM agents_tasks WHERE state='idle' AND rowid>?1 AND rowid<=?2 AND {IN_TERMINAL} ORDER BY rowid"
        ))?;
        let mut read = |after, through| {
            let mut rows = stmt.query(params![after, through])?;
            while let Some(row) = rows.next()? {
                if let Ok(task) = decode(row) {
                    let next = Self {
                        after: row.get(1)?,
                        through,
                    };
                    return Ok::<_, rusqlite::Error>(Some((next, task)));
                }
            }
            Ok(None)
        };
        if self.after < self.through
            && let Some(next) = read(self.after, self.through)?
        {
            return Ok(Some(next));
        }
        let end =
            format!("SELECT max(rowid) FROM agents_tasks WHERE state='idle' AND {IN_TERMINAL}");
        let end = tx.query_row(&end, [], |row| row.get::<_, Option<i64>>(0))?;
        match end {
            Some(through) => read(0, through),
            None => Ok(None),
        }
    }
}

pub const MIGRATION_2: &str = "CREATE TABLE agents_runtime (id TEXT PRIMARY KEY REFERENCES agents_tasks(id), body TEXT NOT NULL);";
pub const MIGRATION_3: &str = "CREATE TABLE agents_closed_reviews (id TEXT PRIMARY KEY REFERENCES agents_tasks(id), body TEXT NOT NULL);";
pub(crate) fn closed_review(
    tx: &Transaction<'_>,
    id: &str,
) -> rusqlite::Result<Option<crate::closed_review::ClosedReview>> {
    let text: Option<String> = tx
        .query_row(
            "SELECT body FROM agents_closed_reviews WHERE id=?1",
            [id],
            |row| row.get(0),
        )
        .optional()?;
    text.map(|body| {
        serde_json::from_str(&body).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error))
        })
    })
    .transpose()
}
pub(crate) fn put_closed_review(
    tx: &Transaction<'_>,
    id: &str,
    review: &crate::closed_review::ClosedReview,
) -> rusqlite::Result<()> {
    let body = serde_json::to_string(review)
        .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
    tx.execute(
        "INSERT INTO agents_closed_reviews(id,body) VALUES(?1,?2)",
        params![id, body],
    )?;
    Ok(())
}
pub(crate) fn binding(
    tx: &Transaction<'_>,
    id: &str,
) -> rusqlite::Result<Option<crate::tracker::Binding>> {
    let text: Option<String> = tx
        .query_row("SELECT body FROM agents_runtime WHERE id=?1", [id], |r| {
            r.get(0)
        })
        .optional()?;
    text.map(|s| {
        serde_json::from_str(&s)
            .map_err(|e| rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(e)))
    })
    .transpose()
}
pub(crate) fn put_binding(
    tx: &Transaction<'_>,
    id: &str,
    binding: &crate::tracker::Binding,
) -> rusqlite::Result<()> {
    let body = serde_json::to_string(binding)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    tx.execute("INSERT INTO agents_runtime(id,body) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET body=excluded.body",params![id,body])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::{Attention, FollowUp, Tokens},
        state::{AgentState, CloseHow},
    };
    fn task(id: &str) -> AgentTask {
        AgentTask {
            id: id.into(),
            project_id: Some("p".into()),
            title: "Title".into(),
            profile: "claude".into(),
            base_branch: Some("main".into()),
            branch: Some("agent/fix".into()),
            worktree_path: Some("/tmp/owned".into()),
            workdir: "/tmp/owned".into(),
            session_id: Some("session".into()),
            terminal_id: Some("terminal".into()),
            tool_exited: false,
            state: AgentState::Waiting,
            reason: Some("reason".into()),
            attention: Some(Attention {
                request: None,
                previous_idle: None,
                seq: None,
                kind: "input".into(),
                message: "질문".into(),
                at_ms: 1,
            }),
            port: 3000,
            prompt: "prompt".into(),
            follow_ups: vec![FollowUp {
                at_ms: 2,
                text: "next".into(),
                instruction_id: None,
                delivery: None,
            }],
            tokens: Some(Tokens {
                input: 1,
                output: 2,
                cache_read: 3,
                cache_write: 4,
            }),
            pr_url: Some("https://example.test/pr".into()),
            closed_how: None,
            created_ms: 1,
            updated_ms: 2,
            closed_ms: None,
            closed_commits: None,
            closed_head_oid: None,
            closed_merge_oid: None,
            cleanup_error: None,
            tokens_truncated: false,
            activity_seq: 0,
            starting_since_ms: None,
            first_instruction: None,
            mode: crate::model::AgentMode::Cli,
            chat: None,
            continues: None,
            delegated_by: None,
            was_chat: false,
            imported: false,
            location: crate::model::TaskLocation::Worktree,
        }
    }
    #[test]
    fn idle_cursor_wraps_after_removed_rows_and_defers_insertions_until_the_next_round() {
        let mut db = rusqlite::Connection::open_in_memory().expect("owned database");
        let tx = db.transaction().expect("transaction");
        tx.execute_batch(MIGRATION_1).expect("task table");
        tx.execute_batch(MIGRATION_5).expect("chat tables");
        let add = |id| {
            let mut row = task(id);
            row.state = AgentState::Idle;
            put(&tx, &row).expect("owned idle");
        };
        for id in ["a", "b", "c"] {
            add(id);
        }
        let sample = |cursor: IdleCursor| {
            let (next, task) = cursor.next(&tx).expect("query").expect("one idle");
            (next, task.id)
        };
        let (one, first) = sample(IdleCursor::default());
        assert_eq!(first, "a");
        add("d");
        tx.execute("DELETE FROM agents_tasks WHERE id IN ('a','c')", [])
            .expect("remove old rows");
        let (two, next) = sample(one);
        assert_eq!(next, "b");
        add("e");
        let (three, wrapped) = sample(two);
        assert_eq!(
            wrapped, "b",
            "new arrivals must not extend an existing round"
        );
        assert_eq!(sample(three).1, "d");
    }

    #[test]
    fn an_unreadable_task_is_named_without_its_text() {
        let mut db = rusqlite::Connection::open_in_memory().expect("owned database");
        let tx = db.transaction().expect("transaction");
        tx.execute_batch(MIGRATION_1).expect("task table");
        tx.execute_batch(MIGRATION_5).expect("chat tables");
        put(&tx, &task("broken-one")).expect("put");
        tx.execute(
            "UPDATE agents_tasks SET body=json_set(body,'$.port','PRIVATE-text')",
            [],
        )
        .expect("another shape");
        // Watchers must still see other tasks. Direct reads identify the unreadable one.
        put(&tx, &task("readable")).expect("put");
        for watched in [open_tasks(&tx), active_watch_tasks(&tx)] {
            let tasks = watched.expect("watchers skip unreadable tasks");
            assert_eq!(tasks.len(), 1);
            assert_eq!(tasks[0].id, "readable");
        }
        let errors = [
            get(&tx, "broken-one").expect_err("get"),
            list(&tx, 0).expect_err("list"),
        ];
        for error in errors {
            let said = format!("{error} {error:?}");
            assert!(!said.contains("PRIVATE-text"), "{said}");
            assert!(
                said.contains("body") && said.contains("broken-one"),
                "{said}"
            );
        }
    }

    #[test]
    fn migration_roundtrip_upsert_columns_and_closed_boundary() {
        let mut db = rusqlite::Connection::open_in_memory().expect("owned database");
        let tx = db.transaction().expect("transaction");
        tx.execute_batch(MIGRATION_1).expect("migration");
        tx.execute_batch(MIGRATION_5).expect("chat tables");
        let indexes: i64 = tx.query_row("SELECT count(*) FROM sqlite_master WHERE type='index' AND name IN ('agents_tasks_project','agents_tasks_state')",[],|r|r.get(0)).expect("indexes");
        assert_eq!(indexes, 2);
        let mut original = task("live");
        put(&tx, &original).expect("put");
        assert_eq!(
            serde_json::to_string(&get(&tx, "live").expect("get").expect("exists")).expect("json"),
            serde_json::to_string(&original).expect("json")
        );
        original.project_id = Some("other".into());
        original.state = AgentState::Idle;
        original.updated_ms = 20;
        put(&tx, &original).expect("upsert");
        let columns: (String, String, i64) = tx
            .query_row(
                "SELECT project_id,state,updated_ms FROM agents_tasks WHERE id='live'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .expect("columns");
        assert_eq!(columns, ("other".into(), "idle".into(), 20));
        for (id, time) in [("before", 9), ("boundary", 10), ("after", 11)] {
            let mut closed = task(id);
            closed.state = AgentState::Closed;
            closed.closed_ms = Some(time);
            closed.closed_how = Some(CloseHow::Merged);
            closed.updated_ms = 30;
            put(&tx, &closed).expect("closed");
        }
        let ids: Vec<_> = list(&tx, 10)
            .expect("list")
            .into_iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(ids, ["after", "boundary", "live"]);
        let open_ids: Vec<_> = open_tasks(&tx)
            .expect("open_tasks")
            .into_iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(open_ids, ["live"]);
        assert!(get(&tx, "absent").expect("missing").is_none());
        tx.execute("UPDATE agents_tasks SET body='broken' WHERE id='live'", [])
            .expect("corrupt owned row");
        assert!(matches!(
            get(&tx, "live"),
            Err(rusqlite::Error::FromSqlConversionFailure(..))
        ));
    }
}
