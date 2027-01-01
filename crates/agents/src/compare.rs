//! On-demand comparisons across selected tasks. Path names and object identities are
//! evidence for a review, never permission to read a file outside its owner.
mod evidence;
mod model;
mod overlap;
#[cfg(test)]
mod tests;

use crate::{
    AgentChanges, AgentTask, AgentsError, AgentsService, TaskLocation, limits, service::Result,
    state::AgentState,
};
use devbox_git::compare::{self as git, Basis, Issue, Snapshot};
use evidence::Reports;
pub use model::*;
use overlap::overlap;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    time::Duration,
};

const MAX_TASK_BYTES: usize = 96 * 1024;

fn identifier(value: &str) -> bool {
    value
        .as_bytes()
        .first()
        .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
        && value.len() <= limits::IDENTITY_BYTES
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

impl From<Issue> for CompareReason {
    fn from(value: Issue) -> Self {
        match value {
            Issue::Changed => Self::Changed,
            Issue::Unavailable => Self::Unavailable,
            Issue::TooLarge => Self::TooLarge,
            Issue::Unsupported => Self::Unsupported,
            Issue::MissingBase => Self::MissingBase,
            Issue::Binary => Self::Binary,
        }
    }
}

fn unavailable(id: &str, archived: bool, reason: CompareReason) -> TaskComparison {
    TaskComparison {
        id: id.into(),
        archived,
        reason: Some(reason),
        ..TaskComparison::default()
    }
}

fn fingerprint(task: &AgentTask, state: &Snapshot) -> String {
    let mut key = Sha256::new();
    for part in [
        task.id.as_str(),
        task.project_id.as_deref().unwrap_or(""),
        &task.workdir,
        task.base_branch.as_deref().unwrap_or(""),
        &state.expect,
    ] {
        key.update(part.as_bytes());
        key.update([0]);
    }
    format!("{:x}", key.finalize())
}

fn compared(task: &AgentTask, state: Snapshot, prefix: &str, reports: &Reports) -> TaskComparison {
    let expect = fingerprint(task, &state);
    let files = state
        .files
        .into_iter()
        .map(|(path, file)| {
            let additions = file
                .issue
                .is_none()
                .then(|| file.edits.iter().map(|e| e.new_count).sum());
            let deletions = file
                .issue
                .is_none()
                .then(|| file.edits.iter().map(|e| e.old_count).sum());
            let name = path.strip_prefix(prefix).unwrap_or("");
            let old = file
                .old_path
                .as_deref()
                .map(|p| p.strip_prefix(prefix).unwrap_or(""));
            let ranges = file
                .edits
                .iter()
                .map(|edit| reports.range(name, old, file.status, edit))
                .collect();
            ComparedFile {
                in_workdir: !name.is_empty() && old.is_none_or(|p| !p.is_empty()),
                path,
                old_path: file.old_path,
                status: file.status,
                revision: file.revision,
                staged: file.staged,
                unstaged: file.unstaged,
                untracked: file.untracked,
                conflicted: file.conflicted,
                additions,
                deletions,
                ranges,
                reason: file.issue.map(Into::into),
            }
        })
        .collect();
    TaskComparison {
        id: task.id.clone(),
        archived: task.state == AgentState::Closed,
        repository: Some(state.repository),
        worktree: state.worktree,
        base_oid: Some(state.base),
        head_oid: Some(state.head),
        expect: Some(expect),
        dirty: state.dirty,
        files,
        reason: None,
    }
}

fn oid(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn frozen(id: &str, record: AgentChanges, reason: CompareReason) -> TaskComparison {
    let mut item = unavailable(id, true, reason);
    item.head_oid = Some(record.head_oid);
    // The saved base is a branch tip. Without its commit graph we cannot recover a
    // merge base from it. Retain the frozen names and counts but do not compare lines.
    item.files = record
        .files
        .into_iter()
        .map(|file| ComparedFile {
            in_workdir: false,
            path: file.path,
            old_path: file.old_path,
            status: file.status,
            revision: None,
            staged: false,
            unstaged: false,
            untracked: false,
            conflicted: false,
            additions: Some(file.added),
            deletions: Some(file.removed),
            ranges: vec![],
            reason: Some(reason),
        })
        .collect();
    item.files.sort_by(|a, b| a.path.cmp(&b.path));
    item
}

impl AgentsService {
    async fn archived_comparison(&self, task: &AgentTask) -> TaskComparison {
        let id = &task.id;
        let Ok(review) = self.closed_review(id).await else {
            return unavailable(id, true, CompareReason::Unavailable);
        };
        let saved = review.changes;
        if saved.files.len() > 128 {
            return unavailable(id, true, CompareReason::TooLarge);
        }
        if !oid(&saved.head_oid)
            || !oid(&saved.base_oid)
            || !saved.prefix.is_empty() && !git::plain(&saved.prefix)
            || saved.files.iter().any(|f| {
                !git::plain(&f.path) || f.old_path.as_deref().is_some_and(|old| !git::plain(old))
            })
        {
            return unavailable(id, true, CompareReason::Unsupported);
        }
        let Ok(owner) = task.owner_project() else {
            return frozen(id, saved, CompareReason::Unavailable);
        };
        let Ok(Some(project)) = self.projects.get(owner).await else {
            return frozen(id, saved, CompareReason::Unavailable);
        };
        let basis = Basis::Closed {
            base: &saved.base_oid,
            head: &saved.head_oid,
        };
        let state = match git::inspect(Path::new(&project.path), basis, None).await {
            Ok(state) => state,
            Err(issue) => return frozen(id, saved, issue.into()),
        };
        // Neither a checkout's latest branch nor its current rename settings can replace
        // the review that the user actually closed.
        if state.files.len() != saved.files.len()
            || saved.files.iter().any(|file| {
                state.files.get(&file.path).is_none_or(|current| {
                    current.status != file.status
                        || current.old_path != file.old_path
                        || current.issue.is_none()
                            && (current.edits.iter().map(|e| e.new_count).sum::<u32>()
                                != file.added
                                || current.edits.iter().map(|e| e.old_count).sum::<u32>()
                                    != file.removed)
                })
            })
        {
            return frozen(id, saved, CompareReason::Changed);
        }
        let prefix = if saved.prefix.is_empty() {
            String::new()
        } else {
            format!("{}/", saved.prefix)
        };
        let reports = evidence::reports(self, id, &task.workdir).await;
        compared(task, state, &prefix, &reports)
    }

    async fn comparison_directory(
        &self,
        task: &AgentTask,
    ) -> std::result::Result<PathBuf, CompareReason> {
        if task.state == AgentState::Closed
            || task.owner_project().is_err()
            || (task.location == TaskLocation::Worktree) != task.worktree_path.is_some()
        {
            return Err(CompareReason::Unavailable);
        }
        let dir = self
            .query_directory(task)
            .await
            .map_err(|_| CompareReason::Unavailable)?;
        if dir != Path::new(&task.workdir) {
            return Err(CompareReason::Changed);
        }
        Ok(dir)
    }

    async fn confirm_directory(
        &self,
        task: &AgentTask,
        dir: &Path,
    ) -> std::result::Result<(), CompareReason> {
        let current = self
            .get(&task.id)
            .await
            .map_err(|_| CompareReason::Changed)?;
        if current.state == AgentState::Closed
            || current.id != task.id
            || current.created_ms != task.created_ms
            || current.location != task.location
            || current.project_id != task.project_id
            || current.worktree_path != task.worktree_path
            || current.workdir != task.workdir
            || current.base_branch != task.base_branch
            || current.branch != task.branch
            || self
                .query_directory(&current)
                .await
                .map_err(|_| CompareReason::Changed)?
                != dir
        {
            return Err(CompareReason::Changed);
        }
        Ok(())
    }

    async fn current_review(
        &self,
        task: &AgentTask,
        selected: Option<&str>,
    ) -> std::result::Result<(PathBuf, Snapshot), CompareReason> {
        let base = task.base().map_err(|_| CompareReason::MissingBase)?;
        let dir = self.comparison_directory(task).await?;
        let state = git::inspect(&dir, Basis::Live(base), selected).await?;
        self.confirm_directory(task, &dir).await?;
        Ok((dir, state))
    }

    // Losing the branch does not separate tasks that still write to one checkout.
    // A physical worktree identity alone proves neither its Git common dir nor a base.
    async fn without_base(&self, task: &AgentTask) -> TaskComparison {
        use devbox_git::verification::root_identity;
        let dir = match self.comparison_directory(task).await {
            Ok(dir) => dir,
            Err(reason) => return unavailable(&task.id, false, reason),
        };
        let mut item = unavailable(&task.id, false, CompareReason::MissingBase);
        if let Some(identity) = root_identity(&dir).await {
            if self.confirm_directory(task, &dir).await.is_err()
                || root_identity(&dir).await.as_ref() != Some(&identity)
            {
                return unavailable(&task.id, false, CompareReason::Changed);
            }
            item.worktree = Some(identity);
        }
        item
    }

    async fn compare_one(&self, task: &AgentTask) -> TaskComparison {
        if task.state == AgentState::Closed {
            return self.archived_comparison(task).await;
        }
        let state = match self.current_review(task, None).await {
            Ok((_, state)) => state,
            Err(CompareReason::MissingBase) => return self.without_base(task).await,
            Err(reason) => return unavailable(&task.id, false, reason),
        };
        let prefix = state.prefix.clone();
        let reports = evidence::reports(self, &task.id, &task.workdir).await;
        compared(task, state, &prefix, &reports)
    }

    pub async fn compare(&self, params: CompareTasks) -> Result<Comparison> {
        let mut seen = BTreeSet::new();
        if !(1..=4).contains(&params.ids.len())
            || params
                .ids
                .iter()
                .any(|id| !identifier(id) || !seen.insert(id))
        {
            return Err(AgentsError::InvalidInput.into());
        }
        let mut items = vec![];
        for id in params.ids {
            let Ok(task) = self.get(&id).await else {
                items.push(unavailable(&id, false, CompareReason::Unavailable));
                continue;
            };
            let archived = task.state == AgentState::Closed;
            let item = tokio::time::timeout(Duration::from_secs(10), self.compare_one(&task))
                .await
                .unwrap_or_else(|_| unavailable(&id, archived, CompareReason::Unavailable));
            if limits::serialized(&item, MAX_TASK_BYTES).is_err() {
                items.push(unavailable(&id, archived, CompareReason::TooLarge));
            } else {
                items.push(item);
            }
        }
        let mut overlaps = vec![];
        for (i, left) in items.iter().enumerate() {
            for right in &items[i + 1..] {
                overlaps.push(overlap(left, right));
            }
        }
        let response = Comparison { items, overlaps };
        limits::serialized(&response, limits::PAGE_BYTES)?;
        Ok(response)
    }

    /// Re-resolve everything from the task and require this exact review. No paths from
    /// the app become Git object expressions or unconstrained filesystem reads.
    pub async fn comparison_file(
        &self,
        id: &str,
        path: &str,
        expect: &str,
    ) -> Result<ComparisonFile> {
        if !identifier(id) || !git::plain(path) || expect.len() != 64 || !oid(expect) {
            return Err(AgentsError::InvalidInput.into());
        }
        let task = self.get(id).await?;
        let (workdir, state) = tokio::time::timeout(
            Duration::from_secs(10),
            self.current_review(&task, Some(path)),
        )
        .await
        .map_err(|_| AgentsError::ReviewUnavailable)?
        .map_err(|issue| match issue {
            CompareReason::Changed => AgentsError::ListChanged,
            CompareReason::TooLarge => AgentsError::InputTooLarge {
                limit_bytes: git::MAX_SOURCE as u32,
            },
            _ => AgentsError::ReviewUnavailable,
        })?;
        if fingerprint(&task, &state) != expect {
            return Err(AgentsError::ListChanged.into());
        }
        let file = state
            .files
            .get(path)
            .ok_or(AgentsError::ReviewUnavailable)?;
        let contents = state.selected.ok_or(AgentsError::ReviewUnavailable)?;
        Ok(ComparisonFile {
            root: contents.root,
            workdir,
            project_id: task.owner_project()?.to_owned(),
            current: contents.current,
            before: contents.before,
            base_identity: state.base,
            path: path.into(),
            from_path: file.old_path.clone(),
        })
    }
}
