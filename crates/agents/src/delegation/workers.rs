//! Folder overlap is symmetric. A CLI can still be working in the folder
//! even when it no longer counts against a conversation's running limit.
use crate::{AgentMode, TaskRef, state::AgentState, store};
use rusqlite::{Transaction, params};
use std::path::Path;

pub(crate) struct Worker {
    pub task: TaskRef,
    pub runs: bool,
}

pub(crate) fn workers(
    tx: &Transaction<'_>,
    folder: &Path,
    line: Option<&str>,
    but: Option<&str>,
) -> rusqlite::Result<Vec<Worker>> {
    let mut found = Vec::new();
    for task in store::list(tx, i64::MAX)? {
        let path = Path::new(&task.workdir);
        if task.state == AgentState::Closed
            || Some(task.id.as_str()) == but
            || !(folder.starts_with(path) || path.starts_with(folder))
        {
            continue;
        }
        let runs = match task.mode {
            AgentMode::Chat => super::seats::busy(tx, &task.id)?,
            AgentMode::Cli => matches!(
                task.state,
                AgentState::Preparing | AgentState::Running | AgentState::Waiting
            ),
        };
        if !runs
            && let Some(line) = line
            && tx
                .prepare("SELECT 1 FROM agents_children WHERE line=?1 AND task=?2")?
                .exists(params![line, task.id])?
        {
            continue;
        }
        found.push(Worker {
            task: TaskRef {
                id: task.id,
                title: task.title,
                closed: false,
            },
            runs,
        });
    }
    Ok(found)
}
