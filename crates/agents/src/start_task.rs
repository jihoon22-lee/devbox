//! `agents.start`: the app's start. The app names each request and keeps the name with its draft,
//! so pressing start again after a lost answer, a reload or a daemon restart answers the task the
//! request already made.
use crate::{
    chat::{
        trust::{Answers, ToOpen},
        wire::TrustAnswer,
    },
    create::{base_branch, new_id},
    delegation::{seats::Seat, store::Seen},
    model::*,
    past::Carried,
    profile::ToolProfile,
    reserve::{NewBranch, NewTask, Reservation, ordinary},
    service::{AgentsService, Result},
    store::{self, Requested},
};
use devbox_harness::model::ChosenSettings;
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
    /// A folder Devbox makes for this task alone. The project only groups it in lists.
    Managed { project_id: Option<String> },
    /// A folder the user chose. The project only groups it in lists.
    Directory {
        path: String,
        project_id: Option<String>,
    },
    /// The conversation of an ended task, in its folder and with its profile. The mode is `chat`.
    Past {
        task: String,
        /// The user has said that no other program has the conversation open.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[ts(as = "Option<bool>", optional)]
        alone: bool,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartAgentTask {
    /// A handover requires a fresh conversation at the exact destination shown.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub handover: bool,
    /// CLI handover to a profile in AgentProfiles.terminalFolderWarning only.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub confirm_folder_settings: bool,
    /// Chosen by the app: 1 to 128 bytes of letters, digits, `-` and `_`.
    pub request_id: String,
    pub target: StartTarget,
    /// Left out or blank, the daemon names the task from the instruction.
    pub title: Option<String>,
    pub profile: String,
    pub prompt: String,
    /// How the tool is run.
    #[serde(default)]
    #[ts(as = "Option<AgentMode>", optional)]
    pub mode: AgentMode,
    /// What the user chose for a conversation; only for `mode` chat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub settings: Option<ChosenSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub delegation: Option<Vec<crate::delegation::PairChoice>>,
    /// The answer to `agents.folder_trust`, when this request may open the tool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub trust: Option<TrustAnswer>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartedTask {
    pub id: String,
    pub same: bool,
}

/// What makes two requests the same one: everything but the ID and the answers to a question about
/// the folder or the conversation, as received.
pub(crate) fn content_hash(p: &StartAgentTask) -> Result<String> {
    let mut target = p.target.clone();
    if let StartTarget::Past { alone, .. } = &mut target {
        *alone = false;
    }
    let before = (&target, &p.title, &p.profile, &p.prompt);
    // A request without a mode and settings hashes as it did before they existed.
    let content = if let Some(pairs) = &p.delegation {
        if p.handover {
            serde_json::to_vec(&(before, p.mode, &p.settings, pairs, "handover"))
        } else {
            serde_json::to_vec(&(before, p.mode, &p.settings, pairs))
        }
    } else if p.handover {
        serde_json::to_vec(&(before, p.mode, &p.settings, "handover"))
    } else if p.mode == AgentMode::Cli && p.settings.is_none() {
        serde_json::to_vec(&before)
    } else {
        serde_json::to_vec(&(before, p.mode, &p.settings))
    }
    .internal("encode start request")?;
    Ok(format!("{:x}", Sha256::digest(content)))
}

impl AgentsService {
    /// Check the exact attempted start without opening a tool or returning the request hash.
    pub async fn started(&self, p: StartAgentTask) -> Result<Option<StartedTask>> {
        use rusqlite::OptionalExtension;
        crate::limits::identity(&p.request_id)?;
        let hash = content_hash(&p)?;
        self.db
            .read(move |tx| {
                tx.query_row(
                    "SELECT id,request_hash IS ?2 FROM agents_tasks WHERE request_id=?1",
                    [p.request_id, hash],
                    |row| {
                        Ok(StartedTask {
                            id: row.get(0)?,
                            same: row.get(1)?,
                        })
                    },
                )
                .optional()
            })
            .await
            .internal("look up start request")
    }

    pub async fn start(self: &Arc<Self>, p: StartAgentTask) -> Result<AgentTask> {
        crate::limits::identity(&p.request_id)?;
        let hash = content_hash(&p)?;
        // Before every other check: the trust, profile or project the first start had may be gone.
        if let Some(task) = self.requested(&p.request_id, &hash).await? {
            return Ok(task);
        }
        if p.handover {
            use crate::chat::{terminal_policy, to_terminal::TerminalFolderSettings};
            let profile = crate::profile::resolve(&self.profiles, &p.profile).ok_or_else(|| {
                AgentsError::ProfileNotFound {
                    id: p.profile.clone(),
                }
            })?;
            if matches!(p.target, StartTarget::Past { .. }) || terminal_policy::blocked(&profile) {
                return Err(AgentsError::HandoverBlocked {}.into());
            }
            if p.mode == AgentMode::Cli
                && !p.confirm_folder_settings
                && terminal_policy::policy(&profile, None) == TerminalFolderSettings::Confirm
            {
                return Err(AgentsError::ConfirmFolderSettings {}.into());
            }
        }
        crate::limits::input(&p.prompt)?;
        let given_title = match p.title.as_deref().filter(|title| !title.trim().is_empty()) {
            Some(title) => Some(crate::plan::checked_title(title)?.to_owned()),
            None => None,
        };
        let mut trust = p.trust.clone().map(Answers::new);
        let delegation = self.initial_delegation(&p, trust.as_mut()).await?;
        let chat = match p.mode {
            AgentMode::Chat => Some(p.settings.unwrap_or_default()),
            AgentMode::Cli if p.settings.is_some() => return Err(AgentsError::InvalidInput.into()),
            AgentMode::Cli => None,
        };
        let start = Start {
            handover: p.handover,
            delegation,
            chat,
            trust,
            title: given_title,
            prompt: p.prompt,
            profile_id: p.profile,
            request: (p.request_id, hash),
            carried: None,
        };
        match p.target {
            StartTarget::Project { project_id } => {
                self.start_in_project(start, project_id, None).await
            }
            StartTarget::Worktree {
                project_id,
                base_branch,
                branch,
            } => {
                self.start_in_project(start, project_id, Some((base_branch, branch)))
                    .await
            }
            StartTarget::Managed { project_id } => {
                self.start_in_folder(start, None, project_id).await
            }
            StartTarget::Directory { path, project_id } => {
                self.start_in_folder(start, Some(path), project_id).await
            }
            StartTarget::Past { task, alone } => {
                let (request_id, hash) = start.request.clone();
                match self.start_past(start, &task, alone).await {
                    // The same request may have made its task during the look, and that one may
                    // have changed what was seen.
                    Err(refused) => {
                        let made = self.requested(&request_id, &hash).await?;
                        made.ok_or(refused)
                    }
                    started => started,
                }
            }
        }
    }

    /// In the project's folder, or in a new work folder when `worktree` names its base and branch.
    pub(crate) async fn start_in_project(
        self: &Arc<Self>,
        start: Start,
        project_id: String,
        worktree: Option<(Option<String>, Option<String>)>,
    ) -> Result<AgentTask> {
        ordinary(
            self.project_start(start, project_id, worktree, None)
                .await?,
        )
    }

    pub(crate) async fn project_start(
        self: &Arc<Self>,
        start: Start,
        project_id: String,
        worktree: Option<(Option<String>, Option<String>)>,
        seat: Option<(Seat, Seen)>,
    ) -> Result<Reservation> {
        let is_worktree = worktree.is_some();
        let (base, branch) = worktree.unwrap_or_default();
        let given = match branch.as_deref() {
            Some(name) => Some(crate::plan::explicit_slug(name)?.to_owned()),
            None => None,
        };
        let snapshot = self
            .projects
            .setup_snapshot(&project_id)
            .await
            .map_err(project_trust_failure)?;
        let profile = crate::profile::resolve(&self.profiles, &start.profile_id);
        let tool = match &profile {
            Some(profile) if start.chat.is_some() => self.resolve_chat_tool(profile).await,
            Some(profile) => self.resolve_tool(profile).await,
            None => Ok(None),
        };
        let _reservation = self.reservations.lock().await;
        // Again: the same request may have made its task while this one was on its way here.
        let (request_id, hash) = &start.request;
        if let Some(task) = self.requested(request_id, hash).await? {
            return Ok(Ok(task));
        }
        let (project, profile, tool) = self
            .admit(
                &project_id,
                &start.profile_id,
                profile,
                tool,
                is_worktree,
                &start.prompt,
                start.chat.as_ref(),
                &snapshot,
            )
            .await?;
        let repo = Path::new(&project.path);
        if (start.handover || start.carried.is_some())
            && !tokio::fs::canonicalize(repo)
                .await
                .is_ok_and(|real| real == repo)
        {
            return Err(AgentsError::PastUnavailable {
                reason: crate::PastReason::FolderGone,
            }
            .into());
        }
        let (base, branch) = if is_worktree {
            let base = base_branch(repo, base).await?;
            let taken = crate::create::agent_slugs(repo, true).await?;
            (Some(base), Some(NewBranch { given, taken }))
        } else {
            (checked_out(repo).await?, None)
        };
        let location = if is_worktree {
            TaskLocation::Worktree
        } else {
            TaskLocation::Project
        };
        let once = self
            .start_trust(&start, &profile, repo, repo, location)
            .await?;
        let title = start.title(&profile);
        self.reserve_task(NewTask {
            handover: start.handover,
            seat,
            id: new_id(),
            location,
            link: Some(project_id),
            project: Some((project, snapshot)),
            folder: None,
            base,
            branch,
            title,
            profile,
            tool,
            prompt: start.prompt,
            request: Some(start.request),
            chat: start.chat,
            once,
            carried: start.carried,
            delegation: start.delegation,
        })
        .await
    }

    /// In the folder `path`, or without one in a new folder of the task's own. No project rule
    /// applies, so neither the project's configuration nor Git is read.
    pub(crate) async fn start_in_folder(
        self: &Arc<Self>,
        start: Start,
        path: Option<String>,
        link: Option<String>,
    ) -> Result<AgentTask> {
        ordinary(self.folder_start(start, path, link, None).await?)
    }

    pub(crate) async fn folder_start(
        self: &Arc<Self>,
        start: Start,
        path: Option<String>,
        link: Option<String>,
        seat: Option<(Seat, Seen)>,
    ) -> Result<Reservation> {
        let profile = crate::profile::resolve(&self.profiles, &start.profile_id);
        let tool = match &profile {
            Some(profile) if start.chat.is_some() => self.resolve_chat_tool(profile).await,
            Some(profile) => self.resolve_tool(profile).await,
            None => Ok(None),
        };
        let _reservation = self.reservations.lock().await;
        let (request_id, hash) = &start.request;
        if let Some(task) = self.requested(request_id, hash).await? {
            return Ok(Ok(task));
        }
        if let Some(id) = &link {
            self.linked_project(id).await?;
        }
        let (profile, tool) = self.admit_tool(
            &start.profile_id,
            profile,
            tool,
            false,
            &start.prompt,
            start.chat.as_ref(),
        )?;
        let chosen = match &path {
            Some(path) => {
                let folder = self.checked_folder(path).await?;
                if (start.handover || start.carried.is_some()) && folder != Path::new(path) {
                    return Err(AgentsError::PastUnavailable {
                        reason: crate::PastReason::FolderGone,
                    }
                    .into());
                }
                Some(folder)
            }
            None => None,
        };
        // The folder that Devbox made for the task whose conversation goes on.
        let managed = start.carried.as_ref().is_some_and(|from| from.managed);
        let once = match &chosen {
            Some(folder) if managed => {
                let root = self.work_root().await?;
                self.start_trust(&start, &profile, folder, &root, TaskLocation::Managed)
                    .await?
            }
            Some(folder) => {
                let owner = match &start.carried {
                    Some(from) => self.return_owner(from, folder).await?,
                    None => folder.clone(),
                };
                self.start_trust(&start, &profile, folder, &owner, TaskLocation::Directory)
                    .await?
            }
            // The one folder that may exist before a refusal, empty: its answer is stored for it.
            None if start.chat.is_some() => {
                let root = self.work_root().await?;
                self.start_trust(&start, &profile, &root, &root, TaskLocation::Managed)
                    .await?
            }
            None => None,
        };
        let id = new_id();
        let title = start.title(&profile);
        let location = if chosen.is_some() && !managed {
            TaskLocation::Directory
        } else {
            TaskLocation::Managed
        };
        // Last: nothing above is left to refuse once a folder exists.
        let (folder, made) = match chosen {
            Some(folder) => (folder, None),
            None => {
                let folder = self
                    .task_folder(&title, &id, start.delegation.as_ref())
                    .await?;
                (folder.clone(), Some(folder))
            }
        };
        let stored = self
            .reserve_task(NewTask {
                handover: start.handover,
                seat,
                id: id.clone(),
                location,
                link,
                project: None,
                folder: Some(folder),
                base: None,
                branch: None,
                title,
                profile,
                tool,
                prompt: start.prompt,
                request: Some(start.request),
                chat: start.chat,
                once,
                carried: start.carried,
                delegation: start.delegation,
            })
            .await;
        // Not stored, or the request had a task already: nothing uses the folder. `remove_dir`
        // leaves one that is not empty.
        if let Some(made) = made
            && !matches!(&stored, Ok(Ok(task)) if task.id == id)
            && tokio::fs::remove_dir(&made).await.is_err()
        {
            tracing::warn!(agent = %id, "unused task folder was not removed");
        }
        stored
    }

    /// Refuses a conversation whose tool may not be opened with the settings files in `folder`,
    /// which stands for the task's own one while that does not exist. The answer is kept for
    /// `owner`. A command-line tool asks by itself.
    async fn start_trust(
        &self,
        start: &Start,
        profile: &ToolProfile,
        folder: &Path,
        owner: &Path,
        location: TaskLocation,
    ) -> Result<Option<TrustAnswer>> {
        let (Some(chosen), Some(family)) = (&start.chat, crate::profile::chat_family(profile))
        else {
            return Ok(None);
        };
        let open = ToOpen {
            location,
            family,
            profile: &profile.id,
            acp: profile.acp.as_deref(),
            work: folder,
            owner,
            command: &profile.command,
            permission: chosen.permission.as_deref(),
        };
        // A second window may already have answered the same question.
        // An explicit choice still has to match the digest and take effect.
        let mut answers = start.trust.clone();
        if start.delegation.is_some() {
            let (_, once) = self.trust_or_ask(open, answers.as_mut()).await?.used()?;
            if let Some(answers) = answers {
                answers.finish()?;
            }
            Ok(once)
        } else {
            let trust = self
                .folder_trust(open, answers.and_then(|a| a.pending), false)
                .await?;
            Ok(trust.used()?.1)
        }
    }

    /// The task `request_id` already made, as it is now.
    pub(crate) async fn requested(
        &self,
        request_id: &str,
        hash: &str,
    ) -> Result<Option<AgentTask>> {
        let id = request_id.to_owned();
        let found = self
            .db
            .read(move |tx| store::requested(tx, &id))
            .await
            .internal("read start request")?;
        same_request(found, hash).map_err(Fail::Domain)
    }
}

/// What every target starts with.
pub(crate) struct Start {
    pub handover: bool,
    pub delegation: Option<crate::delegation::store::Stored>,
    /// The title the request gave.
    pub title: Option<String>,
    pub prompt: String,
    pub profile_id: String,
    /// The chosen values of a conversation. `None` for a command-line task.
    pub chat: Option<ChosenSettings>,
    pub trust: Option<Answers>,
    /// The request ID and the hash of what it asked for.
    pub request: (String, String),
    /// The conversation of an earlier task, to go on with.
    pub carried: Option<Carried>,
}

impl Start {
    /// Branch and folder names come from this title only, so a masked token stays out of them.
    fn title(&self, profile: &ToolProfile) -> String {
        self.title.clone().unwrap_or_else(|| {
            crate::title::auto_title(
                &self.prompt,
                &profile.label,
                chrono::Local::now().naive_local(),
            )
        })
    }
}

/// The task of an earlier request, unless that one asked for something else. A request whose task
/// was deleted makes no other one, whatever it asks for.
pub(crate) fn same_request(
    found: Requested,
    hash: &str,
) -> std::result::Result<Option<AgentTask>, AgentsError> {
    match found {
        Requested::No => Ok(None),
        Requested::Task(task, stored) if stored == hash => Ok(Some(*task)),
        Requested::Task(task, _) => Err(AgentsError::RequestReused { title: task.title }),
        Requested::Deleted => Err(AgentsError::TaskDeleted {}),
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
