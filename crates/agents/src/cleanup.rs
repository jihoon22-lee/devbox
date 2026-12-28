use crate::{
    cleanup_safety::Release,
    in_use::UsedFolder,
    model::*,
    service::{AgentsService, Result},
    state::AgentState,
    store,
    tracker::Resources,
};
use devbox_protocol::{Done, Fail};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

fn safe_path(path: &Path) -> bool {
    path.is_absolute()
        && path
            .ancestors()
            .all(|p| !std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink()))
        && std::fs::canonicalize(path).is_ok_and(|p| p == path)
}

impl AgentsService {
    /// Only records and paths. A non-deleting close may need this when Git metadata
    /// is absent. Destructive operations require the registration checks below.
    pub(crate) async fn recorded_worktree(
        &self,
        task: &AgentTask,
    ) -> Result<(devbox_projects::Project, PathBuf, String)> {
        let project_id = task.owner_project()?;
        let project = self
            .projects
            .get(project_id)
            .await
            .map_err(|e| Fail::Internal(format!("agent ownership project: {e:?}")))?
            .ok_or_else(|| AgentsError::ProjectNotFound {
                id: project_id.into(),
            })?;
        let (Some(path), Some(branch)) = (&task.worktree_path, &task.branch) else {
            return Err(AgentsError::UnsafeWorktree.into());
        };
        let slug = branch
            .strip_prefix("agent/")
            .ok_or(AgentsError::UnsafeWorktree)?;
        let expected = crate::plan::worktree_dir(Path::new(&project.path), slug)
            .map_err(|_| AgentsError::UnsafeWorktree)?;
        let path = PathBuf::from(path);
        if expected != path
            || task.workdir != path.to_string_lossy()
            || !safe_path(&path)
            || !safe_path(Path::new(&project.path))
        {
            return Err(AgentsError::UnsafeWorktree.into());
        }
        let id = task.id.clone();
        let binding = self
            .db
            .read(move |tx| store::binding(tx, &id))
            .await
            .map_err(|e| Fail::Internal(format!("agent ownership binding: {e}")))?;
        if !binding.is_some_and(|b| b.resources == Resources::Owned) {
            return Err(AgentsError::UnsafeWorktree.into());
        }
        Ok((project, path, branch.clone()))
    }

    pub async fn owned_worktree(
        &self,
        task: &AgentTask,
    ) -> Result<(devbox_projects::Project, PathBuf, String)> {
        let (project, path, branch) = self.recorded_worktree(task).await?;
        let repo = Path::new(&project.path);
        let records = devbox_git::run::git(repo, &["worktree", "list", "--porcelain", "-z"])
            .await
            .map_err(git_failure)?;
        let registered = records.split("\0\0").skip(1).any(|record| {
            let fields: Vec<_> = record.split('\0').collect();
            fields.first().and_then(|f| f.strip_prefix("worktree ")) == path.to_str()
                && !fields
                    .iter()
                    .any(|f| f.starts_with("locked") || f.starts_with("prunable"))
        });
        let common = devbox_git::run::git(
            repo,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )
        .await
        .map_err(git_failure)?;
        let owned_common = devbox_git::run::git(
            &path,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )
        .await
        .map_err(git_failure)?;
        if !registered
            || std::fs::canonicalize(common.trim_end_matches('\n'))
                .map_err(|_| AgentsError::UnsafeWorktree)?
                != std::fs::canonicalize(owned_common.trim_end_matches('\n'))
                    .map_err(|_| AgentsError::UnsafeWorktree)?
        {
            return Err(AgentsError::UnsafeWorktree.into());
        }
        Ok((project, path, branch))
    }

    async fn absent_worktree<'a>(
        &self,
        task: &'a AgentTask,
    ) -> Result<(devbox_projects::Project, &'a String, &'a String)> {
        let project_id = task.owner_project()?;
        let project = self
            .projects
            .get(project_id)
            .await
            .map_err(|e| Fail::Internal(format!("agent ownership project: {e:?}")))?
            .ok_or_else(|| AgentsError::ProjectNotFound {
                id: project_id.into(),
            })?;
        let (Some(path), Some(branch)) = (&task.worktree_path, &task.branch) else {
            return Err(AgentsError::UnsafeWorktree.into());
        };
        let slug = branch
            .strip_prefix("agent/")
            .ok_or(AgentsError::UnsafeWorktree)?;
        let expected = crate::plan::worktree_dir(Path::new(&project.path), slug)
            .map_err(|_| AgentsError::UnsafeWorktree)?;
        if expected != Path::new(path)
            || task.workdir != *path
            || !safe_path(Path::new(&project.path))
            || !expected.parent().is_some_and(safe_path)
            || !std::fs::symlink_metadata(&expected)
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        {
            return Err(AgentsError::UnsafeWorktree.into());
        }
        let id = task.id.clone();
        let binding = self
            .db
            .read(move |tx| store::binding(tx, &id))
            .await
            .map_err(|e| Fail::Internal(format!("agent ownership binding: {e}")))?;
        if !binding.is_some_and(|b| b.resources == Resources::Owned) {
            return Err(AgentsError::UnsafeWorktree.into());
        }
        Ok((project, path, branch))
    }

    /// A missing checkout can leave a prunable registration. Nothing is pruned,
    /// and a locked checkout may simply be offline.
    pub(crate) async fn worktree_gone(&self, task: &AgentTask) -> bool {
        if task.location != TaskLocation::Worktree
            || task.state == AgentState::Closed
            || !std::fs::symlink_metadata(&task.workdir)
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        {
            return false;
        }
        let Ok((project, path, _)) = self.absent_worktree(task).await else {
            return false;
        };
        let path = Path::new(path);
        let Some(parent) = path.parent() else {
            return false;
        };
        let Ok(mut entries) = std::fs::read_dir(parent) else {
            return false;
        };
        if !entries.all(|entry| entry.is_ok_and(|entry| entry.path() != path)) {
            return false;
        }
        let Ok(trees) = devbox_git::cleanup::worktrees(Path::new(&project.path)).await else {
            return false;
        };
        trees.iter().any(|tree| tree.path == project.path)
            && trees.iter().all(|tree| {
                Path::new(&tree.path) != path || (tree.prunable && !tree.locked && !tree.main)
            })
            && std::fs::symlink_metadata(path)
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    }

    pub(crate) async fn owned_absent_branch(
        &self,
        task: &AgentTask,
    ) -> Result<(devbox_projects::Project, String, Release)> {
        if task.state != AgentState::Closed {
            return Err(AgentsError::UnsafeWorktree.into());
        }
        let (project, path, branch) = self.absent_worktree(task).await?;
        let tasks = self.cleanup_tasks(task.owner_project()?).await?;
        if tasks.iter().any(|t| {
            t.state != AgentState::Closed
                && (t.branch == task.branch || t.worktree_path == task.worktree_path)
        }) {
            return Err(AgentsError::UnsafeWorktree.into());
        }
        let repo = Path::new(&project.path);
        if task.closed_head_oid.as_deref()
            != Some(
                devbox_git::run::resolve(repo, branch)
                    .await
                    .map_err(git_failure)?
                    .as_str(),
            )
        {
            return Err(AgentsError::UnsafeWorktree.into());
        }
        let records = devbox_git::run::git(repo, &["worktree", "list", "--porcelain", "-z"])
            .await
            .map_err(git_failure)?;
        // Stale and locked registrations also retain the ref; never prune metadata here.
        if records
            .split_terminator('\0')
            .any(|f| f == format!("worktree {path}") || f == format!("branch refs/heads/{branch}"))
            || !devbox_git::branches(repo)
                .await
                .map_err(git_failure)?
                .contains(branch)
        {
            return Err(AgentsError::UnsafeWorktree.into());
        }
        let release = self
            .release(repo, task, branch)
            .await?
            .ok_or(AgentsError::UnsafeWorktree)?;
        Ok((project, branch.clone(), release))
    }

    async fn cleanup_tasks(&self, project_id: &str) -> Result<Vec<AgentTask>> {
        let project_id = project_id.to_owned();
        self.db
            .read(move |tx| {
                Ok(store::list(tx, i64::MIN)?
                    .into_iter()
                    .filter(|t| {
                        t.owner_project().ok() == Some(project_id.as_str())
                            && t.closed_how != Some(crate::state::CloseHow::Archived)
                    })
                    .collect())
            })
            .await
            .map_err(|e| Fail::Internal(format!("agent cleanup tasks: {e}")))
    }

    pub async fn cleanup_candidates(&self, p: CleanupCandidates) -> Result<CleanupOptions> {
        let tasks = self.cleanup_tasks(&p.project_id).await?;
        let users = self.folder_users().await?;
        let mut in_use = Vec::new();
        let mut worktrees = Vec::new();
        let mut branches = Vec::new();
        let mut off_base = Vec::new();
        let mut submodules = Vec::new();
        for task in tasks.iter().filter(|t| t.state == AgentState::Closed) {
            // A matching path name is never ownership evidence. Keep unknown/partial resources.
            let Ok((project, path, branch)) = self.owned_worktree(task).await else {
                if let Ok((_, branch, release)) = self.owned_absent_branch(task).await {
                    if release == Release::OffBase {
                        off_base.push(branch.clone());
                    }
                    branches.push(branch);
                }
                continue;
            };
            if tasks.iter().any(|t| {
                t.state != AgentState::Closed
                    && (t.worktree_path == task.worktree_path || t.branch == task.branch)
            }) {
                continue;
            }
            if task.closed_head_oid.as_deref()
                != Some(
                    devbox_git::run::resolve(&path, "HEAD")
                        .await
                        .map_err(git_failure)?
                        .as_str(),
                )
            {
                continue;
            }
            if devbox_git::current_branch(&path)
                .await
                .map_err(git_failure)?
                .as_deref()
                != Some(&branch)
                || cleanup_in_progress(&path).await?
                || !devbox_git::status(&path).await.map_err(git_failure)?.clean
            {
                continue;
            }
            let Some(release) = self
                .release(Path::new(&project.path), task, &branch)
                .await?
            else {
                continue;
            };
            if let Err(error) = devbox_git::mutate::require_visible_changes(&path).await {
                if !matches!(error, devbox_git::GitError::WorktreeChangesHidden) {
                    tracing::warn!(agent = %task.id, %error, "could not inspect worktree index; work folder not offered");
                }
                continue;
            }
            // A used folder is named apart, before the submodule split: its teardown must not run.
            let used_by = users.of(task, &path);
            if !used_by.is_empty() {
                in_use.push(UsedFolder::new(&path, used_by));
                continue;
            }
            // Only now, with every other rule held: Git removes a folder with initialized
            // submodules only with force, so it is named apart and neither it nor its branch is
            // offered. Without an answer it is not offered either.
            match devbox_git::mutate::has_submodules(&path).await {
                Ok(false) => (),
                Ok(true) => {
                    submodules.push(path.to_string_lossy().into_owned());
                    continue;
                }
                Err(error) => {
                    tracing::warn!(agent = %task.id, %error, "submodule check failed; work folder not offered");
                    continue;
                }
            }
            let path = path.to_string_lossy().into_owned();
            if release == Release::OffBase {
                off_base.extend([path.clone(), branch.clone()]);
            }
            worktrees.push(path);
            branches.push(branch);
        }
        for list in [
            &mut worktrees,
            &mut branches,
            &mut off_base,
            &mut submodules,
        ] {
            list.sort();
            list.dedup();
        }
        in_use.sort_by(|a, b| a.path.cmp(&b.path));
        in_use.dedup_by(|a, b| a.path == b.path);
        Ok(CleanupOptions {
            worktrees,
            branches,
            off_base,
            submodules,
            in_use,
        })
    }

    pub async fn cleanup(&self, p: CleanupAgents) -> Result<Done> {
        let _guard = self.actions.lock().await;
        let candidates = self
            .cleanup_candidates(CleanupCandidates {
                project_id: p.project_id.clone(),
            })
            .await?;
        // Before the membership check: a used folder is not among the offered ones.
        if let Some(used) = candidates
            .in_use
            .iter()
            .find(|used| p.worktrees.contains(&used.path))
        {
            return Err(used.refusal());
        }
        let selected_paths: HashSet<_> = p.worktrees.iter().collect();
        let selected_branches: HashSet<_> = p.branches.iter().collect();
        let tasks = self.cleanup_tasks(&p.project_id).await?;
        // A folder the list names for its submodules is still taken, with its branch when the
        // folder is selected too: its teardown runs, then it is refused with the code that says
        // how to remove it. Its branch alone is not taken.
        let held: HashSet<_> = tasks
            .iter()
            .filter(|t| {
                t.worktree_path.as_ref().is_some_and(|v| {
                    candidates.submodules.contains(v) && selected_paths.contains(v)
                })
            })
            .filter_map(|t| t.branch.as_ref())
            .collect();
        if p.worktrees
            .iter()
            .any(|v| !candidates.worktrees.contains(v) && !candidates.submodules.contains(v))
            || p.branches
                .iter()
                .any(|v| !candidates.branches.contains(v) && !held.contains(v))
        {
            return Err(AgentsError::UnsafeWorktree.into());
        }
        // Validate the entire request before removing any resource; checked-out branches require their own selected worktree.
        let selected: Vec<_> = tasks
            .into_iter()
            .filter(|t| {
                t.worktree_path
                    .as_ref()
                    .is_some_and(|v| selected_paths.contains(v))
                    || t.branch
                        .as_ref()
                        .is_some_and(|v| selected_branches.contains(v))
            })
            .collect();
        for task in &selected {
            if task
                .branch
                .as_ref()
                .is_some_and(|v| selected_branches.contains(v))
                && !task
                    .worktree_path
                    .as_ref()
                    .is_some_and(|v| selected_paths.contains(v))
            {
                self.owned_absent_branch(task).await?;
            }
        }
        // Every command-bearing worktree must pass consent before even a branch-only deletion.
        let snapshot = if selected.iter().any(|task| {
            task.worktree_path
                .as_ref()
                .is_some_and(|path| selected_paths.contains(path))
        }) {
            self.projects
                .teardown_snapshot(&p.project_id)
                .await
                .map_err(project_trust_failure)?
        } else {
            None
        };
        for task in &selected {
            if task
                .worktree_path
                .as_ref()
                .is_some_and(|v| selected_paths.contains(v))
            {
                let (project, _, _) = self.owned_worktree(task).await?;
                if snapshot.as_ref().is_some_and(|s| {
                    s.canonical_path() != project.path
                        || task.owner_project().ok() != Some(s.project_id())
                }) {
                    return Err(AgentsError::UnsafeWorktree.into());
                }
            }
        }
        if let Some(snapshot) = &snapshot {
            crate::limits::teardown_commands(&snapshot.config().agent.teardown)?;
        }
        for task in selected {
            if !task
                .worktree_path
                .as_ref()
                .is_some_and(|v| selected_paths.contains(v))
            {
                let current = self.get(&task.id).await?;
                let (project, branch, _) = self.owned_absent_branch(&current).await?;
                devbox_git::mutate::delete_branch_at(
                    Path::new(&project.path),
                    &branch,
                    current
                        .closed_head_oid
                        .as_deref()
                        .ok_or(AgentsError::UnsafeWorktree)?,
                )
                .await
                .map_err(git_failure)?;
                // The work folder is gone already; what devbox put beside it goes too.
                self.remove_agy_hooks(&current);
                self.record_cleaned(&task.id).await?;
                continue;
            }
            // Stop only the closed task's resources before removing its working directory.
            let (project, path, branch) = self.owned_worktree(&task).await?;
            self.quiesce(&task).await?;
            self.cleanup_teardown(&task, &path, &snapshot).await?;
            self.owned_worktree(&task).await?;
            let current = self.get(&task.id).await?;
            if current.state != AgentState::Closed {
                return Err(AgentsError::StateChanged {
                    head: devbox_git::run::resolve(&path, "HEAD")
                        .await
                        .map_err(git_failure)?,
                    base: devbox_git::run::resolve(&path, task.base()?)
                        .await
                        .map_err(git_failure)?,
                    unmerged: devbox_git::mutate::unmerged_count(&path, &branch, task.base()?)
                        .await
                        .map_err(git_failure)?,
                }
                .into());
            }
            if self
                .release(Path::new(&project.path), &current, &branch)
                .await?
                .is_none()
            {
                return Err(AgentsError::UnsafeWorktree.into());
            }
            if devbox_git::current_branch(&path)
                .await
                .map_err(git_failure)?
                .as_deref()
                != Some(&branch)
            {
                return Err(AgentsError::UnsafeWorktree.into());
            }
            if cleanup_in_progress(&path).await? {
                return Err(AgentsError::OperationInProgress.into());
            }
            if task.closed_head_oid.as_deref()
                != Some(
                    devbox_git::run::resolve(&path, "HEAD")
                        .await
                        .map_err(git_failure)?
                        .as_str(),
                )
            {
                return Err(AgentsError::UnsafeWorktree.into());
            }
            if let Err(error) = self.verify_cleanup_folder(&path).await {
                // The folder stays until the user removes it: the task's notice says how.
                if matches!(
                    error,
                    Fail::Domain(AgentsError::WorktreeHasSubmodules { .. })
                ) {
                    self.record_cleanup_error(&task.id, &error).await;
                }
                return Err(error);
            }
            self.require_unused_folder(&task, &path).await?;
            devbox_git::mutate::worktree_remove(Path::new(&project.path), &path, false)
                .await
                .map_err(git_failure)?;
            self.remove_agy_hooks(&task);
            if selected_branches.contains(&branch) {
                devbox_git::mutate::delete_branch_at(
                    Path::new(&project.path),
                    &branch,
                    task.closed_head_oid
                        .as_deref()
                        .ok_or(AgentsError::UnsafeWorktree)?,
                )
                .await
                .map_err(git_failure)?;
                self.record_cleaned(&task.id).await?;
            }
        }
        Ok(Done {
            rev: self.db.rev().to_string(),
        })
    }
}

pub(crate) async fn cleanup_in_progress(path: &Path) -> Result<bool> {
    for marker in [
        "MERGE_HEAD",
        "rebase-merge",
        "rebase-apply",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "sequencer",
    ] {
        let location = devbox_git::run::git(
            path,
            &["rev-parse", "--path-format=absolute", "--git-path", marker],
        )
        .await
        .map_err(git_failure)?;
        if std::fs::symlink_metadata(location.trim_end_matches('\n')).is_ok() {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    #[test]
    fn ownership_rejects_symlink_ancestors_and_noncanonical_paths() {
        let temp = tempfile::tempdir().expect("owned fixture");
        let directory = temp.path().join("owned");
        std::fs::create_dir(&directory).expect("owned fixture");
        assert!(safe_path(&directory));
        let alias = temp.path().join("alias");
        std::os::unix::fs::symlink(&directory, &alias).expect("owned fixture");
        assert!(!safe_path(&alias));
        assert!(!safe_path(&alias.join(".")));
        assert!(!safe_path(Path::new("relative")));
    }
}
