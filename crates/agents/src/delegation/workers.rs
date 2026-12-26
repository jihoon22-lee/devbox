//! Folder overlap is symmetric. A CLI can still be working in the folder
//! even when it no longer counts against a conversation's running limit.
use crate::{AgentMode, TaskRef, state::AgentState, store};
use devbox_harness::settings_hash::FolderId;
use rusqlite::{Transaction, params};
use std::{fs, path::Path};

pub(super) fn others(
    tx: &Transaction<'_>,
    path: &Path,
    line: Option<&str>,
    id: Option<&str>,
) -> rusqlite::Result<Vec<TaskRef>> {
    Ok(workers(tx, path, line, id)?
        .into_iter()
        .map(|w| w.task)
        .collect())
}

fn contains(parent: &Path, child: &Path) -> std::io::Result<bool> {
    let identity = FolderId::of(parent)?;
    for ancestor in child.ancestors() {
        if FolderId::of(ancestor)? == identity {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Only a new managed directory or worktree may have a missing suffix.
/// A dangling link, an unreadable component or a non-directory is uncertain.
fn destination(
    path: &Path,
    planned: bool,
) -> std::io::Result<(std::path::PathBuf, std::path::PathBuf)> {
    let mut ancestor = path;
    if planned {
        while let Err(error) = fs::symlink_metadata(ancestor) {
            if error.kind() != std::io::ErrorKind::NotFound {
                return Err(error);
            }
            ancestor = ancestor.parent().ok_or(error)?;
        }
    }
    let suffix = path
        .strip_prefix(ancestor)
        .map_err(|_| std::io::ErrorKind::InvalidInput)?;
    let existing = fs::canonicalize(ancestor)?;
    if !existing.is_dir()
        || suffix
            .components()
            .any(|part| !matches!(part, std::path::Component::Normal(_)))
    {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    Ok((existing.join(suffix), existing))
}

/// Compare the real paths and their ancestor identities, including bind
/// mounts. A planned, missing suffix cannot be an ancestor of a real target.
pub(super) fn overlap(left: &Path, right: &Path, planned: bool) -> bool {
    let (Ok(a), Ok((b, existing))) = (fs::canonicalize(left), destination(right, planned)) else {
        return true;
    };
    a.starts_with(&b)
        || b.starts_with(&a)
        || contains(&a, &existing).unwrap_or(true)
        || (existing == b && contains(&b, &a).unwrap_or(true))
}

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
        if task.state == AgentState::Closed || Some(task.id.as_str()) == but {
            continue;
        }
        if !overlap(folder, path, false) {
            use crate::chat::store::{self as chats, ReadChat};
            if task.mode != AgentMode::Chat {
                continue;
            }
            if let ReadChat::Found(chat) = chats::read(tx, &task.id)? {
                let r = &chat.record;
                // Open is stored before spawning the host. From then on, setup
                // can already be writing even without a Started record.
                let before_launch = !r.started && r.open.is_none() && r.setup_host.is_none();
                if r.process == crate::ChatProcess::Off
                    || (before_launch && r.folder.is_empty())
                    || (!overlap(folder, Path::new(&r.folder), false)
                        && (before_launch || crate::chat::procs::host_in_folder(&chat)))
                {
                    continue;
                }
            }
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
