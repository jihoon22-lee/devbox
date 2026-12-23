//! Automatic and manual cleanup of a closed task share these checks under the actions lock.
//! An approved command can run alongside an editor. Even in a previously clean folder there is
//! no way to attribute a new change to the command, so cleanup never restores or cleans files.
use crate::{
    cleanup::cleanup_in_progress,
    model::*,
    service::{AgentsService, Result},
    state::{AgentState, CloseHow},
};
use devbox_projects::trust::AuthorizedConfig;
use std::path::Path;

/// Why cleanup may delete a closed task's branch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Release {
    /// Every commit of the branch is on the base branch.
    Merged,
    /// The branch's own commits are not on the base branch, but what they changed is: in the
    /// squash commit the close made, or in the PR (Ruling 60). The cleanup list says so.
    OffBase,
}

/// No paths are known when a metadata comparison fails or finds changes invisible to Git.
async fn cleanup_stamp(wt: &Path) -> Result<String> {
    crate::discard_snapshot::cleanup_stamp(wt)
        .await
        .map_err(|reason| {
            tracing::warn!(reason, "work folder metadata unavailable; cleanup stopped");
            AgentsError::WorktreeDirty { files: vec![] }.into()
        })
}

impl AgentsService {
    /// The one rule the cleanup list and cleanup itself apply to a closed task's branch, so the
    /// list never offers what cleanup then refuses. A branch whose commits are all on the base
    /// branch may go, as before. Otherwise only when all of these hold:
    /// - the task closed with a note of a cleanup that stopped, so the user wanted it cleaned up;
    /// - it closed as a merge or a PR, never as a discard;
    /// - the branch is still at the head the task closed with (a folder that is left must also be
    ///   clean at that head, which its callers check);
    /// - for a merge, the commit the close made is still on the base branch: a reset of the base
    ///   past it leaves the branch the only copy of the work. A task closed before that commit was
    ///   recorded keeps the strict rule.
    pub(crate) async fn release(
        &self,
        repo: &Path,
        task: &AgentTask,
        branch: &str,
    ) -> Result<Option<Release>> {
        // Nothing to compare against keeps the branch.
        let Ok(base_branch) = task.base() else {
            return Ok(None);
        };
        if devbox_git::mutate::unmerged_count(repo, branch, base_branch)
            .await
            .map_err(git_failure)?
            == 0
        {
            return Ok(Some(Release::Merged));
        }
        let Some(pin) = task.closed_head_oid.as_deref() else {
            return Ok(None);
        };
        if task.state != AgentState::Closed || task.cleanup_error.is_none() {
            return Ok(None);
        }
        let tip = devbox_git::run::resolve(repo, &format!("refs/heads/{branch}"))
            .await
            .map_err(git_failure)?;
        if tip != pin {
            return Ok(None);
        }
        let off_base = match (task.closed_how, task.closed_merge_oid.as_deref()) {
            (Some(CloseHow::PullRequest), _) => true,
            (Some(CloseHow::Merged), Some(result)) => {
                match devbox_git::run::is_ancestor(repo, result, base_branch).await {
                    Ok(on_base) => on_base,
                    // No answer keeps the branch; the rest of the list still shows.
                    Err(error) => {
                        tracing::warn!(agent = %task.id, %error, "merge commit ancestry unknown; branch kept");
                        false
                    }
                }
            }
            _ => false,
        };
        Ok(off_base.then_some(Release::OffBase))
    }

    /// Compare the folder only when teardown commands run. A failed scan bars removal, but
    /// still let the approved commands stop resources and report a command failure first.
    pub(crate) async fn cleanup_teardown(
        &self,
        task: &AgentTask,
        wt: &Path,
        snapshot: &Option<AuthorizedConfig>,
    ) -> Result<()> {
        if snapshot
            .as_ref()
            .is_none_or(|s| s.config().agent.teardown.is_empty())
        {
            return Ok(());
        }
        let before = cleanup_stamp(wt).await;
        self.owned_worktree(task).await?;
        self.teardown_commands(task, snapshot).await?;
        let (project, _, branch) = self.owned_worktree(task).await?;
        self.pins_held(task, Path::new(&project.path), wt, &branch)
            .await?;
        // Preserve Git's paths when available. Callers recheck ownership, HEAD and Git
        // operations after this potentially long walk and before the non-forced removal.
        devbox_git::mutate::worktree_clean(wt)
            .await
            .map_err(git_failure)?;
        if before? != cleanup_stamp(wt).await? {
            return Err(AgentsError::WorktreeDirty { files: vec![] }.into());
        }
        Ok(())
    }

    /// After teardown, HEAD and the branch must still be at the head the task closed with.
    async fn pins_held(
        &self,
        task: &AgentTask,
        repo: &Path,
        wt: &Path,
        branch: &str,
    ) -> Result<()> {
        let pin = task
            .closed_head_oid
            .as_deref()
            .ok_or(AgentsError::UnsafeWorktree)?;
        let head = devbox_git::run::resolve(wt, "HEAD")
            .await
            .map_err(git_failure)?;
        let tip = devbox_git::run::resolve(repo, &format!("refs/heads/{branch}"))
            .await
            .ok();
        if head == pin && tip.as_deref() == Some(pin) {
            return Ok(());
        }
        let moved = if head != pin {
            head
        } else {
            tip.unwrap_or(head)
        };
        let base = devbox_git::run::resolve(repo, task.base()?)
            .await
            .map_err(git_failure)?;
        let unmerged = devbox_git::mutate::unmerged_count(repo, &moved, &base)
            .await
            .map_err(git_failure)?;
        Err(AgentsError::StateChanged {
            head: moved,
            base,
            unmerged,
        }
        .into())
    }

    /// Only a clean, unchanged folder may get the advice to remove submodules by force.
    pub(crate) async fn verify_cleanup_folder(&self, wt: &Path) -> Result<()> {
        devbox_git::mutate::worktree_clean(wt)
            .await
            .map_err(git_failure)?;
        if cleanup_in_progress(wt).await? {
            return Err(AgentsError::OperationInProgress.into());
        }
        if devbox_git::mutate::has_submodules(wt)
            .await
            .map_err(git_failure)?
        {
            return Err(AgentsError::WorktreeHasSubmodules {
                path: wt.to_string_lossy().into_owned(),
            }
            .into());
        }
        Ok(())
    }
}
