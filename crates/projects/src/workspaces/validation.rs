use super::{WorkspaceAssignment, WorkspaceDraft, WorkspaceError, WorkspaceIssue, WorkspaceMember};
use std::collections::HashSet;
use uuid::Uuid;

pub(super) const MAX_MEMBERS: usize = 12;
const MAX_STEPS: usize = 32;
const MAX_CLAIMS: usize = 4;

pub(super) fn uuid(value: &str) -> Result<(), WorkspaceError> {
    if !matches!(value.len(), 32 | 36) || Uuid::parse_str(value).is_err() {
        return Err(WorkspaceError::InvalidInput);
    }
    Ok(())
}

fn text(value: &str, limit: usize, multiline: bool) -> Result<(), WorkspaceError> {
    if value.len() > limit {
        return Err(WorkspaceError::Limit);
    }
    if value.trim().is_empty()
        || value
            .chars()
            .any(|c| c.is_control() && !(multiline && matches!(c, '\n' | '\r' | '\t')))
    {
        return Err(WorkspaceError::InvalidInput);
    }
    Ok(())
}

pub(super) fn project(value: &str) -> Result<(), WorkspaceError> {
    text(value, 256, false)
}

pub(super) fn task(value: &str) -> Result<(), WorkspaceError> {
    text(value, 128, false)?;
    if !value
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(WorkspaceError::InvalidInput);
    }
    Ok(())
}

pub(super) fn draft(input: &WorkspaceDraft) -> Result<(), WorkspaceError> {
    uuid(&input.id)?;
    text(&input.name, 128, false)?;
    if input.members.is_empty() {
        return Err(WorkspaceError::InvalidInput);
    }
    if input.members.len() > MAX_MEMBERS || input.plan.len() > MAX_STEPS {
        return Err(WorkspaceError::Limit);
    }
    for step in &input.plan {
        text(&step.text, 1024, true)?;
    }
    let mut projects = HashSet::new();
    for member in &input.members {
        project(&member.project_id)?;
        text(&member.role, 128, false)?;
        text(&member.base_branch, 256, false)?;
        text(&member.profile, 256, false)?;
        if let Some(id) = &member.task {
            task(id)?;
        }
        if !projects.insert(&member.project_id) {
            return Err(WorkspaceError::InvalidInput);
        }
    }
    Ok(())
}

pub(super) fn claims(input: &[(String, String)]) -> Result<(), WorkspaceError> {
    if input.is_empty() {
        return Err(WorkspaceError::InvalidInput);
    }
    if input.len() > MAX_CLAIMS {
        return Err(WorkspaceError::Limit);
    }
    let mut projects = HashSet::new();
    let mut receipts = HashSet::new();
    for (id, request) in input {
        project(id)?;
        uuid(request)?;
        if !projects.insert(id)
            || !receipts.insert(Uuid::parse_str(request).map_err(|_| WorkspaceError::InvalidInput)?)
        {
            return Err(WorkspaceError::InvalidInput);
        }
    }
    Ok(())
}

pub(super) fn pending(member: &WorkspaceMember) -> bool {
    matches!(
        member.issue,
        Some(WorkspaceIssue::Unconfirmed | WorkspaceIssue::Readying)
    )
}

/// Only a title/role edit can retain an outstanding start without changing its meaning.
/// A task association is validated by the daemon and never inherits an old receipt.
pub(super) fn merge(
    next: WorkspaceAssignment,
    prior: Option<&WorkspaceMember>,
) -> Result<WorkspaceMember, WorkspaceError> {
    let mut member = WorkspaceMember {
        project_id: next.project_id,
        role: next.role,
        base_branch: next.base_branch,
        profile: next.profile,
        mode: next.mode,
        task: next.task,
        request: None,
        issue: None,
    };
    let Some(old) = prior else { return Ok(member) };
    let same_target = old.base_branch == member.base_branch
        && old.profile == member.profile
        && old.mode == member.mode;
    if !same_target && old.task.is_none() && pending(old) {
        return Err(WorkspaceError::NotReady);
    }
    if old.task == member.task {
        if same_target {
            member.request.clone_from(&old.request);
            member.issue = old.issue;
        } else if old.task.is_some() {
            return Err(WorkspaceError::UnsafeMember);
        }
    }
    Ok(member)
}
