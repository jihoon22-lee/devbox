//! Immutable preview for a project launch from a workspace or workflow. Never deserialize
//! this guard from a caller. An app can only compare its opaque marker to a fresh preview.
use super::{StartAgentTask, StartTarget};
use crate::{
    AgentMode, AgentsError, AgentsService,
    model::project_trust_failure,
    profile::{ToolProfile, chat_family},
    service::Result,
};
use crate::{AgentTask, TaskLocation, chat::trust::ToOpen, state::AgentState};
use devbox_harness::settings_hash::{FolderId, same_folder};
use devbox_projects::trust::SetupSnapshot;
use devbox_protocol::{Fail, Internal};
use sha2::{Digest, Sha256};
use std::{path::Path, sync::Arc};

#[derive(Clone, PartialEq, Eq)]
pub struct StartBinding {
    project: String,
    profile: String,
    path: String,
    branch: String,
    base: String,
    program: String,
    input: String,
    environment: String,
    config_digest: String,
    setup: u32,
    copy: u32,
    project_target: bool,
    chat: Option<Option<String>>,
    delivery: Option<devbox_workflows::DeliveryPermit>,
}

fn fingerprint(value: &impl serde::Serialize) -> Result<String> {
    let bytes = serde_json::to_vec(value).internal("identify prepared project")?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

/// Display only. The shell still receives the original profile command, and
/// the environment fingerprint covers that entire profile. The literal must
/// be the whole command, with just one pair of quotes around it.
fn quoted_program(command: &str) -> Option<String> {
    let command = command.trim_matches([' ', '\t']);
    let quote = command.chars().next()?;
    if !matches!(quote, '\'' | '"') {
        return None;
    }
    let literal = command.strip_prefix(quote)?.strip_suffix(quote)?;
    let launch = crate::command_path::plain_launch(command, None)?;
    let [program]: [String; 1] = launch.words.try_into().ok()?;
    (program == literal && Path::new(&program).is_absolute()).then_some(program)
}

impl StartBinding {
    pub(crate) fn checkout(task: &AgentTask) -> Result<String> {
        let folder = Path::new(&task.workdir);
        let id = FolderId::of(folder)
            .map_err(|_| AgentsError::UnsafeWorktree)?
            .to_string();
        if !same_folder(folder, &id) || task.worktree_path.as_deref() != Some(task.workdir.as_str())
        {
            return Err(AgentsError::UnsafeWorktree.into());
        }
        Ok(id)
    }

    pub(crate) async fn confirm_folder(
        &self,
        svc: &AgentsService,
        task: &AgentTask,
        id: &str,
    ) -> Result<()> {
        if !same_folder(Path::new(&task.workdir), id) {
            return Err(AgentsError::UnsafeWorktree.into());
        }
        let (project, folder, branch) = svc.owned_worktree(task).await?;
        if project.path != self.path || !same_folder(&folder, id) {
            return Err(AgentsError::UnsafeWorktree.into());
        }
        let (active, head) = checkout_head(&folder).await?;
        if active.as_deref() != Some(branch.as_str())
            || head != self.base
            || !same_folder(&folder, id)
        {
            return Err(AgentsError::UnsafeWorktree.into());
        }
        Ok(())
    }

    /// Only the coordinator can attach a live claim to an inspected target.
    pub fn with_delivery(mut self, permit: devbox_workflows::DeliveryPermit) -> Self {
        self.delivery = Some(permit);
        self
    }

    pub(crate) fn delivery(&self) -> Option<&devbox_workflows::DeliveryPermit> {
        self.delivery.as_ref()
    }

    pub fn marker(&self) -> Result<String> {
        fingerprint(&(&self.input, &self.environment))
    }
    pub fn same_environment(&self, other: &Self) -> bool {
        self.environment == other.environment
    }
    pub fn branch(&self) -> &str {
        &self.branch
    }
    pub fn config_digest(&self) -> &str {
        &self.config_digest
    }
    pub fn path(&self) -> &str {
        &self.path
    }
    pub fn base(&self) -> &str {
        &self.base
    }
    pub fn program(&self) -> &str {
        &self.program
    }
    pub fn setup_count(&self) -> u32 {
        self.setup
    }
    pub fn copy_count(&self) -> u32 {
        self.copy
    }

    /// A new request id is generated at claim time. All input and permissions are fixed.
    pub async fn agrees(&self, svc: &AgentsService, p: &StartAgentTask) -> bool {
        svc.bind_start(p).await.is_ok_and(|mut fresh| {
            fresh.delivery = self.delivery.clone();
            fresh == *self
        })
    }

    pub(crate) async fn validate(
        &self,
        svc: &AgentsService,
        profile: &ToolProfile,
        setup: &SetupSnapshot,
    ) -> Result<()> {
        if self.project != setup.project_id()
            || self.profile != profile.id
            || self.path != setup.canonical_path()
        {
            return Err(AgentsError::UnsafeWorktree.into());
        }
        let current = environment(
            svc,
            setup,
            profile,
            &self.branch,
            self.project_target,
            self.chat.as_ref(),
        )
        .await?;
        if self.base != current.0 || self.environment != current.1 {
            return Err(AgentsError::UnsafeWorktree.into());
        }
        Ok(())
    }
}

/// A worktree's base branch can differ from the checkout supplying its local files.
async fn checkout_head(dir: &Path) -> Result<(Option<String>, String)> {
    let branch = devbox_git::current_branch(dir)
        .await
        .map_err(|_| AgentsError::UnsafeWorktree)?;
    let head = devbox_git::run::resolve(dir, "HEAD")
        .await
        .map_err(|_| AgentsError::UnsafeWorktree)?;
    Ok((branch, head))
}

async fn environment(
    svc: &AgentsService,
    setup: &SetupSnapshot,
    profile: &ToolProfile,
    branch: &str,
    project_target: bool,
    chat: Option<&Option<String>>,
) -> Result<(String, String)> {
    let dir = Path::new(setup.canonical_path());
    if !tokio::fs::canonicalize(dir).await.is_ok_and(|p| p == dir) {
        return Err(AgentsError::UnsafeWorktree.into());
    }
    let directory_id = FolderId::of(dir)
        .map_err(|_| AgentsError::UnsafeWorktree)?
        .to_string();
    let current = svc
        .projects
        .get(setup.project_id())
        .await
        .map_err(project_trust_failure)?
        .filter(|p| p.path == setup.canonical_path())
        .ok_or(AgentsError::UnsafeWorktree)?;
    let checkout = devbox_git::verification::root_identity(dir)
        .await
        .ok_or(AgentsError::UnsafeWorktree)?;
    if !project_target {
        crate::create::agent_slugs(dir, true).await?;
    }
    let base = devbox_git::checked_out::branch_commit(dir, branch)
        .await
        .map_err(|_| AgentsError::NoBaseBranch)?;
    let trust = svc
        .projects
        .run_config_status(&current.id)
        .await
        .map_err(project_trust_failure)?;
    // A changed configuration must not mix an earlier setup with a new trust record.
    let fresh = svc
        .projects
        .setup_snapshot(&current.id)
        .await
        .map_err(project_trust_failure)?;
    if trust.digest != setup.digest()
        || fresh.digest() != setup.digest()
        || fresh.canonical_path() != setup.canonical_path()
        || fresh.setup() != setup.setup()
        || fresh.copy() != setup.copy()
    {
        return Err(AgentsError::UnsafeWorktree.into());
    }
    let permission = if let Some(chosen) = chat {
        let question = ToOpen {
            location: if project_target {
                TaskLocation::Project
            } else {
                TaskLocation::Worktree
            },
            family: chat_family(profile).ok_or(AgentsError::InvalidInput)?,
            profile: &profile.id,
            acp: profile.acp.as_deref(),
            work: dir,
            owner: dir,
            command: &profile.command,
            permission: chosen.as_deref(),
        };
        Some(svc.folder_trust(question, None, false).await?.used()?.0)
    } else {
        None
    };
    let (active, head) = checkout_head(dir).await?;
    if project_target && (active.as_deref() != Some(branch) || base != head) {
        return Err(AgentsError::NoBaseBranch.into());
    }
    if !same_folder(dir, &directory_id) {
        return Err(AgentsError::UnsafeWorktree.into());
    }
    let marker = fingerprint(&(
        directory_id,
        permission,
        &current.id,
        &current.path,
        (checkout, active, head),
        branch,
        &base,
        profile,
        trust.digest,
        trust.approval_stamp,
        trust.trust,
        fresh.setup(),
        fresh.copy(),
    ))?;
    Ok((base, marker))
}

impl AgentsService {
    pub async fn workspace_folder_matches(&self, task: &AgentTask) -> bool {
        if task.owner_project().is_err() {
            return false;
        }
        if matches!(
            task.state,
            AgentState::Preparing | AgentState::Failed | AgentState::Closed
        ) {
            return true;
        }
        if (task.location == TaskLocation::Worktree) != task.worktree_path.is_some() {
            return false;
        }
        self.query_directory(task)
            .await
            .is_ok_and(|path| path == Path::new(&task.workdir) && path.is_dir())
    }

    /// Pure preflight. No login shell, tool, setup command or model call.
    pub async fn bind_start(&self, p: &StartAgentTask) -> Result<StartBinding> {
        let (project, base) = match &p.target {
            StartTarget::Worktree {
                project_id,
                base_branch: Some(branch),
                ..
            } => (project_id, Some(branch.clone())),
            StartTarget::Project { project_id } => (project_id, None),
            _ => return Err(AgentsError::InvalidInput.into()),
        };
        let profile = crate::profile::resolve(&self.profiles, &p.profile).ok_or_else(|| {
            AgentsError::ProfileNotFound {
                id: p.profile.clone(),
            }
        })?;
        if p.mode == AgentMode::Chat && chat_family(&profile).is_none() {
            return Err(AgentsError::InvalidInput.into());
        }
        let program = if p.mode == AgentMode::Chat && profile.acp.is_some() {
            profile.acp.as_deref().and_then(|a| a.first()).cloned()
        } else {
            profile
                .lookup_program()
                .or_else(|| quoted_program(&profile.command))
        }
        .filter(|program| {
            !program.is_empty() && program.len() <= 4096 && !program.chars().any(char::is_control)
        })
        .ok_or(AgentsError::InvalidInput)?;
        let program = Path::new(&program)
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or(AgentsError::InvalidInput)?
            .to_owned();
        let snapshot = self
            .projects
            .setup_snapshot(project)
            .await
            .map_err(project_trust_failure)?;
        let project_target = base.is_none();
        let branch = match base {
            Some(branch) => branch,
            None => devbox_git::current_branch(Path::new(snapshot.canonical_path()))
                .await
                .map_err(|_| AgentsError::NoBaseBranch)?
                .ok_or(AgentsError::NoBaseBranch)?,
        };
        let settings = (p.mode == AgentMode::Chat).then(|| p.settings.clone().unwrap_or_default());
        let chat = settings.as_ref().map(|values| values.permission.clone());
        self.admit_tool(
            &p.profile,
            Some(profile.clone()),
            Ok(None),
            !project_target,
            &p.prompt,
            settings.as_ref(),
        )?;
        let (base, environment) = environment(
            self,
            &snapshot,
            &profile,
            &branch,
            project_target,
            chat.as_ref(),
        )
        .await?;
        let mut fixed = p.clone();
        fixed.request_id.clear();
        Ok(StartBinding {
            project: project.clone(),
            profile: profile.id,
            program,
            branch,
            base,
            environment,
            input: fingerprint(&fixed)?,
            delivery: None,
            project_target,
            chat,
            path: snapshot.canonical_path().into(),
            config_digest: snapshot.digest().into(),
            setup: snapshot.setup().len() as u32,
            copy: snapshot.copy().len() as u32,
        })
    }

    pub async fn start_bound(
        self: &Arc<Self>,
        p: StartAgentTask,
        expected: StartBinding,
    ) -> Result<crate::AgentTask> {
        if expected.delivery().is_some_and(|permit| {
            p.mode != AgentMode::Chat || p.request_id != permit.request().to_string()
        }) || !expected.agrees(self, &p).await
        {
            return Err(Fail::Domain(AgentsError::UnsafeWorktree));
        }
        self.start_inner(p, Some(expected)).await
    }
}
