//! `agents.start`: the app's start. The app names each request and keeps the name with its draft,
//! so pressing start again after a lost answer, a reload or a daemon restart answers the task the
//! request already made.
use crate::{
    create::{base_branch, new_id},
    model::*,
    reserve::{NewBranch, NewTask},
    service::{AgentsService, Result},
    store,
};
use devbox_protocol::{Fail, Internal};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{path::Path, sync::Arc};
use ts_rs::TS;

/// Where the new task works.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum StartTarget {
    /// The project's own folder.
    Project { project_id: String },
    /// A new work folder and branch of the project.
    Worktree {
        project_id: String,
        base_branch: Option<String>,
        branch: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartAgentTask {
    /// Chosen by the app: 1 to 128 bytes of letters, digits, `-` and `_`.
    pub request_id: String,
    pub target: StartTarget,
    /// Left out or blank, the daemon names the task from the instruction.
    pub title: Option<String>,
    pub profile: String,
    pub prompt: String,
}

/// What makes two requests the same one: everything but the ID, as received.
fn content_hash(p: &StartAgentTask) -> Result<String> {
    let content = serde_json::to_vec(&(&p.target, &p.title, &p.profile, &p.prompt))
        .internal("encode start request")?;
    Ok(format!("{:x}", Sha256::digest(content)))
}

impl AgentsService {
    pub async fn start(self: &Arc<Self>, p: StartAgentTask) -> Result<AgentTask> {
        crate::limits::identity(&p.request_id)?;
        let hash = content_hash(&p)?;
        // Before every other check: the trust, profile or project the first start had may be gone.
        if let Some(task) = self.requested(&p.request_id, &hash).await? {
            return Ok(task);
        }
        crate::limits::input(&p.prompt)?;
        let given_title = match p.title.as_deref().filter(|title| !title.trim().is_empty()) {
            Some(title) => Some(crate::plan::checked_title(title)?.to_owned()),
            None => None,
        };
        let (project_id, worktree, base, branch) = match p.target {
            StartTarget::Project { project_id } => (project_id, false, None, None),
            StartTarget::Worktree {
                project_id,
                base_branch,
                branch,
            } => (project_id, true, base_branch, branch),
        };
        let given = match branch.as_deref() {
            Some(name) => Some(crate::plan::explicit_slug(name)?.to_owned()),
            None => None,
        };
        let snapshot = self
            .projects
            .setup_snapshot(&project_id)
            .await
            .map_err(project_trust_failure)?;
        let profile = crate::profile::resolve(&self.profiles, &p.profile);
        let tool = match &profile {
            Some(profile) => self.resolve_tool(profile).await,
            None => Ok(None),
        };
        let _reservation = self.reservations.lock().await;
        // Again: the same request may have made its task while this one was on its way here.
        if let Some(task) = self.requested(&p.request_id, &hash).await? {
            return Ok(task);
        }
        let (project, profile, tool) = self
            .admit(
                &project_id,
                &p.profile,
                profile,
                tool,
                worktree,
                &p.prompt,
                &snapshot,
            )
            .await?;
        let repo = Path::new(&project.path);
        let (base, branch) = if worktree {
            let base = base_branch(repo, base).await?;
            let taken = crate::create::agent_slugs(repo, true).await?;
            (Some(base), Some(NewBranch { given, taken }))
        } else {
            (checked_out(repo).await?, None)
        };
        // Branch and folder names come from this title only, so a masked token stays out of them.
        let title = given_title.unwrap_or_else(|| {
            crate::title::auto_title(
                &p.prompt,
                &profile.label,
                chrono::Local::now().naive_local(),
            )
        });
        self.reserve(NewTask {
            id: new_id(),
            location: if worktree {
                TaskLocation::Worktree
            } else {
                TaskLocation::Project
            },
            link: Some(project_id),
            project: Some((project, snapshot)),
            base,
            branch,
            title,
            profile,
            tool,
            prompt: p.prompt,
            request: Some((p.request_id, hash)),
        })
        .await
    }

    /// The task `request_id` already made, as it is now.
    async fn requested(&self, request_id: &str, hash: &str) -> Result<Option<AgentTask>> {
        let id = request_id.to_owned();
        let found = self
            .db
            .read(move |tx| store::requested(tx, &id))
            .await
            .internal("read start request")?;
        found
            .map(|found| same_request(found, hash).map_err(Fail::Domain))
            .transpose()
    }
}

/// The task of an earlier request, unless that one asked for something else.
pub(crate) fn same_request(
    (task, stored): (AgentTask, String),
    hash: &str,
) -> std::result::Result<AgentTask, AgentsError> {
    if stored == hash {
        Ok(task)
    } else {
        Err(AgentsError::RequestReused { title: task.title })
    }
}

/// The base of a task in the project's own folder: the branch checked out there. A folder without
/// Git or without a first commit has none. A detached HEAD is refused.
async fn checked_out(repo: &Path) -> Result<Option<String>> {
    let branch = match devbox_git::current_branch(repo).await {
        Ok(branch) => branch.ok_or(AgentsError::InvalidInput)?,
        Err(devbox_git::GitError::NotRepo) => return Ok(None),
        Err(other) => return Err(git_failure(other)),
    };
    // A repository without a commit names its branch all the same, but nothing resolves it.
    match devbox_git::run::resolve(repo, &branch).await {
        Ok(_) => Ok(Some(branch)),
        Err(devbox_git::GitError::Failed { .. }) => Ok(None),
        Err(other) => Err(git_failure(other)),
    }
}
