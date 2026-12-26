//! Deleting past tasks for good. What goes is what Devbox itself keeps of a task: its rows, its
//! folder in the data folder, its words in the index and, once its work folder is gone, the hooks
//! folder beside that. Its work folder, its branch, its runs and the tool's own conversation stay.
//!
//! The write to `devbox.db` is the deletion. The folders and the index come after it, and what the
//! end of the daemon leaves of them goes at the next start, because `agents_deleted` names it.

use crate::{
    AgentsHistoryDeletedTopic,
    antigravity::{self, Removal},
    chat::model::ChatProcess,
    create::is_task_id,
    model::{AgentTask, AgentsError},
    prepare::no_symlink_ancestors,
    service::{AgentsService, Result, now_ms},
    state::AgentState,
    store,
};
use devbox_protocol::Internal;
use rusqlite::Transaction;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::Metadata,
    io::ErrorKind,
    path::{Path, PathBuf},
};
use ts_rs::TS;

/// Tasks of one request to delete, and of one question.
const DELETED_AT_ONCE: usize = 200;
const ASKED_AT_ONCE: usize = 500;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeleteHistory {
    /// 1 to 200 tasks. One that is named twice counts once.
    pub ids: Vec<String>,
    // Of those tasks, the ones whose cleanup warning was shown before confirmation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<Vec<String>>", optional)]
    pub confirmed_cleanup: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DeletedHistory {
    /// Also those that were deleted before.
    pub deleted: Vec<String>,
    pub kept: Vec<KeptHistory>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct KeptHistory {
    pub id: String,
    pub reason: KeptReason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum KeptReason {
    /// The task is not closed.
    Open,
    /// Its tool is still being ended.
    Ending,
    /// Its work folder is there because cleaning it up failed.
    Cleaning,
    /// Its work folder can still be cleaned up, and the user has not been told.
    CleanupUnconfirmed,
    /// There is no such task.
    Missing,
    Children,
    Result,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetDeleted {
    /// 1 to 500 tasks.
    pub ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DeletedIds {
    pub ids: Vec<String>,
}

/// Daily cleanup must keep even resources that Devbox cannot remove manually.
pub(super) enum Deletion {
    Daily,
    Manual { confirmed: bool },
}

/// Why a task's record stays. The only place that knows a reason. [`AgentsService::delete_one`]
/// asks in the write that deletes, so nothing comes between. `runs`: the terminal of one that was
/// a conversation, whose record is what keeps the tool from being opened beside it.
pub(crate) fn blocked(
    tx: &Transaction<'_>,
    task: &AgentTask,
    folder_left: bool,
    runs: bool,
    cleanup_unconfirmed: bool,
) -> rusqlite::Result<Option<KeptReason>> {
    let tool = task.chat.as_ref().map(|chat| chat.process);
    Ok(if task.state != AgentState::Closed {
        Some(KeptReason::Open)
    } else if runs || tool.is_some_and(|process| process != ChatProcess::Off) {
        Some(KeptReason::Ending)
    } else if folder_left && task.cleanup_error.is_some() {
        Some(KeptReason::Cleaning)
    } else if cleanup_unconfirmed {
        Some(KeptReason::CleanupUnconfirmed)
    } else if crate::delegation::news::busy_child(tx, &task.id)? {
        Some(KeptReason::Children)
    } else if crate::delegation::news::keeps_result(tx, &task.id)? {
        Some(KeptReason::Result)
    } else {
        None
    })
}

/// Each ID once, in the order asked.
fn distinct(ids: Vec<String>, most: usize) -> Result<Vec<String>> {
    let mut seen = HashSet::new();
    let ids: Vec<String> = ids
        .into_iter()
        .filter(|id| seen.insert(id.clone()))
        .collect();
    if ids.is_empty() || ids.len() > most {
        return Err(AgentsError::InvalidInput.into());
    }
    Ok(ids)
}

/// What Devbox keeps of the task in a folder: scripts, instructions and images. `None` for an ID
/// that `new_id` does not make, so that no row leads elsewhere.
fn own_folder(data: &Path, id: &str) -> Option<PathBuf> {
    is_task_id(id).then(|| data.join("agents").join(id))
}

/// Whether nothing is where it was `looked` for. What cannot be looked at may be there.
pub(super) fn is_gone(looked: std::io::Result<Metadata>) -> bool {
    looked.is_err_and(|error| error.kind() == ErrorKind::NotFound)
}

/// Removes the hooks folder of the deleted task `id` beside its work folder `work`, once that is
/// gone. As long as it is there, all beside it stays too.
fn remove_hooks_folder(work: &str, id: &str, devbox: &str) {
    let hooks = antigravity::hooks_dir(work);
    // Devbox writes none below a link.
    let reached = hooks.parent().map(no_symlink_ancestors);
    if !is_gone(std::fs::symlink_metadata(work)) || !matches!(reached, Some(Ok(()))) {
        return;
    }
    match antigravity::remove_hooks_dir(work, id, devbox) {
        // Said again at each start.
        Ok(Removal::Kept) => tracing::debug!(
            agent = %id,
            "hooks folder of a deleted task kept: it holds files devbox did not write"
        ),
        Ok(Removal::Removed | Removal::NotOwned) => {}
        Err(error) => {
            tracing::warn!(agent = %id, kind = ?error.kind(), "hooks folder of a deleted task was not removed")
        }
    }
}

/// Removes the task's own folder if it is there. A link in its place goes, what it leads to stays.
fn remove_own_folder(data: &Path, folder: &Path, id: &str) {
    let removed =
        no_symlink_ancestors(&data.join("agents")).and_then(|()| std::fs::remove_dir_all(folder));
    if let Err(error) = removed
        && error.kind() != ErrorKind::NotFound
    {
        // The path names the user's home: the kind alone.
        tracing::warn!(agent = %id, kind = ?error.kind(), "folder of a deleted task was not removed");
    }
}

impl AgentsService {
    /// Deletes one task after the other, each in a write of its own: the answers of open
    /// conversations wait for the same writer. The first failure is the answer, after the others
    /// were deleted.
    pub async fn delete_history(&self, p: DeleteHistory) -> Result<DeletedHistory> {
        let mut answer = DeletedHistory {
            deleted: vec![],
            kept: vec![],
        };
        let mut failure = None;
        let confirmed: HashSet<_> = p.confirmed_cleanup.into_iter().collect();
        for id in distinct(p.ids, DELETED_AT_ONCE)? {
            match self.delete_one(&id, confirmed.contains(&id)).await {
                Ok(Ok(())) => answer.deleted.push(id),
                Ok(Err(reason)) => answer.kept.push(KeptHistory { id, reason }),
                // One that cannot be read must not keep the others.
                Err(error) => failure = failure.or(Some(error)),
            }
        }
        // Before a failure too: these are gone.
        self.tell_deleted(&answer.deleted);
        failure.map_or(Ok(answer), Err)
    }

    /// Tells every window which records are gone.
    pub(crate) fn tell_deleted(&self, ids: &[String]) {
        if !ids.is_empty() {
            let ids = ids.to_vec();
            self.hub
                .publish::<AgentsHistoryDeletedTopic>(self.db.rev(), &DeletedIds { ids });
        }
    }

    /// Which of these tasks were deleted.
    pub async fn deleted(&self, p: GetDeleted) -> Result<DeletedIds> {
        let ids = distinct(p.ids, ASKED_AT_ONCE)?;
        let deleted = self.db.read(move |tx| {
            let mut found = vec![];
            for id in ids {
                if store::is_deleted(tx, &id)? {
                    found.push(id);
                }
            }
            Ok(found)
        });
        let ids = deleted.await.internal("read deleted tasks")?;
        Ok(DeletedIds { ids })
    }

    /// Deletes the record of one closed task, or says why it stays. One that was deleted before
    /// is deleted. The caller tells the windows.
    pub(crate) async fn delete_one(
        &self,
        id: &str,
        confirmed_cleanup: bool,
    ) -> Result<std::result::Result<(), KeptReason>> {
        self.delete_unless(
            id,
            Deletion::Manual {
                confirmed: confirmed_cleanup,
            },
            |_, _| Ok(None),
        )
        .await
    }

    /// The same, but the caller may have a reason of its own to keep the task. It is asked for in
    /// the write that deletes.
    pub(super) async fn delete_unless<R: From<KeptReason> + Send + 'static>(
        &self,
        id: &str,
        mode: Deletion,
        kept: impl FnOnce(&Transaction<'_>, &AgentTask) -> rusqlite::Result<Option<R>> + Send + 'static,
    ) -> Result<std::result::Result<(), R>> {
        // Not while its folder is cleaned up, it is reviewed or closed.
        let _guard = self.actions.lock().await;
        let asked = id.to_owned();
        let task = self
            .db
            .read(move |tx| store::get(tx, &asked))
            .await
            .internal("read past task")?;
        let runs = match &task {
            Some(task) if task.was_chat && task.state == AgentState::Closed => {
                self.terminal_runs(task).await
            }
            _ => false,
        };
        let daily = matches!(mode, Deletion::Daily);
        let cleanup_unconfirmed = match &task {
            Some(task) if daily => {
                // A scan is only a shortlist. A returned branch or an uncertain answer
                // keeps its record even when manual cleanup could not remove it.
                match (&task.project_id, &task.branch) {
                    (Some(project), Some(branch)) => self
                        .branches(project)
                        .await
                        .is_none_or(|refs| refs.contains(&format!("refs/heads/{branch}"))),
                    (None, Some(_)) => true,
                    _ => false,
                }
            }
            Some(task)
                if matches!(mode, Deletion::Manual { confirmed: false })
                    && task.worktree_path.is_some() =>
            {
                self.cleanup_available(task).await
            }
            _ => false,
        };
        let folder_left = match task.as_ref().and_then(|task| task.worktree_path.as_ref()) {
            Some(path) => !is_gone(tokio::fs::symlink_metadata(path).await),
            None => false,
        };
        let checked = task;
        let (asked, now, stops) = (id.to_owned(), now_ms(), self.stops_at_deletion());
        let hub = self.hub.clone();
        let written = self
            .db
            .write_checked_with_commit(
                move |tx| {
                    let Some(task) = store::get(tx, &asked)? else {
                        let before = store::is_deleted(tx, &asked)?;
                        return Ok(Err((!before).then_some(KeptReason::Missing.into())));
                    };
                    if daily
                        && (folder_left
                            || checked.as_ref().is_none_or(|prior| {
                                prior.worktree_path != task.worktree_path
                                    || prior.project_id != task.project_id
                                    || prior.branch != task.branch
                                    || prior.was_chat != task.was_chat
                            }))
                    {
                        return Ok(Err(Some(KeptReason::Cleaning.into())));
                    }
                    let reason = match blocked(tx, &task, folder_left, runs, cleanup_unconfirmed)? {
                        Some(reason) => Some(reason.into()),
                        None => kept(tx, &task)?,
                    };
                    if reason.is_some() {
                        return Ok(Err(reason));
                    }
                    let changed = crate::delegation::ends::forget(tx, &asked)?;
                    store::delete(tx, &asked, &task, now)?;
                    Ok(Ok(changed))
                },
                move |changed, rev| {
                    if stops {
                        std::process::abort();
                    }
                    for survivor in changed {
                        survivor.announce(&hub, rev);
                    }
                },
            )
            .await
            .internal("delete past task")?;
        if let Err(Some(reason)) = written {
            return Ok(Err(reason));
        }
        // It is deleted. What fails from here on is done at the next start.
        self.finish_deletions(Some(id)).await;
        if let Some(index) = self.history.get()
            && index.look_again(&[id.to_owned()]).await.is_err()
        {
            tracing::warn!(agent = %id, "a deleted task is still in the index");
        }
        Ok(Ok(()))
    }

    /// Removes the folders that the deleted tasks, or the one of them, still have. Those that
    /// `agents_deleted` does not name stay. The index finds its own leftovers when it compares.
    pub(super) async fn finish_deletions(&self, one: Option<&str>) {
        let one = one.map(str::to_owned);
        let deleted = self
            .db
            .read(move |tx| store::deleted_folders(tx, one.as_deref()));
        let Ok(deleted) = deleted.await else {
            tracing::warn!("deleted tasks were not read");
            return;
        };
        let data = self.paths.data_dir.clone();
        let devbox = self.devbox_bin.clone();
        // A piece of an image that is being written would make its folder again.
        let _images = self.chats.images.lock().await;
        let removed = tokio::task::spawn_blocking(move || {
            for (id, work) in deleted {
                // A row that no version of Devbox wrote leads nowhere.
                let Some(own) = own_folder(&data, &id) else {
                    continue;
                };
                remove_own_folder(&data, &own, &id);
                if let Some(work) = work {
                    remove_hooks_folder(&work, &id, &devbox);
                }
            }
        });
        if removed.await.is_err() {
            tracing::warn!("folders of deleted tasks were not removed");
        }
    }
}
