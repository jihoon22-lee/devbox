//! The project registry and workspace receipts share one writer. No external process,
//! project file or Git operation belongs in any of these transactions.
use super::{
    Workspace, WorkspaceDelete, WorkspaceDraft, WorkspaceError, WorkspaceHeader, WorkspaceIssue,
    WorkspaceMember, validation,
};
use crate::now_ms;
use rusqlite::{OptionalExtension, Transaction, params};
use serde::Serialize;

pub(super) type Write = rusqlite::Result<Result<Workspace, WorkspaceError>>;
// The list is a single bounded reply. It never selects plans or member bodies.
const MAX_WORKSPACES: usize = 1024;
const MAX_PLAN_BYTES: usize = 96 * 1024;
const MAX_MEMBER_BYTES: usize = 8 * 1024;

pub(super) fn headers(tx: &Transaction<'_>) -> rusqlite::Result<Vec<WorkspaceHeader>> {
    let mut query = tx.prepare_cached(
        "SELECT w.id,w.name,w.version,w.updated_ms,
          (SELECT count(*) FROM projects_workspace_members m WHERE m.workspace=w.id)
         FROM projects_workspaces w ORDER BY w.updated_ms DESC,w.id LIMIT ?1",
    )?;
    query
        .query_map([MAX_WORKSPACES], |row| {
            Ok(WorkspaceHeader {
                id: row.get(0)?,
                name: row.get(1)?,
                version: row.get(2)?,
                updated_ms: row.get(3)?,
                count: row.get(4)?,
            })
        })?
        .collect()
}

fn encode<T: Serialize>(value: &T) -> rusqlite::Result<String> {
    serde_json::to_string(value).map_err(|_| rusqlite::Error::InvalidQuery)
}

pub(super) fn get(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Option<Workspace>> {
    let row = tx
        .prepare_cached(
            "SELECT name,version,updated_ms,
          CASE WHEN length(CAST(plan AS BLOB))<=?2 THEN plan END
         FROM projects_workspaces WHERE id=?1",
        )?
        .query_row(params![id, MAX_PLAN_BYTES], |row| {
            let plan: String = row.get(3)?;
            Ok(Workspace {
                id: id.to_owned(),
                name: row.get(0)?,
                version: row.get(1)?,
                updated_ms: row.get(2)?,
                plan: serde_json::from_str(&plan).map_err(|_| rusqlite::Error::InvalidQuery)?,
                members: vec![],
            })
        })
        .optional()?;
    let Some(mut ws) = row else { return Ok(None) };
    let mut query = tx.prepare_cached(
        "SELECT project_id,ordinal,CASE WHEN length(CAST(body AS BLOB))<=?2 THEN body END
         FROM projects_workspace_members WHERE workspace=?1 ORDER BY ordinal LIMIT ?3",
    )?;
    let mut rows = query.query(params![id, MAX_MEMBER_BYTES, validation::MAX_MEMBERS + 1])?;
    while let Some(row) = rows.next()? {
        let body: String = row.get(2)?;
        let member: WorkspaceMember =
            serde_json::from_str(&body).map_err(|_| rusqlite::Error::InvalidQuery)?;
        if member.project_id != row.get::<_, String>(0)?
            || row.get::<_, usize>(1)? != ws.members.len()
        {
            return Err(rusqlite::Error::InvalidQuery);
        }
        ws.members.push(member);
    }
    if !(1..=validation::MAX_MEMBERS).contains(&ws.members.len()) || ws.version == 0 {
        return Err(rusqlite::Error::InvalidQuery);
    }
    Ok(Some(ws))
}

fn registered(tx: &Transaction<'_>, project: &str) -> rusqlite::Result<bool> {
    tx.prepare_cached("SELECT EXISTS(SELECT 1 FROM projects_projects WHERE id=?1)")?
        .query_row([project], |row| row.get(0))
}

fn store(tx: &Transaction<'_>, mut ws: Workspace) -> Write {
    let Some(version) = ws.version.checked_add(1) else {
        return Ok(Err(WorkspaceError::Limit));
    };
    ws.version = version;
    ws.updated_ms = now_ms();
    tx.execute(
        "INSERT INTO projects_workspaces(id,version,name,updated_ms,plan) VALUES(?1,?2,?3,?4,?5)
         ON CONFLICT(id) DO UPDATE SET version=excluded.version,name=excluded.name,
         updated_ms=excluded.updated_ms,plan=excluded.plan",
        params![ws.id, ws.version, ws.name, ws.updated_ms, encode(&ws.plan)?],
    )?;
    tx.execute(
        "DELETE FROM projects_workspace_members WHERE workspace=?1",
        [&ws.id],
    )?;
    let mut insert=tx.prepare_cached(
        "INSERT INTO projects_workspace_members(workspace,project_id,ordinal,body) VALUES(?1,?2,?3,?4)"
    )?;
    for (ordinal, member) in ws.members.iter().enumerate() {
        insert.execute(params![ws.id, member.project_id, ordinal, encode(member)?])?;
    }
    Ok(Ok(ws))
}

pub(super) fn save(tx: &Transaction<'_>, draft: WorkspaceDraft) -> Write {
    let prior = get(tx, &draft.id)?;
    match &prior {
        Some(current) if current.version != draft.expect => {
            return Ok(Err(WorkspaceError::Changed));
        }
        None if draft.expect != 0 => return Ok(Err(WorkspaceError::NotFound)),
        None => {
            let count: usize =
                tx.query_row("SELECT count(*) FROM projects_workspaces", [], |row| {
                    row.get(0)
                })?;
            if count >= MAX_WORKSPACES {
                return Ok(Err(WorkspaceError::Limit));
            }
        }
        _ => {}
    }
    let mut members = Vec::with_capacity(draft.members.len());
    for assignment in draft.members {
        let previous = prior.as_ref().and_then(|current| {
            current
                .members
                .iter()
                .find(|member| member.project_id == assignment.project_id)
        });
        // Labels and the shared plan can change without renewing a disconnected target.
        // A new assignment or any change to the binding still needs a registered project.
        let retained = previous.is_some_and(|old| {
            old.profile == assignment.profile
                && old.mode == assignment.mode
                && old.base_branch == assignment.base_branch
                && old.task == assignment.task
        });
        if !retained && !registered(tx, &assignment.project_id)? {
            return Ok(Err(WorkspaceError::UnsafeMember));
        }
        match validation::merge(assignment, previous) {
            Ok(member) => members.push(member),
            Err(error) => return Ok(Err(error)),
        }
    }
    store(
        tx,
        Workspace {
            id: draft.id,
            name: draft.name,
            version: draft.expect,
            updated_ms: 0,
            plan: draft.plan,
            members,
        },
    )
}

pub(super) fn remove(tx: &Transaction<'_>, input: WorkspaceDelete) -> Write {
    let Some(mut old) = get(tx, &input.id)? else {
        return Ok(Err(WorkspaceError::NotFound));
    };
    if old.version != input.expect {
        return Ok(Err(WorkspaceError::Changed));
    }
    // Only the membership rows cascade. No project, task, folder, branch or approval is removed.
    tx.execute("DELETE FROM projects_workspaces WHERE id=?1", [&input.id])?;
    old.version = old.version.saturating_add(1);
    Ok(Ok(old))
}

pub(super) fn claim(
    tx: &Transaction<'_>,
    id: &str,
    version: u32,
    claims: Vec<(String, String)>,
) -> Write {
    let Some(mut ws) = get(tx, id)? else {
        return Ok(Err(WorkspaceError::NotFound));
    };
    if ws.version != version {
        return Ok(Err(WorkspaceError::Changed));
    }
    if version.checked_add(1 + claims.len() as u32).is_none() {
        return Ok(Err(WorkspaceError::Limit));
    }
    for (project, request) in claims {
        if !registered(tx, &project)? {
            return Ok(Err(WorkspaceError::UnsafeMember));
        }
        if ws
            .members
            .iter()
            .any(|m| m.request.as_ref() == Some(&request))
        {
            return Ok(Err(WorkspaceError::Changed));
        }
        let Some(member) = ws.members.iter_mut().find(|m| m.project_id == project) else {
            return Ok(Err(WorkspaceError::UnsafeMember));
        };
        if member.task.is_some() || validation::pending(member) {
            return Ok(Err(WorkspaceError::NotReady));
        }
        member.request = Some(request);
        member.issue = Some(WorkspaceIssue::Unconfirmed);
    }
    // All pending receipts are committed together, before the first external action.
    store(tx, ws)
}

pub(super) fn record(
    tx: &Transaction<'_>,
    id: &str,
    project: &str,
    request: &str,
    task: Option<String>,
    issue: Option<WorkspaceIssue>,
) -> Write {
    let Some(mut ws) = get(tx, id)? else {
        return Ok(Err(WorkspaceError::NotFound));
    };
    let Some(member) = ws.members.iter_mut().find(|m| m.project_id == project) else {
        return Ok(Err(WorkspaceError::Changed));
    };
    // A result is tied to its receipt, not to the version before earlier members finished.
    // Preserve it even if the project was disconnected while the start was in flight.
    if member.request.as_deref() != Some(request)
        || member.issue != Some(WorkspaceIssue::Unconfirmed)
        || member.task.is_some()
    {
        return Ok(Err(WorkspaceError::Changed));
    }
    member.task = task;
    member.issue = issue;
    store(tx, ws)
}
