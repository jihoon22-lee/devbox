//! Who else is inside a work folder. Devbox does not delete a folder that another open task, a
//! live shell or an unfinished run uses, and nothing at all when it cannot ask.
use crate::{
    model::{AgentTask, AgentsError},
    service::{AgentsService, Result},
};
use devbox_protocol::Fail;
use rusqlite::{OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use std::path::Path;
use ts_rs::TS;

/// How many users an answer names; it counts all of them.
const NAMED_USERS: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum FolderUserKind {
    Agent,
    Terminal,
    Run,
}

/// `name` is a task's title, a shell's title or a run's definition ID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct FolderUser {
    pub kind: FolderUserKind,
    pub id: String,
    pub name: String,
}

/// A work folder the cleanup list does not offer because it is used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct UsedFolder {
    pub path: String,
    pub users: Vec<FolderUser>,
    pub total: u32,
}

impl UsedFolder {
    pub(crate) fn new(path: &Path, mut users: Vec<FolderUser>) -> Self {
        let total = u32::try_from(users.len()).unwrap_or(u32::MAX);
        users.truncate(NAMED_USERS);
        Self {
            path: path.to_string_lossy().into_owned(),
            users,
            total,
        }
    }
    pub(crate) fn refusal(&self) -> Fail<AgentsError> {
        AgentsError::FolderInUse {
            users: self.users.clone(),
            total: self.total,
        }
        .into()
    }
}

struct OpenTask {
    id: String,
    title: String,
    workdir: String,
    terminal_id: Option<String>,
}

struct Shell {
    id: String,
    title: String,
    path: String,
}

struct Run {
    id: String,
    definition: String,
    source_cwd: Option<String>,
    worktree: Option<String>,
}

/// The open tasks, live shells and unfinished runs, read once.
pub(crate) struct FolderUsers {
    tasks: Vec<OpenTask>,
    shells: Vec<Shell>,
    runs: Vec<Run>,
}

/// The `CASE` leaves out a body that is not JSON; one without a folder is skipped below.
fn open_tasks(tx: &Transaction<'_>) -> rusqlite::Result<Vec<OpenTask>> {
    let mut statement = tx.prepare(
        "SELECT id, json_extract(body,'$.title'), json_extract(body,'$.workdir'), json_extract(body,'$.terminalId')
         FROM agents_tasks WHERE state != 'closed' AND CASE WHEN json_valid(body) THEN 1 ELSE 0 END
         ORDER BY id",
    )?;
    let rows = statement.query_map([], |row| {
        let workdir: Option<String> = row.get(2)?;
        Ok(match workdir {
            Some(workdir) => Some(OpenTask {
                id: row.get(0)?,
                title: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                workdir,
                terminal_id: row.get(3)?,
            }),
            None => None,
        })
    })?;
    rows.filter_map(rusqlite::Result::transpose).collect()
}

/// The runtime's table is only read, and a daemon without it has no runs.
fn unfinished_runs(tx: &Transaction<'_>) -> rusqlite::Result<Vec<Run>> {
    let table = tx
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name='runtime_runs'",
            [],
            |_| Ok(()),
        )
        .optional()?;
    if table.is_none() {
        return Ok(Vec::new());
    }
    let mut statement = tx.prepare(
        "SELECT id, json_extract(body,'$.run.defId'), json_extract(body,'$.source_cwd'), json_extract(body,'$.worktree')
         FROM runtime_runs WHERE CASE WHEN json_valid(body)
           THEN json_extract(body,'$.run.state') IN ('starting','running','restarting') ELSE 0 END
         ORDER BY id",
    )?;
    let rows = statement.query_map([], |row| {
        Ok(Run {
            id: row.get(0)?,
            definition: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
            source_cwd: row.get(2)?,
            worktree: row.get(3)?,
        })
    })?;
    rows.collect()
}

/// Which question failed goes to the log; its cause can name paths, so it does not.
fn unread(source: &'static str) -> Fail<AgentsError> {
    tracing::error!(source, "could not read who uses a work folder");
    AgentsError::FolderUseUnknown.into()
}

impl AgentsService {
    pub(crate) async fn folder_users(&self) -> Result<FolderUsers> {
        // Not `list`, which answers one page at a time.
        let shells = self
            .terminal
            .all_sessions(None)
            .await
            .map_err(|_| unread("terminals"))?
            .into_iter()
            .filter(|session| session.alive)
            .map(|session| Shell {
                id: session.id,
                title: session.title,
                path: session.current_path.unwrap_or(session.cwd),
            })
            .collect();
        let tasks = self
            .db
            .read(open_tasks)
            .await
            .map_err(|_| unread("tasks"))?;
        let runs = self
            .db
            .read(unfinished_runs)
            .await
            .map_err(|_| unread("runs"))?;
        Ok(FolderUsers {
            tasks,
            shells,
            runs,
        })
    }

    /// Refuses when anything but `task` uses `folder`. Every call reads again.
    pub(crate) async fn require_unused_folder(
        &self,
        task: &AgentTask,
        folder: &Path,
    ) -> Result<()> {
        let users = self.folder_users().await?.of(task, folder);
        if users.is_empty() {
            return Ok(());
        }
        Err(UsedFolder::new(folder, users).refusal())
    }
}

impl FolderUsers {
    /// Who uses `folder` or a folder below it, apart from `task` itself and its terminal, which
    /// ending the task stops.
    pub(crate) fn of(&self, task: &AgentTask, folder: &Path) -> Vec<FolderUser> {
        let inside = |path: &str| Path::new(path).starts_with(folder);
        let others = || self.tasks.iter().filter(|other| other.id != task.id);
        let shell_inside = |id: &Option<String>| {
            self.shells
                .iter()
                .any(|shell| Some(&shell.id) == id.as_ref() && inside(&shell.path))
        };
        let user = |kind, id: &str, name: &str| FolderUser {
            kind,
            id: id.into(),
            name: name.into(),
        };
        // Another open task counts once, whether its folder or its terminal is inside.
        let tasks = others()
            .filter(|other| inside(&other.workdir) || shell_inside(&other.terminal_id))
            .map(|other| user(FolderUserKind::Agent, &other.id, &other.title));
        let shells = self
            .shells
            .iter()
            .filter(|shell| {
                inside(&shell.path)
                    && task.terminal_id.as_ref() != Some(&shell.id)
                    && !others().any(|other| other.terminal_id.as_ref() == Some(&shell.id))
            })
            .map(|shell| user(FolderUserKind::Terminal, &shell.id, &shell.title));
        let runs = self
            .runs
            .iter()
            .filter(|run| {
                run.source_cwd.as_deref().is_some_and(inside)
                    || run.worktree.as_deref() == Some(task.id.as_str())
            })
            .map(|run| user(FolderUserKind::Run, &run.id, &run.definition));
        tasks.chain(shells).chain(runs).collect()
    }
}
