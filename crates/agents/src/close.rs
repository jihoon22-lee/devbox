//! End a task without Git cleanup. A cancelled start keeps whatever preparation created.
use crate::{
    actions::can_end,
    chat::{model::ChatProcess, store as chats},
    model::*,
    service::{AgentsService, Result},
    state::{AgentState, CloseHow},
    tool_lifecycle::Phase,
};
use devbox_protocol::Internal;
use serde::{Deserialize, Serialize};
use std::path::Path;
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloseAgent {
    pub id: String,
    /// Only a confirmation that showed the tool running sends true.
    pub stop_running: bool,
    /// `state` of the `agents.work_running` the user confirmed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub confirmed: Option<String>,
    // The user confirmed keeping an existing worktree without comparable Git history.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub missing_git: bool,
}

/// A folder task, or a task in its project's folder that has nothing of Git to compare with. Any
/// other is closed by a discard or a merge, which keep a review record.
pub(crate) async fn ends_here(task: &AgentTask) -> bool {
    match task.location {
        TaskLocation::Managed | TaskLocation::Directory => true,
        TaskLocation::Project if task.worktree_path.is_none() && task.branch.is_none() => {
            match &task.base_branch {
                None => true,
                Some(base) => base_gone(Path::new(&task.workdir), base).await,
            }
        }
        TaskLocation::Project | TaskLocation::Worktree => false,
    }
}

/// Whether the repository can be read and `base` names no commit in it any more: a discard has
/// nothing to compare with then. A repository that cannot be read proves nothing.
async fn base_gone(repo: &Path, base: &str) -> bool {
    devbox_git::branches(repo)
        .await
        .is_ok_and(|names| names.iter().all(|name| name != base))
        && matches!(
            devbox_git::run::resolve(repo, base).await,
            Err(devbox_git::GitError::Failed { .. })
        )
}

fn canonical_directory(dir: &Path) -> bool {
    dir.is_dir() && std::fs::canonicalize(dir).is_ok_and(|real| real == dir)
}

// A failed Git command alone is not proof. Require a missing .git in an
// existing canonical directory, or a symbolic HEAD naming an absent branch.
async fn missing_history(dir: &Path) -> bool {
    if !canonical_directory(dir) {
        return false;
    }
    match std::fs::symlink_metadata(dir.join(".git")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return matches!(
                devbox_git::run::resolve(dir, "HEAD").await,
                Err(devbox_git::GitError::NotRepo)
            );
        }
        Ok(meta) if meta.is_file() || meta.is_dir() => {}
        _ => return false,
    }
    let Ok((0, reference, _)) =
        devbox_git::run::output(dir, &["symbolic-ref", "--quiet", "HEAD"]).await
    else {
        return false;
    };
    let reference = reference.trim_end_matches('\n');
    reference.starts_with("refs/heads/")
        && matches!(devbox_git::run::output(dir,&["show-ref","--verify","--quiet",reference]).await, Ok((1, _, diagnostic)) if diagnostic.is_empty())
}

impl AgentsService {
    /// This proof is valid only for ending the task while retaining the entire work folder.
    pub(crate) async fn without_git_history(&self, task: &AgentTask) -> bool {
        match task.location {
            TaskLocation::Project if task.worktree_path.is_none() && task.branch.is_none() => {
                let Ok(path) = self.query_directory(task).await else {
                    return false;
                };
                path == Path::new(&task.workdir) && missing_history(&path).await
            }
            TaskLocation::Worktree => {
                let Ok((project, path, _)) = self.recorded_worktree(task).await else {
                    return false;
                };
                // Only the checkout's HEAD is compared. A different repository
                // in the same folder must not stand in for the recorded worktree.
                match std::fs::symlink_metadata(path.join(".git")) {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        // A project may be a repository subfolder. An owned checkout
                        // must be a root, so a parent's HEAD cannot supply its history.
                        let missing = match devbox_git::diff::folder_prefix(&path).await {
                            Ok(prefix) => !prefix.is_empty(),
                            Err(devbox_git::GitError::NotRepo) => true,
                            Err(_) => false,
                        };
                        missing
                            && canonical_directory(&path)
                            && std::fs::symlink_metadata(path.join(".git"))
                                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
                    }
                    Ok(meta) if meta.is_file() => {
                        if std::fs::symlink_metadata(Path::new(&project.path).join(".git"))
                            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
                        {
                            // The gitfile still points at the missing repository.
                            return matches!(
                                devbox_git::run::resolve(&path, "HEAD").await,
                                Err(devbox_git::GitError::NotRepo)
                            );
                        }
                        missing_history(&path).await && self.owned_worktree(task).await.is_ok()
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// The actor is held. A launch queued behind the hold will see the closed task.
    /// If the launch won the race, check the actual instruction rows before stopping it.
    pub(crate) async fn can_cancel_start_held(&self, task: &AgentTask) -> Result<bool> {
        if task.mode != AgentMode::Chat
            || task.state != AgentState::Preparing
            || !task.chat.is_some_and(|chat| {
                chat.generation == 0 && chat.process == ChatProcess::Starting && !chat.unknown
            })
        {
            return Ok(false);
        }
        let id = task.id.clone();
        self.db
            .read(move |tx| chats::before_first_send(tx, &id))
            .await
            .internal("check first instruction")
    }

    pub async fn close(&self, p: CloseAgent) -> Result<AgentTask> {
        let _guard = self.actions.lock().await;
        let task = self.get(&p.id).await?;
        let held = self
            .hold_chat(&task, p.stop_running, p.confirmed.as_deref())
            .await?;
        let cancelling = self.can_cancel_start_held(&task).await?;
        if !cancelling {
            can_end(&task)?;
        }
        let worktree = task.location == TaskLocation::Worktree;
        if p.missing_git && (!worktree || cancelling) {
            return Err(AgentsError::CloseUnavailable.into());
        }
        // A missing folder and an existing folder without history have different
        // confirmations. Check the same condition before and after stopping the tool.
        let missing_history = if worktree {
            p.missing_git
        } else {
            !ends_here(&task).await
        };
        let matches_confirmation = async || {
            if missing_history {
                self.without_git_history(&task).await
            } else {
                // A cancelled start may still be creating the checkout.
                !worktree || cancelling || self.worktree_gone(&task).await
            }
        };
        if !matches_confirmation().await {
            return Err(AgentsError::CloseUnavailable.into());
        }
        // A conversation has no terminal, and was asked about.
        if !p.stop_running && self.tool_alive(&task).await? {
            return Err(AgentsError::ToolRunning.into());
        }
        if worktree || missing_history {
            self.look_again(&held, &task).await?;
        }
        self.quiesce(&task).await?;
        let usage = self.closure_usage(&task.id).await;
        if !matches_confirmation().await {
            return Err(AgentsError::CloseUnavailable.into());
        }
        self.close_task(&task.id, CloseHow::Ended, usage, |_, task| {
            task.terminal_id = None;
            // No review was stored. Keep the worktree and branch names for the record.
            task.base_branch = None;
            Ok(())
        })
        .await?;
        self.get(&task.id).await
    }

    /// The terminal is there and nothing proves that this launch's tool ended.
    async fn tool_alive(&self, task: &AgentTask) -> Result<bool> {
        let Some(terminal) = &task.terminal_id else {
            return Ok(false);
        };
        let sessions = self
            .terminal
            .tmux()
            .list()
            .await
            .internal("close session list")?;
        Ok(sessions.iter().any(|s| &s.name == terminal)
            && !matches!(self.tool_phase(task).await, Ok(Some(Phase::Ended(_)))))
    }
}
