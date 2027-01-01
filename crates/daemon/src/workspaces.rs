//! Project membership belongs to the projects store. A workspace is not an execution authority:
//! each worktree still goes through the approved, bound, idempotent project start.
mod preview;
#[cfg(test)]
mod tests;

use super::state::Services;
use devbox_agents::{AgentMode, AgentTask, AgentsError, StartAgentTask, StartBinding, StartTarget};
use devbox_projects::workspaces::*;
use devbox_protocol::{Done, Fail, Router};
use std::collections::HashSet;

type R<T> = Result<T, Fail<WorkspaceError>>;

pub(super) fn register(r: Router<Services>) -> Router<Services> {
    r.register::<WorkspacesList, _, _>(|s, _, _| async move { s.projects.workspaces().await })
        .register::<WorkspacesSave, _, _>(|s, _, p| async move { save(&s, p).await })
        .register::<WorkspacesStatus, _, _>(|s, _, p| async move { status(&s, &p.id).await })
        .register::<WorkspacesPrepare, _, _>(|s, _, p| async move { run(&s, p, &mut Tasks).await })
        .register::<WorkspacesRemove, _, _>(|s, _, p| async move { remove(&s, p).await })
}

fn mode(value: WorkspaceMode) -> AgentMode {
    match value {
        WorkspaceMode::Chat => AgentMode::Chat,
        WorkspaceMode::Cli => AgentMode::Cli,
    }
}

fn matches_task(
    task: &AgentTask,
    project: &str,
    branch: &str,
    profile: &str,
    selected: WorkspaceMode,
) -> bool {
    task.owner_project().is_ok_and(|id| id == project)
        && task.base().is_ok_and(|b| b == branch)
        && task.profile == profile
        && task.mode == mode(selected)
}

async fn save(s: &Services, draft: WorkspaceDraft) -> R<Workspace> {
    let _lock = s.projects.workspace_lock()?;
    if draft.members.len() > 12 {
        return Err(WorkspaceError::Limit.into());
    }
    let old = if draft.expect > 0 {
        Some(s.projects.workspace(&draft.id).await?.0)
    } else {
        None
    };
    if old.as_ref().is_some_and(|row| row.version != draft.expect) {
        return Err(WorkspaceError::Changed.into());
    }
    let profiles = s.agents.profiles();
    for member in &draft.members {
        if let Some(before) = old.as_ref().and_then(|ws| {
            ws.members
                .iter()
                .find(|m| m.project_id == member.project_id)
        }) && before.task != member.task
        {
            if let Some(id) = before.task.as_deref() {
                if s.agents
                    .get(id)
                    .await
                    .is_ok_and(|t| t.state == devbox_agents::state::AgentState::Preparing)
                {
                    return Err(WorkspaceError::NotReady.into());
                }
            } else if let Some(request) = &before.request
                && before.issue == Some(WorkspaceIssue::Unconfirmed)
            {
                let hit = s
                    .agents
                    .started(launch(before, request.clone()))
                    .await
                    .map_err(|_| WorkspaceError::NotReady)?;
                if hit.is_some_and(|found| !found.same || Some(found.id) != member.task) {
                    return Err(WorkspaceError::NotReady.into());
                }
            }
        }
        // Renaming a group cannot force the user to discard a disconnected project or an old task.
        if old.as_ref().is_some_and(|ws| {
            ws.members.iter().any(|before| {
                before.project_id == member.project_id
                    && before.base_branch == member.base_branch
                    && before.profile == member.profile
                    && before.task == member.task
                    && before.mode == member.mode
            })
        }) {
            continue;
        }
        if !profiles.items.iter().any(|p| p.id == member.profile) {
            return Err(WorkspaceError::UnsafeMember.into());
        }
        if let Some(task_id) = member.task.as_ref() {
            let task = s
                .agents
                .get(task_id)
                .await
                .map_err(|_| WorkspaceError::UnsafeMember)?;
            if !s.agents.workspace_folder_matches(&task).await
                || !matches_task(
                    &task,
                    &member.project_id,
                    &member.base_branch,
                    &member.profile,
                    member.mode,
                )
            {
                return Err(WorkspaceError::UnsafeMember.into());
            }
        }
    }
    s.projects.workspace_save(draft).await
}

async fn remove(s: &Services, d: WorkspaceDelete) -> R<Done> {
    let _lock = s.projects.workspace_lock()?;
    s.projects.workspace_remove(d).await
}

async fn status(s: &Services, id: &str) -> R<WorkspaceStatus> {
    Ok(preview::inspect(s, id).await?.0)
}

/// Only stable member fields enter the request. Editing a title or role cannot alter recovery.
fn launch(m: &WorkspaceMember, request_id: String) -> StartAgentTask {
    StartAgentTask {
        request_id,
        target: StartTarget::Worktree {
            project_id: m.project_id.clone(),
            base_branch: Some(m.base_branch.clone()),
            branch: None,
        },
        title: Some(format!(
            "공동 작업 · {}",
            m.profile.chars().take(80).collect::<String>()
        )),
        profile: m.profile.clone(),
        prompt: String::new(),
        mode: mode(m.mode),
        settings: None,
        delegation: None,
        handover: false,
        confirm_folder_settings: false,
        trust: None,
    }
}

enum Outcome {
    Started(String),
    Refused(WorkspaceIssue),
    Unconfirmed,
}
trait Starter {
    async fn start(
        &mut self,
        s: &Services,
        id: &str,
        request: StartAgentTask,
        expected: StartBinding,
    ) -> Outcome;
}
struct Tasks;
impl Starter for Tasks {
    async fn start(
        &mut self,
        s: &Services,
        _id: &str,
        p: StartAgentTask,
        expected: StartBinding,
    ) -> Outcome {
        let error = match s.agents.start_bound(p.clone(), expected).await {
            Ok(task) => return Outcome::Started(task.id),
            Err(error) => error,
        };
        // Even a late failure can have a committed reservation. A missing answer is never
        // interpreted as a request to start another task.
        match s.agents.started(p).await {
            Ok(Some(receipt)) if receipt.same => Outcome::Started(receipt.id),
            Ok(None) => match error {
                Fail::Domain(_) => Outcome::Refused(WorkspaceIssue::Rejected),
                _ => Outcome::Unconfirmed,
            },
            _ => Outcome::Unconfirmed,
        }
    }
}

async fn run(s: &Services, p: WorkspaceAction, starter: &mut impl Starter) -> R<WorkspaceStatus> {
    let _lock = s.projects.workspace_lock()?;
    if !(1..=4).contains(&p.projects.len())
        || p.expect.len() != 64
        || p.projects.iter().collect::<HashSet<_>>().len() != p.projects.len()
    {
        return Err(WorkspaceError::InvalidInput.into());
    }
    let (previewed, mut targets) = preview::inspect(s, &p.id).await?;
    if p.expect != previewed.expect {
        return Err(WorkspaceError::Changed.into());
    }
    let mut selected = Vec::new();
    for id in p.projects {
        let (member, bound) = targets.remove(&id).ok_or(WorkspaceError::NotReady)?;
        selected.push((member, bound, uuid::Uuid::new_v4().to_string()));
    }
    let claims = selected
        .iter()
        .map(|(m, _, request)| (m.project_id.clone(), request.clone()))
        .collect();
    s.projects
        .workspace_claim(&p.id, previewed.workspace.version, claims)
        .await?;
    for (member, bound, request) in selected {
        let input = launch(&member, request.clone());
        let (task, issue) = match starter.start(s, &p.id, input, bound).await {
            Outcome::Started(id) => (Some(id), None),
            Outcome::Refused(issue) => (None, Some(issue)),
            Outcome::Unconfirmed => continue,
        };
        s.projects
            .workspace_record(&p.id, &member.project_id, &request, task, issue)
            .await?;
    }
    status(s, &p.id).await
}
