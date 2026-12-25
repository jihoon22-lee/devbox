//! Folder overlap is symmetric. A CLI can still be working in the folder
//! even when it no longer counts against a conversation's running limit.
use crate::{AgentMode, TaskRef, state::AgentState, store};
use devbox_harness::settings_hash::FolderId;
use rusqlite::{Transaction, params};
use std::{fs, path::Path};

/// Real paths cover symlinks. Comparing the identities of their ancestors
/// also covers aliases through a mount. Unreadable folders are not disjoint.
pub(super) fn overlap(left: &Path, right: &Path) -> bool {
    fn contains(parent: &Path, child: &Path) -> std::io::Result<bool> {
        let identity = FolderId::of(parent)?;
        for ancestor in child.ancestors() {
            if FolderId::of(ancestor)? == identity {
                return Ok(true);
            }
        }
        Ok(false)
    }
    let (Ok(a), Ok(b)) = (fs::canonicalize(left), fs::canonicalize(right)) else {
        return true;
    };
    a.starts_with(&b)
        || b.starts_with(&a)
        || contains(&a, &b).unwrap_or(true)
        || contains(&b, &a).unwrap_or(true)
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
        if !overlap(folder, path) {
            use crate::chat::store::{self as chats, ReadChat};
            if task.mode != AgentMode::Chat {
                continue;
            }
            if let ReadChat::Found(chat) = chats::read(tx, &task.id)?
                && (chat.record.process == crate::ChatProcess::Off
                    || chat.record.folder.is_empty()
                    || !overlap(folder, Path::new(&chat.record.folder)))
            {
                continue;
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
