use crate::{
    command_path::ResolvedCommand,
    model::*,
    profile::ToolProfile,
    reserve::{NewBranch, NewTask},
    service::{AgentsService, Result},
};
use devbox_harness::{
    adapter::{self, FolderSettings},
    model::ChosenSettings,
};
use devbox_projects::{Project, trust::SetupSnapshot};
use devbox_protocol::Fail;
use std::{collections::HashSet, path::Path, sync::Arc};

impl AgentsService {
    pub async fn create(self: &Arc<Self>, p: CreateAgentTask) -> Result<AgentTask> {
        let snapshot = self
            .projects
            .setup_snapshot(&p.project_id)
            .await
            .map_err(project_trust_failure)?;
        self.create_with_snapshot(p, snapshot).await
    }

    /// Composite launch supplies the same approved configuration as its terminals.
    pub async fn create_with_snapshot(
        self: &Arc<Self>,
        p: CreateAgentTask,
        snapshot: devbox_projects::trust::SetupSnapshot,
    ) -> Result<AgentTask> {
        crate::limits::input(&p.prompt)?;
        let title = crate::plan::checked_title(&p.title)?.to_owned();
        // A branch name the client gave is checked like the title, before anything is looked up or
        // reserved. It names the branch of a work folder, so a task without one has nothing to name.
        let given = match p.branch.as_deref() {
            Some(_) if !p.worktree => return Err(AgentsError::InvalidInput.into()),
            Some(name) => Some(crate::plan::explicit_slug(name)?.to_owned()),
            None => None,
        };
        // The CLI is looked up before the reservation lock, so a slow shell does not hold up
        // other starts. Its result is checked below, in its usual place.
        let profile = crate::profile::resolve(&self.profiles, &p.profile);
        let tool = match &profile {
            Some(profile) => self.resolve_tool(profile).await,
            None => Ok(None),
        };
        let _reservation = self.reservations.lock().await;
        let (project, profile, tool) = self
            .admit(
                &p.project_id,
                &p.profile,
                profile,
                tool,
                p.worktree,
                &p.prompt,
                None,
                &snapshot,
            )
            .await?;
        let repo = Path::new(&project.path);
        let base = base_branch(repo, p.base_branch).await?;
        let taken = agent_slugs(repo, p.worktree).await?;
        self.reserve(NewTask {
            id: new_id(),
            location: if p.worktree {
                TaskLocation::Worktree
            } else {
                TaskLocation::Project
            },
            link: Some(p.project_id),
            project: Some((project, snapshot)),
            folder: None,
            base: Some(base),
            branch: p.worktree.then_some(NewBranch { given, taken }),
            title,
            profile,
            tool,
            prompt: p.prompt,
            request: None,
            chat: None,
        })
        .await
    }

    /// What a start in a project checks once it holds the reservation lock, in this order.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn admit(
        &self,
        project_id: &str,
        profile_id: &str,
        profile: Option<ToolProfile>,
        tool: Result<Option<ResolvedCommand>>,
        worktree: bool,
        prompt: &str,
        chat: Option<&ChosenSettings>,
        snapshot: &SetupSnapshot,
    ) -> Result<(Project, ToolProfile, Option<ResolvedCommand>)> {
        let project = self
            .projects
            .get(project_id)
            .await
            .map_err(|e| Fail::Internal(format!("agent project: {e:?}")))?
            .ok_or_else(|| AgentsError::ProjectNotFound {
                id: project_id.into(),
            })?;
        let (profile, tool) = self.admit_tool(profile_id, profile, tool, worktree, prompt, chat)?;
        if snapshot.project_id() != project_id || snapshot.canonical_path() != project.path {
            return Err(AgentsError::UnsafeWorktree.into());
        }
        Ok((project, profile, tool))
    }

    /// The checks of `admit` that need no project, which every start makes.
    pub(crate) fn admit_tool(
        &self,
        profile_id: &str,
        profile: Option<ToolProfile>,
        tool: Result<Option<ResolvedCommand>>,
        worktree: bool,
        prompt: &str,
        chat: Option<&ChosenSettings>,
    ) -> Result<(ToolProfile, Option<ResolvedCommand>)> {
        let profile = profile.ok_or_else(|| AgentsError::ProfileNotFound {
            id: profile_id.into(),
        })?;
        // A missing CLI ends the start here, before any task, branch or worktree exists.
        let tool = tool?;
        match chat {
            // The command-line checks of a first instruction do not apply: it goes over a pipe.
            Some(settings) => chat_admit(&profile, settings, prompt)?,
            None => {
                crate::antigravity_service::work_folder_check(&profile, worktree)?;
                crate::first_instruction::admit(&profile, prompt)?;
                crate::prompt_arg::admit(&profile, prompt)?;
            }
        }
        Ok((profile, tool))
    }

    /// A link gives no rights (see `owner`), so it only has to name a project.
    pub(crate) async fn linked_project(&self, id: &str) -> Result<()> {
        self.projects
            .get(id)
            .await
            .map_err(|e| Fail::Internal(format!("agent project: {e:?}")))?
            .ok_or_else(|| AgentsError::ProjectNotFound { id: id.into() })?;
        Ok(())
    }
}

fn chat_admit(profile: &ToolProfile, settings: &ChosenSettings, prompt: &str) -> Result<()> {
    let family =
        crate::profile::chat_family(profile).ok_or_else(|| AgentsError::ChatUnsupported {
            tool: profile.label.clone(),
        })?;
    // The first instruction is sent like any other, so it is refused before a task exists.
    let slash = adapter::tool(family).features().slash_text;
    if slash && crate::chat::reads_as_command(prompt) {
        return Err(AgentsError::TextMayBeCommand {}.into());
    }
    let offered =
        adapter::tool(family).permissions(FolderSettings::NotAsked, &[], &profile.command);
    let permission_offered = settings
        .permission
        .as_ref()
        .is_none_or(|chosen| offered.iter().any(|choice| choice.value == *chosen));
    let plain = |value: &Option<String>| {
        value
            .as_ref()
            .is_none_or(|value| value.len() <= 200 && !value.chars().any(char::is_control))
    };
    if permission_offered && plain(&settings.model) && plain(&settings.effort) {
        Ok(())
    } else {
        Err(AgentsError::InvalidInput.into())
    }
}

pub(crate) fn new_id() -> String {
    format!("a{}", uuid::Uuid::new_v4().simple())
}

/// The branch a task starts from: the given one, or the one checked out. It must name a commit.
pub(crate) async fn base_branch(repo: &Path, given: Option<String>) -> Result<String> {
    let base = match given {
        Some(b) => b,
        None => devbox_git::current_branch(repo)
            .await
            .map_err(git_failure)?
            .ok_or(AgentsError::InvalidInput)?,
    };
    devbox_git::run::resolve(repo, &base)
        .await
        .map_err(|error| match error {
            devbox_git::GitError::Failed { .. } => AgentsError::InvalidInput.into(),
            other => git_failure(other),
        })?;
    Ok(base)
}

/// The names under `agent/` that the repository's branches already take.
pub(crate) async fn agent_slugs(repo: &Path, worktree: bool) -> Result<HashSet<String>> {
    // A branch `agent/a/b` takes `a` as well: Git cannot make `agent/a` while `agent/a/…` exists.
    let branches = devbox_git::branches(repo).await.map_err(git_failure)?;
    if worktree && branches.iter().any(|branch| branch == "agent") {
        return Err(AgentsError::BranchExists {
            branch: "agent".into(),
        }
        .into());
    }
    Ok(branches
        .into_iter()
        .filter_map(|b| {
            b.strip_prefix("agent/")?
                .split('/')
                .next()
                .map(str::to_owned)
        })
        .collect())
}
