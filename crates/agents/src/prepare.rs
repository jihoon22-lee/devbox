use crate::{
    command_path::ResolvedCommand,
    model::{AgentTask, AgentsError},
    profile::{Hooks, ToolProfile},
    service::{AgentsService, Result, apply_event, changed, now_ms},
    state::AgentEvent,
};
use devbox_protocol::Fail;
use std::{fs::OpenOptions, io::Write, path::Path};
pub(crate) fn private_dir(path: &Path) -> std::io::Result<()> {
    for ancestor in path.ancestors() {
        if std::fs::symlink_metadata(ancestor).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(std::io::Error::other("symlink private directory"));
        }
    }
    std::fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}
/// Refuses a directory that is, or sits below, a symlink before a private file is created in it.
pub(crate) fn no_symlink_ancestors(dir: &Path) -> std::io::Result<()> {
    for ancestor in dir.ancestors() {
        if std::fs::symlink_metadata(ancestor).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(std::io::Error::other("symlink private file ancestor"));
        }
    }
    Ok(())
}
pub(crate) fn private_file(path: &Path, body: &str, executable: bool) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        no_symlink_ancestors(parent)?;
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(if executable { 0o700 } else { 0o600 });
    }
    let mut file = options.open(path)?;
    file.write_all(body.as_bytes())?;
    file.sync_all()
}
/// The prompt as the tool reads it from `prompt.md`. pi attaches an argument that starts with
/// `@` as a file, even after `--`; one space before it keeps it the message.
pub(crate) fn prompt_text(hooks: Hooks, prompt: &str) -> std::borrow::Cow<'_, str> {
    if hooks == Hooks::Pi && prompt.starts_with('@') {
        std::borrow::Cow::Owned(format!(" {prompt}"))
    } else {
        std::borrow::Cow::Borrowed(prompt)
    }
}
fn internal(context: &str, error: impl std::fmt::Display) -> Fail<AgentsError> {
    Fail::Internal(format!("{context}: {error}"))
}
#[derive(Debug)]
pub(crate) enum PreparationFailure {
    Failed {
        error: Box<Fail<AgentsError>>,
        launch_id: Option<String>,
    },
    Superseded,
    CleanupIncomplete {
        error: Box<Fail<AgentsError>>,
        cleanup: Box<Fail<AgentsError>>,
        launch_id: String,
        terminal_id: String,
    },
}
impl From<Fail<AgentsError>> for PreparationFailure {
    fn from(error: Fail<AgentsError>) -> Self {
        Self::Failed {
            error: Box::new(error),
            launch_id: None,
        }
    }
}
type PreparationResult = std::result::Result<(), PreparationFailure>;
impl AgentsService {
    /// The profile's CLI, found the way the user's terminal finds it, before anything is created.
    /// `None` when shell syntax comes before the program: that command runs as written.
    pub(crate) async fn resolve_tool(
        &self,
        profile: &ToolProfile,
    ) -> Result<Option<ResolvedCommand>> {
        let Some(program) = crate::command_path::program_of(&profile.command) else {
            return Ok(None);
        };
        // systemd gives the daemon the settings env file's PATH, which new panes start with.
        let service_path = std::env::var_os("PATH").unwrap_or_default();
        self.lookups
            .resolve(program, &service_path, &self.shell)
            .await
            .map(Some)
            .ok_or_else(|| {
                AgentsError::ToolMissing {
                    command: program.to_owned(),
                }
                .into()
            })
    }
    /// The file a session loads devbox's connection from: the Claude settings, the opencode
    /// plugin or the pi extension, content-addressed under `agent-hooks/`. Codex takes an
    /// argument instead.
    pub(crate) async fn hook_file(&self, hooks: Hooks) -> Result<Option<String>> {
        let (stem, ext, body) = match hooks {
            // A changed devbox path gets a new file; running sessions keep their old one,
            // including the pre-content-addressed `claude.json`.
            Hooks::Claude => (
                "claude",
                "json",
                crate::hooks::claude_settings(&self.devbox_bin),
            ),
            Hooks::Opencode => (
                "opencode-plugin",
                "ts",
                crate::plugin_event::OPENCODE_PLUGIN.to_owned(),
            ),
            Hooks::Pi => (
                "pi-extension",
                "ts",
                crate::plugin_event::PI_EXTENSION.to_owned(),
            ),
            Hooks::Codex | Hooks::Antigravity | Hooks::None => return Ok(None),
        };
        let _hook_files = self.hook_files.lock().await;
        let dir = self.paths.data_dir.join("agent-hooks");
        let path = tokio::task::spawn_blocking(move || -> std::io::Result<std::path::PathBuf> {
            private_dir(&dir)?;
            crate::artifacts::write_artifact(&dir, stem, ext, &body)
        })
        .await
        .map_err(|e| internal("agent hooks", e))?
        .map_err(|e| internal("agent hooks", e))?;
        Ok(Some(path.to_string_lossy().into_owned()))
    }
    /// The program of profile `id` when its CLI cannot be found the way a start looks for it.
    /// A composite launch checks each of its agents this way before it starts anything.
    pub async fn missing_tool(&self, id: &str) -> Option<String> {
        let profile = crate::profile::resolve(&self.profiles, id)?;
        match self.resolve_tool(&profile).await {
            Err(Fail::Domain(AgentsError::ToolMissing { command })) => Some(command),
            _ => None,
        }
    }
    pub(crate) async fn prepare(
        &self,
        task: &AgentTask,
        profile: &ToolProfile,
        tool: Option<&ResolvedCommand>,
        project: &devbox_projects::Project,
        config: &devbox_projects::trust::SetupSnapshot,
    ) -> PreparationResult {
        // Capture correlation before asynchronous preparation or terminal creation.
        let launch_id = self
            .launch_binding(&task.id)
            .await?
            .launch_id
            .ok_or_else(|| internal("agent launch", "missing launch identity"))?;
        self.prepare_owned(task, profile, tool, project, config, &launch_id)
            .await
            .map_err(|failure| match failure {
                PreparationFailure::Failed { error, .. } => PreparationFailure::Failed {
                    error,
                    launch_id: Some(launch_id),
                },
                other => other,
            })
    }
    async fn prepare_owned(
        &self,
        task: &AgentTask,
        profile: &ToolProfile,
        tool: Option<&ResolvedCommand>,
        project: &devbox_projects::Project,
        config: &devbox_projects::trust::SetupSnapshot,
        launch_id: &str,
    ) -> PreparationResult {
        let repo = Path::new(&project.path);
        if let (Some(path), Some(branch)) = (&task.worktree_path, &task.branch) {
            if let Err(error) =
                devbox_git::mutate::worktree_add(repo, Path::new(path), branch, &task.base_branch)
                    .await
            {
                if let devbox_git::GitError::WorktreeAddPartial {
                    branch: observed_branch,
                    path: observed_path,
                    path_exists,
                    branch_exists,
                    worktree_registered,
                    ..
                } = &error
                    && observed_branch == branch
                    && observed_path == path
                {
                    self.record_resources(
                        &task.id,
                        crate::tracker::Resources::Partial {
                            path_exists: *path_exists,
                            branch_exists: *branch_exists,
                            worktree_registered: *worktree_registered,
                        },
                    )
                    .await?;
                }
                return Err(crate::model::git_failure(error).into());
            }
            self.record_resources(&task.id, crate::tracker::Resources::Owned)
                .await?;
            devbox_projects::config::copy_files(repo, Path::new(path), config.copy())
                .map_err(|error| crate::copy_error::copy_failure(repo, Path::new(path), error))?;
        }
        let agents_dir = self.paths.data_dir.join("agents");
        private_dir(&agents_dir).map_err(|e| internal("agent data directory", e))?;
        let data = agents_dir.join(&task.id);
        // create_dir is the task's ownership reservation. Never accept an existing foreign directory.
        std::fs::create_dir(&data).map_err(|e| internal("reserve agent data", e))?;
        private_dir(&data).map_err(|e| internal("agent data permissions", e))?;
        let prompt = data.join("prompt.md");
        let script = data.join("start.sh");
        private_file(&prompt, &prompt_text(profile.hooks, &task.prompt), false)
            .map_err(|e| internal("agent prompt", e))?;
        let phase = self.phase_path(task, launch_id);
        private_file(&phase, "starting\n", false).map_err(|e| internal("agent phase", e))?;
        let hook_file = self.connection(task, profile, true).await?;
        let plan = crate::start::StartPlan {
            devbox: self.devbox_bin.clone(),
            instance: self.paths.instance.as_str().into(),
            agent_id: task.id.clone(),
            launch_id: launch_id.to_owned(),
            phase_file: phase.to_string_lossy().into_owned(),
            port: task.port,
            workdir: task.workdir.clone(),
            setup: config.setup().to_vec(),
            tool_command: profile.command.clone(),
            tool_dir: tool.and_then(ResolvedCommand::dir).map(Into::into),
            hooks: profile.hooks,
            hook_file,
            prompt_file: Some(prompt.to_string_lossy().into_owned()),
            prompt_arg: crate::prompt_arg::for_launch(profile, &task.prompt),
            resume_session: None,
            session_id: task.session_id.clone(),
            use_scope: self.use_scope,
        };
        private_file(&script, &crate::start::render_start_script(&plan), true)
            .map_err(|e| internal("agent start script", e))?;
        let env = vec![
            ("DEVBOX_BIN".into(), self.devbox_bin.clone()),
            ("DEVBOX_AGENT_ID".into(), task.id.clone()),
            (
                "DEVBOX_INSTANCE".into(),
                self.paths.instance.as_str().into(),
            ),
            ("DEVBOX_PORT".into(), task.port.to_string()),
            (
                "DEVBOX_PROMPT_FILE".into(),
                prompt.to_string_lossy().into_owned(),
            ),
        ];
        // Keep the exact fresh identity even if tmux replies ambiguously or DB publication fails.
        let terminal_uuid = uuid::Uuid::new_v4();
        let terminal_id = format!("t{}", terminal_uuid.simple());
        let launched = self
            .terminal
            .create_internal_with_id(
                (devbox_terminal::SessionKind::Agent, terminal_uuid),
                Some(task.project_id.clone()),
                task.workdir.clone().into(),
                task.title.clone(),
                format!("bash {}", crate::plan::sh_quote(&script.to_string_lossy())),
                &env,
            )
            .await;
        // Do not hold this lock during creation: synchronous setup hooks need it.
        let _guard = self.actions.lock().await;
        let error = match launched {
            Err(error) => internal("agent terminal", format!("{error:?}")),
            Ok(session) => {
                let key = task.id.clone();
                let generation = launch_id.to_owned();
                let hub = self.hub.clone();
                let published = self
                    .db
                    .write_checked_with_commit(
                        move |tx| {
                            let Some(mut current) = crate::store::get(tx, &key)? else {
                                return Ok(Err(()));
                            };
                            let Some(binding) = crate::store::binding(tx, &key)? else {
                                return Ok(Err(()));
                            };
                            if binding.launch_id.as_deref() != Some(&generation)
                                || current.state == crate::state::AgentState::Closed
                            {
                                return Ok(Err(()));
                            }
                            current.terminal_id = Some(session.id);
                            current.updated_ms = now_ms();
                            crate::store::put(tx, &current)?;
                            Ok(Ok(current))
                        },
                        move |current, rev| changed(&hub, current, rev, false),
                    )
                    .await;
                match published {
                    Ok(Ok(_)) => return Ok(()),
                    Ok(Err(())) => internal("agent terminal binding", "launch superseded"),
                    Err(error) => internal("agent terminal binding", error),
                }
            }
        };
        let current = self.launch_binding(&task.id).await;
        let same_generation = current
            .as_ref()
            .is_ok_and(|b| b.launch_id.as_deref() == Some(launch_id));
        let cleanup = if same_generation {
            let mut owned = task.clone();
            owned.terminal_id = Some(terminal_id.clone());
            self.quiesce(&owned).await
        } else {
            // The task's scope name may already belong to a newer launch. Only the old UUID is safe.
            self.terminal
                .close_internal(&terminal_id)
                .await
                .map(|_| ())
                .map_err(|e| internal("close superseded preparation terminal", format!("{e:?}")))
        };
        if let Err(cleanup) = cleanup {
            return Err(PreparationFailure::CleanupIncomplete {
                error: Box::new(error),
                cleanup: Box::new(cleanup),
                launch_id: launch_id.into(),
                terminal_id,
            });
        }
        match current {
            Err(cleanup) => Err(PreparationFailure::CleanupIncomplete {
                error: Box::new(error),
                cleanup: Box::new(cleanup),
                launch_id: launch_id.into(),
                terminal_id,
            }),
            Ok(_) if !same_generation => Err(PreparationFailure::Superseded),
            Ok(_) => Err(error.into()),
        }
    }
    pub(crate) async fn record_resources(
        &self,
        id: &str,
        resources: crate::tracker::Resources,
    ) -> Result<()> {
        let id = id.to_owned();
        self.db
            .write(move |tx| {
                let mut binding =
                    crate::store::binding(tx, &id)?.ok_or(rusqlite::Error::QueryReturnedNoRows)?;
                binding.resources = resources;
                crate::store::put_binding(tx, &id, &binding)
            })
            .await
            .map_err(|e| internal("record agent resources", e))?;
        Ok(())
    }
    pub(crate) async fn reconcile_resources(&self, task: &AgentTask) -> Result<()> {
        let (Some(path), Some(branch)) = (&task.worktree_path, &task.branch) else {
            return Ok(());
        };
        let Some(project) = self
            .projects
            .get(&task.project_id)
            .await
            .map_err(|e| internal("reconcile project", format!("{e:?}")))?
        else {
            return Ok(());
        };
        // Creation reserved an absent deterministic path/ref. Inspect exactly those resources;
        // never remove partial hook-written files or infer rollback from a process error.
        let path_exists = std::fs::symlink_metadata(path).is_ok();
        let branch_exists = devbox_git::branches(Path::new(&project.path))
            .await
            .ok()
            .map(|refs| refs.iter().any(|r| r == branch));
        let records = devbox_git::run::output(
            Path::new(&project.path),
            &["worktree", "list", "--porcelain", "-z"],
        )
        .await
        .ok()
        .and_then(|(code, out, _)| (code == 0).then_some(out));
        let registered = records.as_ref().map(|out| {
            out.split_terminator('\0')
                .any(|field| field == format!("worktree {path}"))
        });
        // Owned stays owned only while its directory, its branch and that directory's
        // registration on that branch are all exactly there, so cleanup can remove them.
        let exact = std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
            && branch_exists == Some(true)
            && records.as_ref().is_some_and(|out| {
                out.split("\0\0").any(|record| {
                    let fields: Vec<_> = record.split('\0').collect();
                    fields.first() == Some(&format!("worktree {path}").as_str())
                        && fields.contains(&format!("branch refs/heads/{branch}").as_str())
                })
            });
        let observed = crate::tracker::Resources::Partial {
            path_exists,
            branch_exists,
            worktree_registered: registered,
        };
        let id = task.id.clone();
        self.db
            .write(move |tx| {
                let mut binding =
                    crate::store::binding(tx, &id)?.ok_or(rusqlite::Error::QueryReturnedNoRows)?;
                if exact && binding.resources == crate::tracker::Resources::Owned {
                    return Ok(());
                }
                binding.resources = observed;
                crate::store::put_binding(tx, &id, &binding)
            })
            .await
            .map_err(|e| internal("record agent resources", e))?;
        if !path_exists && branch_exists == Some(false) && registered == Some(false) {
            self.remove_agy_hooks(task);
            self.update(&task.id, move |t| {
                t.branch = None;
                t.worktree_path = None;
                t.workdir = project.path;
                t.updated_ms = now_ms();
                true
            })
            .await?;
        }
        Ok(())
    }
    pub(crate) async fn preparation_failed(
        &self,
        id: &str,
        failure: &PreparationFailure,
    ) -> Result<()> {
        let (error, generation) = match failure {
            PreparationFailure::Failed {
                error,
                launch_id: Some(generation),
            } => (error, generation.clone()),
            PreparationFailure::CleanupIncomplete {
                error,
                cleanup,
                launch_id,
                terminal_id,
            } => {
                tracing::error!(?error, ?cleanup, agent=id, launch=%launch_id, terminal=%terminal_id, "preparation cleanup incomplete; retained possibly live generation");
                return Ok(());
            }
            // Without a captured generation no failure may overwrite a current launch.
            _ => return Ok(()),
        };
        let _guard = self.actions.lock().await;
        let (reason, attention_message) = match error.as_ref() {
            Fail::Domain(AgentsError::WorktreeAddPartial { .. }) => {
                ("worktree_add_partial".to_owned(), None)
            }
            Fail::Domain(AgentsError::BranchExists { .. }) => ("branch_exists".to_owned(), None),
            Fail::Domain(AgentsError::CopyFailed { path, reason }) => (
                crate::copy_error::copy_failed_reason(path.as_deref(), reason),
                Some(crate::copy_error::copy_failed_notice(
                    path.as_deref(),
                    reason,
                )),
            ),
            _ => ("preparation_failed".to_owned(), None),
        };
        let task = self.get(id).await?;
        let key = id.to_owned();
        let resources = self
            .db
            .read(move |tx| crate::store::binding(tx, &key))
            .await
            .map_err(|e| internal("read resource ownership", e))?
            .map(|b| b.resources)
            .unwrap_or_default();
        let clear =
            matches!(resources, crate::tracker::Resources::Planned) && task.worktree_path.is_some();
        let repo_path = if clear {
            self.projects
                .get(&task.project_id)
                .await
                .map_err(|e| internal("failure project", format!("{e:?}")))?
                .map(|p| p.path)
        } else {
            None
        };
        let id = id.to_owned();
        let hub = self.hub.clone();
        let _ = self
            .db
            .write_checked_with_commit(
                move |tx| {
                    let Some(mut task) = crate::store::get(tx, &id)? else {
                        return Ok(Err(()));
                    };
                    let Some(binding) = crate::store::binding(tx, &id)? else {
                        return Ok(Err(()));
                    };
                    if binding.launch_id.as_deref() != Some(&generation)
                        || task.state == crate::state::AgentState::Closed
                    {
                        return Ok(Err(()));
                    }
                    let previous = task.state;
                    let queued = crate::first_instruction::is_queued(&task);
                    let event = if task.state == crate::state::AgentState::Preparing {
                        AgentEvent::SetupFailed { code: -1 }
                    } else {
                        AgentEvent::Exited { code: -1 }
                    };
                    let updated = apply_event(&mut task, &event, now_ms());
                    if updated {
                        task.terminal_id = None;
                        task.reason = Some(reason.clone());
                        if let Some(attention) = &mut task.attention {
                            attention.message = attention_message.unwrap_or(reason);
                        }
                        if clear {
                            task.branch = None;
                            task.worktree_path = None;
                            if let Some(repo) = repo_path {
                                task.workdir = repo;
                            }
                        }
                    }
                    if !updated {
                        return Ok(Err(()));
                    }
                    crate::store::put(tx, &task)?;
                    Ok(Ok((task, previous, queued)))
                },
                move |(task, previous, queued), rev| {
                    crate::first_instruction::log_ended(*queued, task);
                    changed(&hub, task, rev, task.state != *previous)
                },
            )
            .await
            .map_err(|e| internal("record preparation failure", e))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prompt_starting_with_at_sign_is_prefixed_for_pi_only() {
        let prompts = [
            "@notes.md fix it",
            "@",
            "-x",
            "--",
            "--model=unrequested",
            "quotes '\" $HOME $(touch injected) `touch ticked` \\ end",
            "한국어 --option\n두 번째 줄",
            "",
            " @spaced",
            "see @notes.md",
        ];
        // Claude, Codex and opencode get the prompt byte for byte.
        for hooks in [Hooks::Claude, Hooks::Codex, Hooks::Opencode, Hooks::None] {
            for prompt in prompts {
                assert_eq!(prompt_text(hooks, prompt), prompt, "{hooks:?} {prompt:?}");
            }
        }
        // pi would attach `@…` as a file: one leading space keeps it the message.
        for prompt in prompts {
            let expected = match prompt.strip_prefix('@') {
                Some(_) => format!(" {prompt}"),
                None => prompt.to_owned(),
            };
            assert_eq!(prompt_text(Hooks::Pi, prompt), expected, "{prompt:?}");
        }
    }
}
