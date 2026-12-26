use crate::{
    chat::terminal_policy,
    model::*,
    past::free,
    profile::chat_family,
    reserve::tool_name,
    service::{AgentsService, Result, changed, now_ms},
    state::{AgentEvent, AgentState},
    tool_lifecycle::Phase,
};
use devbox_protocol::Internal;
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::Arc};
use ts_rs::TS;

/// The approved terminal plan when resuming a moved task.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ResumeAgent {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub plan: Option<String>,
}

impl AgentsService {
    /// Track the launch independently of the RPC waiter so cancellation cannot orphan tmux.
    pub async fn resume(self: &Arc<Self>, id: &str) -> Result<AgentTask> {
        self.resume_confirmed(id, None).await
    }
    pub async fn resume_confirmed(
        self: &Arc<Self>,
        id: &str,
        plan: Option<String>,
    ) -> Result<AgentTask> {
        self.launch_checked(id, None, plan).await
    }
    pub(crate) async fn launch_after_exit(
        self: &Arc<Self>,
        id: &str,
        recovery: Option<RecoverConversation>,
    ) -> Result<AgentTask> {
        let confirmed = recovery.as_ref().and_then(|request| request.plan.clone());
        self.launch_checked(id, recovery, confirmed).await
    }
    async fn launch_checked(
        self: &Arc<Self>,
        id: &str,
        recovery: Option<RecoverConversation>,
        confirmed: Option<String>,
    ) -> Result<AgentTask> {
        let service = self.clone();
        let id = id.to_owned();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.background.spawn(async move {
            let result = service.resume_owned(&id, recovery, confirmed).await;
            let _ = tx.send(result);
        });
        rx.await.internal("resume task completion")?
    }
    async fn resume_owned(
        &self,
        id: &str,
        recovery: Option<RecoverConversation>,
        confirmed: Option<String>,
    ) -> Result<AgentTask> {
        // A task's profile is fixed when it is created, so its CLI is looked up before the shared
        // action lock: a slow shell must not hold up other tasks. The result is checked below,
        // in its usual place, so a task that changed meanwhile fails as it did before.
        let archive = recovery
            .as_ref()
            .is_some_and(|r| r.action == ConversationAction::Archive);
        let looked_up = match self.get(id).await {
            Ok(task) if !archive => match crate::profile::resolve(&self.profiles, &task.profile) {
                Some(profile) => Some(self.resolve_tool(&profile).await),
                None => None,
            },
            _ => None,
        };
        let _guard = self.actions.lock().await;
        let task = self.get(id).await?;
        crate::actions::cli_only(&task)?;
        crate::actions::open(&task)?;
        // A folder task works outside its project's rules, linked or not, so no project is read.
        // Archiving only clears the list; any other launch needs the project's rights.
        let folder = matches!(
            task.location,
            TaskLocation::Managed | TaskLocation::Directory
        );
        if !archive && !folder {
            task.owner_project()?;
        }
        // Only current-launch evidence that setup reached the tool authorizes
        // continuing without the original worktree/setup preparation plan.
        let phase = self.tool_phase(&task).await?;
        if !matches!(
            phase,
            Some(Phase::Tool | Phase::Ended(AgentEvent::Exited { .. }))
        ) {
            return Err(AgentsError::ResumeUnavailable.into());
        }
        // tmux may have disappeared, or the daemon died before it stored the terminal ID.
        if task.was_chat && phase == Some(Phase::Tool) && self.terminal_runs(&task).await {
            return Err(AgentsError::ToolRunning.into());
        }
        if task.terminal_id.as_ref().is_some_and(|id| !id.is_empty())
            && self
                .terminal
                .tmux()
                .list()
                .await
                .internal("resume session list")?
                .iter()
                .any(|s| Some(&s.name) == task.terminal_id.as_ref())
            && !matches!(phase, Some(Phase::Ended(_)))
        {
            return Err(AgentsError::BadState {
                state: "session-present".into(),
            }
            .into());
        }
        if let Some(request) = &recovery {
            if task.updated_ms != request.updated_ms
                || !task.tool_exited
                || task.reason.as_deref() != Some(crate::claude_recovery::REASON)
                || !self.claude(&task)
            {
                return Err(AgentsError::ResumeUnavailable.into());
            }
            if archive {
                return self.archive_conversation(&task).await;
            }
        } else if self.claude(&task)
            && (task.session_id.is_none()
                || task.reason.as_deref() == Some(crate::claude_recovery::REASON))
        {
            if task.reason.as_deref() != Some(crate::claude_recovery::REASON) {
                self.mark_conversation_missing(id, true).await?;
            }
            return Err(AgentsError::ClaudeConversationUnavailable.into());
        }
        if folder {
            // The same folder as at the start: a link put in its place leads somewhere else.
            if self.checked_folder(&task.workdir).await? != Path::new(&task.workdir) {
                return Err(AgentsError::FolderInvalid {
                    path: task.workdir.clone(),
                }
                .into());
            }
        } else {
            self.check_project_folder(&task).await?;
        }
        let profile = crate::profile::resolve(&self.profiles, &task.profile).ok_or(
            AgentsError::ProfileNotFound {
                id: task.profile.clone(),
            },
        )?;
        let tool = match looked_up {
            Some(tool) => tool?,
            // The task could not be read before the lock: look now.
            None => self.resolve_tool(&profile).await?,
        };
        let binding = self.launch_binding(&task.id).await?;
        let pending = binding.pending_switch();
        let session_id = if let Some(candidate) = &pending {
            if confirmed.is_none() {
                return Err(AgentsError::SessionMetadata {
                    diagnostic: crate::tracker::Diagnostic::Ambiguous,
                }
                .into());
            }
            candidate.thread_id.clone()
        } else if recovery.is_some() {
            None
        } else if profile.hooks == crate::profile::Hooks::Codex {
            Some(self.resume_thread(&task).await?)
        } else {
            task.session_id.clone()
        };
        let family = chat_family(&profile);
        // What the tool will write to.
        let talk = family
            .zip(session_id.clone())
            .map(|(family, session)| (tool_name(family, &profile.id), session));
        if binding
            .handover_profile
            .as_ref()
            .is_some_and(|hash| *hash != terminal_policy::profile_hash(&profile))
        {
            return Err(terminal_policy::changed().into());
        }
        if task.was_chat && talk.is_none() && recovery.is_none() {
            return Err(terminal_policy::changed().into());
        }
        let mut tool_command = profile.command.clone();
        if let Some((tool, session)) = talk.clone() {
            let own = task.id.clone();
            self.db
                .read(move |tx| free(tx, &tool, &session, Some(&own)))
                .await
                .internal("read who has the conversation")??;
        }
        let mut approved = None;
        let variables = if task.was_chat {
            let plan = self.terminal_plan(GetAgent { id: id.to_owned() }).await?;
            let expected = confirmed.as_ref().or(binding.terminal_plan.as_ref());
            if (plan.needs_confirmation && confirmed.is_none())
                || expected != Some(&plan.plan)
                || plan.session != session_id
            {
                return Err(terminal_policy::changed().into());
            }
            tool_command.push_str(&plan.permission_flags);
            approved = Some(if pending.is_some() {
                plan.base
            } else {
                plan.plan
            });
            terminal_policy::apply(
                &profile,
                plan.folder_settings.ok_or_else(terminal_policy::changed)?,
                plan.carried_permission.as_deref() == Some(devbox_harness::adapter::opencode::ASK),
                Path::new(&task.workdir),
                &self.paths.home,
                &mut tool_command,
            )?
        } else {
            if let Some(candidate) = &pending {
                let plan = self
                    .codex_switch_plan(task.clone(), candidate.clone())
                    .await?;
                if confirmed.as_ref() != Some(&plan.plan) {
                    return Err(terminal_policy::changed().into());
                }
            } else if confirmed.is_some() {
                return Err(terminal_policy::changed().into());
            }
            if binding.handover_profile.is_some() {
                terminal_policy::configure(
                    &profile,
                    None,
                    Path::new(&task.workdir),
                    &self.paths.home,
                    &mut tool_command,
                )?
            } else {
                vec![]
            }
        };
        let scope_generation = binding.generation.saturating_add(1);
        let data = self.paths.data_dir.join("agents").join(&task.id);
        crate::prepare::private_dir(&data).internal("resume data directory")?;
        let generation = uuid::Uuid::new_v4().simple().to_string();
        let phase = self.phase_path(&task, &generation);
        crate::prepare::private_file(&phase, "starting\n", false).internal("resume phase")?;
        let script = data.join(format!("resume-{generation}.sh"));
        // An absent session id is no proof that the tool missed its first instruction.
        // In particular, opencode may exit before its plugin reports the session.
        let prompt_file = if recovery.is_some()
            || matches!(
                profile.hooks,
                crate::profile::Hooks::Pi | crate::profile::Hooks::Opencode
            ) {
            None
        } else {
            let prompt = data.join(format!("resume-{generation}.md"));
            let text = crate::prepare::prompt_text(profile.hooks, &task.prompt);
            crate::prepare::private_file(&prompt, &text, false).internal("resume prompt")?;
            Some(prompt.to_string_lossy().into_owned())
        };
        let settings = if profile.hooks == crate::profile::Hooks::Claude {
            let path = data.join(format!("claude-{generation}.json"));
            crate::prepare::private_file(
                &path,
                &crate::hooks::claude_settings(&self.devbox_bin),
                false,
            )
            .internal("resume hooks")?;
            Some(path.to_string_lossy().into_owned())
        } else {
            self.connection(&task, &profile, false).await?
        };
        let plan = crate::start::StartPlan {
            devbox: self.devbox_bin.clone(),
            instance: self.paths.instance.as_str().into(),
            agent_id: task.id.clone(),
            launch_id: generation.clone(),
            phase_file: phase.to_string_lossy().into_owned(),
            workdir: task.workdir.clone(),
            setup: vec![],
            variables,
            tool_command,
            tool_dir: tool
                .as_ref()
                .and_then(crate::command_path::ResolvedCommand::dir)
                .map(Into::into),
            hooks: profile.hooks,
            family,
            hook_file: settings,
            prompt_file,
            // A `promptArg` profile gets the prompt only on its first launch: the tool may have run
            // it already, and a resume runs the command again without it.
            prompt_arg: None,
            resume_session: session_id.clone(),
            session_id: None,
            use_scope: self.use_scope,
            generation: scope_generation,
            port: task.port,
        };
        let policy = crate::start::write_start_script(&script, &plan).internal("resume script")?;
        // Preserve the ended launch's evidence until its holder is gone. A
        // failed close must leave a subsequent resume able to identify it.
        if let Some(old) = &task.terminal_id {
            self.terminal.close_internal(old).await.map_err(|e| {
                devbox_protocol::Fail::Internal(format!("remove lost terminal record: {e:?}"))
            })?;
        }
        let rollback_generation = generation.clone();
        let terminal_uuid = uuid::Uuid::new_v4();
        let new_terminal = format!("t{}", terminal_uuid.simple());
        let key = task.id.clone();
        let launch = now_ms();
        let says_ready = profile.hooks == crate::profile::Hooks::Pi;
        // Claude and Codex continue the session without an instruction and say nothing until
        // the user gives one, so the launch begins waiting for it (see `Binding::resumed_session`).
        // agy gets no prompt argument at all, so it waits with or without a conversation to continue.
        let resumed_session = match profile.hooks {
            crate::profile::Hooks::Claude => session_id.is_some() || recovery.is_some(),
            crate::profile::Hooks::Codex => session_id.is_some(),
            // Without a work folder no hook would ever end that wait.
            crate::profile::Hooks::Antigravity => task.worktree_path.is_some(),
            _ => false,
        };
        // agy opens a new conversation without a word when it does not know the id it is given,
        // so the launch's first hook must name this one (`antigravity_service`). Without a work
        // folder, where only a conversation of Devbox can have left an id, there is no hook.
        let unconfirmed_session = session_id.is_some()
            && match profile.hooks {
                crate::profile::Hooks::Claude => true,
                crate::profile::Hooks::Antigravity => task.worktree_path.is_some(),
                _ => false,
            };
        let previous_session = task.session_id.clone();
        let initial_session = session_id.clone();
        let hub = self.hub.clone();
        let approvals = self.approvals.clone();
        let home = self.paths.home.clone();
        let previous_binding = self
            .db
            .write_checked_with_commit(
                move |tx| {
                    // Another task may have taken it since then.
                    if let Some((tool, session)) = &talk
                        && let Err(held) = free(tx, tool, session, Some(&key))?
                    {
                        return Ok(Err(held));
                    }
                    let mut binding = crate::store::binding(tx, &key)?
                        .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
                    let mut current =
                        crate::store::get(tx, &key)?.ok_or(rusqlite::Error::QueryReturnedNoRows)?;
                    let previous = current.state;
                    let previous_binding = binding.clone();
                    if binding.pending_switch() != pending
                        || ((approved.is_some() || pending.is_some())
                            && current.session_id != previous_session)
                    {
                        return Ok(Err(terminal_policy::changed()));
                    }
                    if let Some(candidate) = pending {
                        binding = candidate;
                        binding.select_switch(&mut current);
                    }
                    if let Some(approved) = approved {
                        use crate::chat::store::{self as chats, ReadChat};
                        let (Some(family), ReadChat::Found(chat)) =
                            (family, chats::read(tx, &key)?)
                        else {
                            return Ok(Err(terminal_policy::changed()));
                        };
                        let current_plan = terminal_policy::checked_plan(
                            &chat,
                            &profile,
                            family,
                            &current,
                            &home,
                            Some(&binding),
                        );
                        if recovery
                            .as_ref()
                            .is_some_and(|request| request.updated_ms != current.updated_ms)
                            || current.profile != profile.id
                            || !current_plan.is_ok_and(|plan| {
                                plan.plan == approved && plan.session == initial_session
                            })
                        {
                            return Ok(Err(terminal_policy::changed()));
                        }
                        binding.terminal_plan = Some(approved);
                    }
                    binding.launch_ms = launch;
                    binding.launch_id = Some(generation);
                    binding.generation = scope_generation;
                    binding.resumed_session = resumed_session;
                    binding.unconfirmed_session = unconfirmed_session;
                    // A resume never sends the first launch's queued prompt.
                    let queued = crate::first_instruction::cancel(&mut current, launch);
                    binding.turn_id = None;
                    binding.turn_started_ms = None;
                    binding.turn_offset = None;
                    binding.handled_turns = None;
                    binding.codex_send = None;
                    binding.codex_ready = None;
                    binding.codex_switch = None;
                    binding.rollout_stamp = None;
                    if recovery.is_some() {
                        binding.claude_transcript = None;
                    }
                    current.session_id = initial_session;
                    current.terminal_id = None;
                    current.state = AgentState::Running;
                    current.tool_exited = false;
                    current.reason = None;
                    current.attention = None;
                    current.updated_ms = launch;
                    current.starting_since_ms = says_ready.then_some(launch);
                    // A new launch starts without the previous launch's approvals.
                    approvals.forget(&key);
                    crate::store::put_binding(tx, &key, &binding)?;
                    crate::store::put(tx, &current)?;
                    Ok(Ok((current, previous, previous_binding, queued)))
                },
                move |(current, previous, _, queued), rev| {
                    let why = "the task was resumed";
                    crate::first_instruction::log_cancelled(*queued, current, why);
                    changed(&hub, current, rev, current.state != *previous)
                },
            )
            .await
            .internal("resume launch state")?
            .map_err(devbox_protocol::Fail::Domain)?
            .0
            .2;
        let launched = self
            .terminal
            .create_internal_with_id(
                (devbox_terminal::SessionKind::Agent, terminal_uuid),
                task.project_id.clone(),
                Path::new(&task.workdir).into(),
                task.title.clone(),
                format!("bash {}", crate::plan::sh_quote(&script.to_string_lossy())),
                &[],
            )
            .await;
        let session = match launched {
            Ok(session) => session,
            Err(error) => {
                self.terminal.close_internal(&new_terminal).await.map_err(|cleanup| {
                    devbox_protocol::Fail::Internal(format!("resume creation failed; retained launch {rollback_generation} terminal {new_terminal} after cleanup failure: {error:?}; {cleanup:?}"))
                })?;
                self.rollback_resume(id, &rollback_generation, previous_binding, &task)
                    .await?;
                return Err(devbox_protocol::Fail::Internal(format!(
                    "resume terminal: {error:?}"
                )));
            }
        };
        policy.launched();
        let persisted = self
            .update(id, move |current| {
                current.terminal_id = Some(session.id);
                current.updated_ms = now_ms();
                true
            })
            .await;
        if let Err(error) = persisted {
            self.terminal
                .close_internal(&new_terminal)
                .await
                .map_err(|e| {
                    devbox_protocol::Fail::Internal(format!(
                        "remove unrecorded resumed session {new_terminal} failed; retained launch {rollback_generation}: {e:?}"
                    ))
                })?;
            self.rollback_resume(id, &rollback_generation, previous_binding, &task)
                .await?;
            return Err(error);
        }
        self.get(id).await
    }
    /// The work folder, or without one the project's folder, is still the one the task started in.
    async fn check_project_folder(&self, task: &AgentTask) -> Result<()> {
        let project_id = task.owner_project()?;
        let project = self
            .projects
            .get(project_id)
            .await
            .map_err(|e| devbox_protocol::Fail::Internal(format!("resume project: {e:?}")))?
            .ok_or_else(|| AgentsError::ProjectNotFound {
                id: project_id.into(),
            })?;
        if task.worktree_path.is_some() {
            let (_, wt, branch) = self.owned_worktree(task).await?;
            if devbox_git::current_branch(&wt)
                .await
                .map_err(git_failure)?
                .as_deref()
                != Some(&branch)
            {
                return Err(AgentsError::UnsafeWorktree.into());
            }
        } else {
            let directory = self.query_directory(task).await?;
            let canonical =
                std::fs::canonicalize(&directory).map_err(|_| AgentsError::UnsafeWorktree)?;
            if !canonical.is_dir()
                || canonical != Path::new(&task.workdir)
                || canonical != Path::new(&project.path)
            {
                return Err(AgentsError::UnsafeWorktree.into());
            }
        }
        Ok(())
    }
    /// Restore correlation only after the replacement's exact terminal is gone.
    async fn rollback_resume(
        &self,
        id: &str,
        generation: &str,
        mut previous: crate::tracker::Binding,
        previous_task: &AgentTask,
    ) -> Result<()> {
        let id = id.to_owned();
        let generation = generation.to_owned();
        let old_session = previous_task.session_id.clone();
        let recovery = (previous_task.reason.as_deref() == Some(crate::claude_recovery::REASON))
            .then(|| (previous_task.state, previous_task.attention.clone()));
        let hub = self.hub.clone();
        let _ = self
            .db
            .write_checked_with_commit(
                move |tx| {
                    let Some(mut current) = crate::store::get(tx, &id)? else {
                        return Ok(Err(()));
                    };
                    let Some(binding) = crate::store::binding(tx, &id)? else {
                        return Ok(Err(()));
                    };
                    if binding.launch_id.as_deref() != Some(&generation)
                        || current.state == AgentState::Closed
                    {
                        return Ok(Err(()));
                    }
                    previous.resources = binding.resources;
                    previous.owned_rebase = binding.owned_rebase;
                    previous.generation = binding.generation;
                    let old_state = current.state;
                    if let Some((state, attention)) = recovery {
                        current.state = state;
                        current.attention = attention;
                        current.reason = Some(crate::claude_recovery::REASON.into());
                    } else {
                        current.state = AgentState::Failed;
                        current.reason = Some("resume_failed".into());
                        current.attention = None;
                    }
                    current.session_id = old_session;
                    current.tool_exited = true;
                    current.terminal_id = None;
                    current.activity_seq = current.activity_seq.wrapping_add(1);
                    current.updated_ms = now_ms();
                    crate::store::put_binding(tx, &id, &previous)?;
                    crate::store::put(tx, &current)?;
                    Ok(Ok((current, old_state)))
                },
                move |(current, old_state), rev| {
                    changed(&hub, current, rev, current.state != *old_state)
                },
            )
            .await
            .internal("restore failed resume correlation")?;
        Ok(())
    }
}
#[cfg(all(test, unix))]
#[path = "resume_ready_tests.rs"]
mod ready_tests;
