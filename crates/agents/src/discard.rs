//! Discard: end a task and remove the work folder and branch devbox made for it.
use crate::{
    chat::model::ChatProcess,
    closed_review::Closure,
    model::*,
    service::{AgentsService, Result},
};
use devbox_protocol::Fail;
use std::path::Path;

/// Whether nothing of the task ran when this discard began. One that cannot be read never says so:
/// for it the receipt, which names the generation, decides alone.
fn ended(task: &AgentTask) -> bool {
    let chat = task.chat.as_ref();
    chat.map_or(task.tool_exited, |chat| {
        matches!(chat.process, ChatProcess::Off | ChatProcess::Unknown)
    })
}

impl AgentsService {
    pub async fn discard(&self, p: DiscardAgent) -> Result<AgentTask> {
        // Hash before the lock; under it, the confirmed hash is checked again by metadata only.
        let hashed = self.hash_for_discard(&p).await;
        let _guard = self.actions.lock().await;
        let task = self.get(&p.id).await?;
        let held = self
            .hold_chat(&task, p.stop_running, p.confirmed.as_deref())
            .await?;
        let base_branch = task.base()?;
        // An unlaunched worktree can only be closed without deleting its files.
        if task.worktree_path.is_some() || !self.can_cancel_start_held(&task).await? {
            crate::actions::can_end(&task)?;
        }
        if task.worktree_path.is_none() && task.branch.is_none() {
            let project_id = task.owner_project()?;
            let project = self
                .projects
                .get(project_id)
                .await
                .map_err(|e| Fail::Internal(format!("inline discard project: {e:?}")))?
                .ok_or(AgentsError::ProjectNotFound {
                    id: project_id.into(),
                })?;
            let repo = self.query_directory(&task).await?;
            if task.workdir != project.path || repo != Path::new(&project.path) {
                return Err(AgentsError::UnsafeWorktree.into());
            }
            let head = devbox_git::run::resolve(&repo, "HEAD")
                .await
                .map_err(git_failure)?;
            let base = devbox_git::run::resolve(&repo, base_branch)
                .await
                .map_err(git_failure)?;
            let commits = devbox_git::mutate::unmerged_count(&repo, &head, &base)
                .await
                .map_err(git_failure)?;
            if head != p.expect.head_oid
                || p.expect.unmerged_commits != Some(commits)
                || p.expect
                    .base_oid
                    .as_ref()
                    .is_some_and(|expected| expected != &base)
            {
                return Err(AgentsError::StateChanged {
                    head,
                    base,
                    unmerged: commits,
                }
                .into());
            }
            self.look_again(&held, &task).await?;
            self.quiesce(&task).await?;
            self.record_quiesced(&task.id).await?;
            let current_head = devbox_git::run::resolve(&repo, "HEAD")
                .await
                .map_err(git_failure)?;
            let current_base = devbox_git::run::resolve(&repo, base_branch)
                .await
                .map_err(git_failure)?;
            let current_commits =
                devbox_git::mutate::unmerged_count(&repo, &current_head, &current_base)
                    .await
                    .map_err(git_failure)?;
            if current_head != head || current_base != base || current_commits != commits {
                return Err(AgentsError::StateChanged {
                    head: current_head,
                    base: current_base,
                    unmerged: current_commits,
                }
                .into());
            }
            let review = self.capture_review(&task, &repo, &head, &base).await?;
            let usage = self.closure_usage(&task.id).await;
            self.close_record(
                &task.id,
                Closure::Discarded,
                p.expect.head_oid.clone(),
                usage,
                review,
            )
            .await?;
            return self.get(&task.id).await;
        }
        let (project, wt, branch) = self.owned_worktree(&task).await?;
        let repo = Path::new(&project.path);
        self.check_expect(&task, repo, &wt, &branch, &p.expect)
            .await?;
        let base = devbox_git::run::resolve(repo, base_branch)
            .await
            .map_err(git_failure)?;
        let review = self
            .capture_review(&task, repo, &p.expect.head_oid, &base)
            .await?;
        let hashed = self
            .confirm_discard_snapshot(hashed, &wt, &p.expect.head_oid, &base, &p.expect)
            .await?;
        let snapshot = self.authorize_teardown(&task, &project).await?;
        // Asked before anything stops, so a refused discard leaves the task running.
        self.require_unused_folder(&task, &wt).await?;
        self.look_again(&held, &task).await?;
        self.quiesce(&task).await?;
        self.record_quiesced(&task.id).await?;
        // The agent and its processes are stopped: the head, branch and folder must still be what
        // the user confirmed, so what changed while they stopped, a commit that changes no file
        // included, is refused before the teardown runs.
        self.check_expect(&task, repo, &wt, &branch, &p.expect)
            .await?;
        let base = devbox_git::run::resolve(repo, base_branch)
            .await
            .map_err(git_failure)?;
        self.verify_discard_snapshot(&hashed, &wt, &p.expect.head_oid, &base)
            .await?;
        let usage = self.closure_usage(&task.id).await;
        let commands = snapshot
            .as_ref()
            .map(|s| s.config().agent.teardown.as_slice())
            .unwrap_or_default();
        let receipt = self.discard_retry.lock().await.take();
        // Repeating a teardown which rewrites its log would invalidate every confirmation.
        if !ended(&task) || receipt != Some(hashed.receipt(&task, commands, &hashed.stamp)) {
            self.teardown_commands(&task, &snapshot).await?;
        }
        // A concurrent writer can change a file while teardown is running. We cannot
        // distinguish that edit from teardown output, so require a fresh confirmation
        // for either, even when all Git refs are unchanged.
        self.owned_worktree(&task).await?;
        self.check_expect(&task, repo, &wt, &branch, &p.expect)
            .await?;
        let base = devbox_git::run::resolve(repo, base_branch)
            .await
            .map_err(git_failure)?;
        // Keep the specific refusal for a submodule initialized by teardown.
        crate::discard_snapshot::require_discardable_submodules(&wt).await?;
        let stamp = self
            .verified_discard_stamp(&hashed, &wt, &p.expect.head_oid, &base)
            .await?;
        if stamp != hashed.stamp {
            if !commands.is_empty() {
                *self.discard_retry.lock().await = Some(hashed.receipt(&task, commands, &stamp));
            }
            return Err(crate::discard_snapshot::changed(&wt, &p.expect.head_oid, &base).await);
        }
        // Asked again before the task closes: a closed task cannot be discarded again, and its
        // unmerged folder would then have no way out.
        if let Err(error) = self.require_unused_folder(&task, &wt).await {
            // The teardown ran; an unchanged confirmation does not run it again.
            if !commands.is_empty() {
                *self.discard_retry.lock().await = Some(hashed.receipt(&task, commands, &stamp));
            }
            return Err(error);
        }
        // Freeze the confirmed outcome before cleanup can remove its Git resources.
        self.close_record(
            &task.id,
            Closure::Discarded,
            p.expect.head_oid.clone(),
            usage,
            review,
        )
        .await?;
        let cleanup: Result<()> = async {
            crate::discard_snapshot::require_discardable_submodules(&wt).await?;
            devbox_git::mutate::worktree_remove(repo, &wt, true)
                .await
                .map_err(git_failure)?;
            self.remove_agy_hooks(&task);
            devbox_git::mutate::delete_branch_at(repo, &branch, &p.expect.head_oid)
                .await
                .map_err(git_failure)?;
            self.record_resources(&task.id, crate::tracker::Resources::Planned)
                .await?;
            Ok(())
        }
        .await;
        if let Err(error) = cleanup {
            // Closed records retain their ownership and report partial cleanup.
            self.record_cleanup_error(&task.id, &error).await;
        }
        self.get(&task.id).await
    }
}
