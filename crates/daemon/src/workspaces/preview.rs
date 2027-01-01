use super::*;
use devbox_agents::state::AgentState;
use devbox_protocol::Internal;
use sha2::{Digest, Sha256};
use std::collections::HashMap;

pub(super) type Targets = HashMap<String, (WorkspaceMember, StartBinding)>;

fn unavailable(reason: Fail<AgentsError>) -> WorkspaceIssue {
    use AgentsError::*;
    match reason {
        Fail::Domain(ProjectTrustRequired { .. } | FolderTrust { .. }) => WorkspaceIssue::Untrusted,
        Fail::Domain(ProjectNotFound { .. }) => WorkspaceIssue::Missing,
        Fail::Domain(ProfileNotFound { .. } | InvalidInput | ToolMissing { .. }) => {
            WorkspaceIssue::Profile
        }
        Fail::Domain(NoBaseBranch | BranchExists { .. }) => WorkspaceIssue::Base,
        Fail::Domain(UnsafeWorktree) => WorkspaceIssue::Moved,
        _ => WorkspaceIssue::Disabled,
    }
}

fn label(state: AgentState) -> String {
    match state {
        AgentState::Preparing => "preparing",
        AgentState::Running => "running",
        AgentState::Waiting => "waiting",
        AgentState::Idle => "idle",
        AgentState::Failed => "failed",
        AgentState::Review => "review",
        AgentState::Closed => "closed",
    }
    .into()
}

/// A receipt may have been created by the task reservation while the workspace
/// record was still pending. Recover it by exact request, without resubmission.
async fn inspect_task(s: &Services, m: &WorkspaceMember, row: &mut WorkspaceCheck) {
    if row.task.is_none()
        && row.issue == Some(WorkspaceIssue::Unconfirmed)
        && let Some(key) = &m.request
        && let Ok(Some(receipt)) = s.agents.started(launch(m, key.clone())).await
        && receipt.same
    {
        row.task = Some(receipt.id);
        row.issue = None;
    }
    if let Some(id) = row.task.as_ref() {
        match s.agents.get(id).await {
            Ok(task) if matches_task(&task, &m.project_id, &m.base_branch, &m.profile, m.mode) => {
                if !s.agents.workspace_folder_matches(&task).await {
                    row.issue = Some(WorkspaceIssue::Moved);
                    return;
                }
                row.workdir = Some(task.workdir);
                row.branch = task.branch;
                row.state = Some(label(task.state));
                row.issue = match task.state {
                    AgentState::Failed => Some(WorkspaceIssue::Failed),
                    AgentState::Preparing => Some(WorkspaceIssue::Readying),
                    _ => None,
                };
            }
            _ => row.issue = Some(WorkspaceIssue::Mismatch),
        }
    }
}

async fn check(s: &Services, m: &WorkspaceMember) -> (WorkspaceCheck, Option<StartBinding>) {
    let mut row = WorkspaceCheck {
        project_id: m.project_id.clone(),
        name: None,
        path: None,
        base_oid: None,
        config_digest: None,
        command: None,
        setup_count: 0,
        copy_count: 0,
        task: m.task.clone(),
        workdir: None,
        branch: None,
        state: None,
        issue: m.issue,
    };
    let Ok(Some(project)) = s.projects.get(&m.project_id).await else {
        row.issue = Some(WorkspaceIssue::Missing);
        return (row, None);
    };
    row.name = Some(project.name);
    row.path = Some(project.path);
    inspect_task(s, m, &mut row).await;
    let request = launch(m, "preview".into());
    let bound = match s.agents.bind_start(&request).await {
        Ok(bound) if row.path.as_deref() == Some(bound.path()) => bound,
        result => {
            if !matches!(
                row.issue,
                Some(WorkspaceIssue::Unconfirmed | WorkspaceIssue::Mismatch)
            ) {
                row.issue = Some(result.err().map_or(WorkspaceIssue::Moved, unavailable));
            }
            return (row, None);
        }
    };
    row.command = Some(bound.program().into());
    row.base_oid = Some(bound.base().into());
    row.config_digest = Some(bound.config_digest().into());
    row.setup_count = bound.setup_count();
    row.copy_count = bound.copy_count();
    (row, Some(bound))
}

pub(super) async fn inspect(s: &Services, id: &str) -> R<(WorkspaceStatus, Targets)> {
    let (workspace, rev) = s.projects.workspace(id).await?;
    let mut targets = Targets::new();
    let mut keys = Vec::new();
    let mut members = Vec::new();
    // Read every registered member before making even the first reservation. Do not
    // hash the global revision: an unrelated terminal event cannot change consent.
    for member in &workspace.members {
        let (view, bound) = check(s, member).await;
        let key = bound
            .as_ref()
            .map(StartBinding::marker)
            .transpose()
            .map_err(|_| WorkspaceError::Changed)?;
        keys.push(key);
        if view.task.is_none()
            && matches!(
                view.issue,
                None | Some(WorkspaceIssue::Rejected | WorkspaceIssue::Failed)
            )
            && let Some(bound) = bound
        {
            targets.insert(member.project_id.clone(), (member.clone(), bound));
        }
        members.push(view);
    }
    let bytes = serde_json::to_vec(&(&s.daemon_id, &workspace, &members, keys))
        .internal("identify workspace preview")?;
    let expect = format!("{:x}", Sha256::digest(bytes));
    Ok((
        WorkspaceStatus {
            workspace,
            members,
            expect,
            rev,
        },
        targets,
    ))
}
