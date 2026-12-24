use crate::{
    chat::fault::Fault,
    model::*,
    resources::list_scopes,
    service::{AgentsService, Result, now_ms},
    state::AgentState,
};
use devbox_core::agent_scope::AgentScope;
use devbox_protocol::{Fail, Internal};
use std::{path::Path, time::Duration};

/// One process scope of a task.
pub(crate) struct TaskScope {
    pub unit: String,
    pub generation: Option<u32>,
    /// Any state but `inactive` and `failed`.
    pub alive: bool,
}

impl AgentsService {
    /// Ends everything of a task. The caller has the lock of the actions, and holds an open
    /// conversation.
    pub(crate) async fn quiesce(&self, task: &AgentTask) -> Result<()> {
        if task.mode == AgentMode::Chat {
            // A closed one has no tool any more, only what its tools left.
            let open = task.state != AgentState::Closed;
            if open {
                self.chats.stop(&task.id).await?;
            }
            self.end_processes(&task.id).await?;
            if open {
                self.reached(Fault::CloseStopped);
            }
            return Ok(());
        }
        if let Some(session) = &task.terminal_id {
            self.terminal.close_internal(session).await.map_err(|e| {
                devbox_protocol::Fail::Internal(format!("close owned agent terminal: {e:?}"))
            })?;
        }
        self.stop_scopes(&task.id).await
    }
    /// Every scope of task `id`: the one without a number first, then by number.
    pub(crate) async fn task_scopes(&self, id: &str) -> Result<Vec<TaskScope>> {
        if !self.use_scope {
            return Ok(vec![]);
        }
        let instance = self.paths.instance.as_str();
        let pattern = AgentScope::pattern(instance, id);
        let mut scopes: Vec<_> = list_scopes("systemctl".as_ref(), &pattern, COMMAND_TIMEOUT)
            .await
            .internal("list agent scopes")?
            .into_iter()
            .filter(|listed| listed.scope.instance == instance && listed.scope.id == id)
            .map(|listed| TaskScope {
                alive: listed.alive(),
                unit: listed.unit,
                generation: listed.scope.generation,
            })
            .collect();
        scopes.sort_by_key(|scope| scope.generation);
        Ok(scopes)
    }
    /// Stops every live scope of task `id`, checks that none is left alive and clears the names
    /// left as failed.
    pub(crate) async fn stop_scopes(&self, id: &str) -> Result<()> {
        self.stop_listed(id, |_| true).await
    }
    /// The same for the scope of one launch only: what other launches left keeps running.
    pub async fn stop_scope(&self, id: &str, generation: u32) -> Result<()> {
        let unit = AgentScope::unit(self.paths.instance.as_str(), id, generation);
        self.stop_listed(id, |scope| scope.unit == unit).await
    }
    async fn stop_listed(&self, id: &str, wanted: impl Fn(&TaskScope) -> bool) -> Result<()> {
        let mut scopes = self.task_scopes(id).await?;
        scopes.retain(&wanted);
        let mut stop = vec!["--user", "stop"];
        stop.extend(scopes.iter().filter(|s| s.alive).map(|s| s.unit.as_str()));
        if stop.len() > 2 {
            // The list decides, not the exit code: a scope that ended by itself meanwhile is not
            // loaded anymore, and `stop` fails for its name.
            let stopped = bounded_command("systemctl", &stop, None).await;
            scopes = self.task_scopes(id).await?;
            scopes.retain(&wanted);
            if scopes.iter().any(|s| s.alive) {
                stopped?;
                return Err(Fail::Internal(
                    "agent scope is still alive after stop".into(),
                ));
            }
        }
        // A scope that ended by SIGKILL stays loaded as failed. It is not alive, and clearing its
        // name is only tidying up.
        let mut reset = vec!["--user", "reset-failed"];
        reset.extend(scopes.iter().filter(|s| !s.alive).map(|s| s.unit.as_str()));
        if reset.len() > 2
            && let Err(error) = bounded_command("systemctl", &reset, None).await
        {
            tracing::debug!(?error, agent = id, "failed agent scopes not cleared");
        }
        Ok(())
    }
    pub(crate) async fn teardown_commands(
        &self,
        task: &AgentTask,
        config: &Option<devbox_projects::trust::AuthorizedConfig>,
    ) -> Result<()> {
        let Some(config) = config else {
            return Ok(());
        };
        if config.project_id() != task.owner_project()? {
            return Err(AgentsError::UnsafeWorktree.into());
        }
        crate::limits::teardown_commands(&config.config().agent.teardown)?;
        for (position, command) in config.config().agent.teardown.iter().enumerate() {
            let ended = bounded_command_for(
                "bash",
                &["-lc", command],
                Some(Path::new(&task.workdir)),
                COMMAND_TIMEOUT,
            )
            .await?;
            let exit_code = match ended {
                Ended::Success => continue,
                Ended::Exit(status) => status.code(),
                Ended::TimedOut => None,
            };
            let index = u32::try_from(position + 1)
                .map_err(|_| Fail::Internal("teardown position overflow".into()))?;
            // The command's text can name paths or secrets: the log has where it is and how it
            // ended, as the error does.
            tracing::warn!(agent = %task.id, index, ?ended, "teardown command failed");
            return Err(AgentsError::TeardownFailed { index, exit_code }.into());
        }
        Ok(())
    }

    pub(crate) async fn authorize_teardown(
        &self,
        task: &AgentTask,
        project: &devbox_projects::Project,
    ) -> Result<Option<devbox_projects::trust::AuthorizedConfig>> {
        let snapshot = self
            .projects
            .teardown_snapshot(task.owner_project()?)
            .await
            .map_err(project_trust_failure)?;
        if snapshot
            .as_ref()
            .is_some_and(|s| s.canonical_path() != project.path)
        {
            return Err(AgentsError::UnsafeWorktree.into());
        }
        if let Some(snapshot) = &snapshot {
            crate::limits::teardown_commands(&snapshot.config().agent.teardown)?;
        }
        Ok(snapshot)
    }
    pub(crate) async fn record_cleanup_error(&self, id: &str, error: &Fail<AgentsError>) {
        // A domain error's detail can name files or the folder: the log has its code only.
        match error {
            Fail::Domain(code) => {
                tracing::error!(%code, agent = id, "closed task cleanup retained resources")
            }
            Fail::Internal(_) => {
                tracing::error!(?error, agent = id, "closed task cleanup retained resources")
            }
        }
        // Domain errors contain safe details; process causes remain in diagnostics/logs.
        let message = match error {
            Fail::Domain(error) => {
                serde_json::to_string(error).unwrap_or_else(|_| "agents.cleanup_failed".into())
            }
            Fail::Internal(_) => {
                "정리 중 오류가 발생했습니다. 작업 폴더와 브랜치를 확인해 주세요".into()
            }
        };
        let _ = self
            .update(id, move |t| {
                t.cleanup_error = Some(message);
                t.updated_ms = now_ms();
                true
            })
            .await;
    }
    /// Merge/PR callers have already stopped the owned terminal/scope before mutation.
    pub(crate) async fn cleanup_closed_after_quiesce(
        &self,
        id: &str,
        snapshot: &Option<devbox_projects::trust::AuthorizedConfig>,
    ) {
        if let Err(error) = self.cleanup_closed_inner(id, snapshot).await {
            self.record_cleanup_error(id, &error).await;
        }
    }
    async fn cleanup_closed_inner(
        &self,
        id: &str,
        snapshot: &Option<devbox_projects::trust::AuthorizedConfig>,
    ) -> Result<()> {
        let task = self.get(id).await?;
        let (project, wt, branch) = self.owned_worktree(&task).await?;
        let repo = Path::new(&project.path);
        if snapshot.as_ref().is_some_and(|s| {
            task.owner_project().ok() != Some(s.project_id()) || s.canonical_path() != project.path
        }) {
            return Err(AgentsError::UnsafeWorktree.into());
        }
        self.require_unused_folder(&task, &wt).await?;
        // Do not stop a second time; only optional teardown and Git removal remain.
        self.cleanup_teardown(&task, &wt, snapshot).await?;
        self.owned_worktree(&task).await?;
        if task.closed_head_oid.as_deref()
            != Some(
                devbox_git::run::resolve(&wt, "HEAD")
                    .await
                    .map_err(git_failure)?
                    .as_str(),
            )
        {
            return Err(AgentsError::UnsafeWorktree.into());
        }
        if devbox_git::current_branch(&wt)
            .await
            .map_err(git_failure)?
            .as_deref()
            != Some(&branch)
        {
            return Err(AgentsError::UnsafeWorktree.into());
        }
        self.verify_cleanup_folder(&wt).await?;
        self.require_unused_folder(&task, &wt).await?;
        devbox_git::mutate::worktree_remove(repo, &wt, false)
            .await
            .map_err(git_failure)?;
        self.remove_agy_hooks(&task);
        devbox_git::mutate::delete_branch_at(
            repo,
            &branch,
            task.closed_head_oid
                .as_deref()
                .ok_or(AgentsError::UnsafeWorktree)?,
        )
        .await
        .map_err(git_failure)?;
        self.record_cleaned(id).await
    }
    /// A closed task's last resource is gone: release its reservation and drop the note of what
    /// cleanup left behind. Automatic cleanup and the cleanup list both end here, for that one
    /// task. Callers reach it only after the work folder and the branch are removed, so a failed
    /// or partial cleanup keeps the note.
    pub(crate) async fn record_cleaned(&self, id: &str) -> Result<()> {
        self.record_resources(id, crate::tracker::Resources::Planned)
            .await?;
        self.update(id, |task| {
            if task.cleanup_error.take().is_none() {
                return false;
            }
            task.updated_ms = now_ms();
            true
        })
        .await?;
        Ok(())
    }
}
const COMMAND_TIMEOUT: Duration = Duration::from_secs(60);
/// How a command devbox ran for an owned task ended, once it ran.
#[derive(Debug, Clone, Copy)]
enum Ended {
    Success,
    Exit(std::process::ExitStatus),
    TimedOut,
}
/// Commands run only for an explicitly owned task. Timeout kills and reaps our process group.
async fn bounded_command(program: &str, args: &[&str], cwd: Option<&Path>) -> Result<()> {
    match bounded_command_for(program, args, cwd, COMMAND_TIMEOUT).await? {
        Ended::Success => Ok(()),
        Ended::Exit(status) => Err(Fail::Internal(format!("agent cleanup exit: {status}"))),
        Ended::TimedOut => Err(Fail::Internal("agent cleanup timed out".into())),
    }
}
#[cfg(unix)]
struct OwnedGroup(u32);
#[cfg(unix)]
impl Drop for OwnedGroup {
    fn drop(&mut self) {
        let _ = nix::sys::signal::killpg(
            nix::unistd::Pid::from_raw(self.0 as i32),
            nix::sys::signal::Signal::SIGKILL,
        );
    }
}
async fn bounded_command_for(
    program: &str,
    args: &[&str],
    cwd: Option<&Path>,
    timeout: Duration,
) -> Result<Ended> {
    let mut command = tokio::process::Command::new(program);
    command
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    #[cfg(unix)]
    command.process_group(0);
    let mut child = command.spawn().internal("spawn agent cleanup")?;
    #[cfg(unix)]
    let _group = child.id().map(OwnedGroup);
    let result = tokio::time::timeout(timeout, child.wait()).await;
    match result {
        Ok(Ok(status)) if status.success() => Ok(Ended::Success),
        Ok(Ok(status)) => Ok(Ended::Exit(status)),
        Ok(Err(error)) => Err(Fail::Internal(format!("agent cleanup wait: {error}"))),
        Err(_) => {
            #[cfg(unix)]
            if let Some(id) = child.id()
                && let Err(error) = nix::sys::signal::killpg(
                    nix::unistd::Pid::from_raw(id as i32),
                    nix::sys::signal::Signal::SIGKILL,
                )
                && error != nix::errno::Errno::ESRCH
            {
                tracing::error!(?error, "kill timed out cleanup group failed");
            }
            child
                .kill()
                .await
                .internal("kill timed out cleanup child")?;
            child
                .wait()
                .await
                .internal("reap timed out cleanup child")?;
            Ok(Ended::TimedOut)
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[test]
    fn the_teardown_limit_is_the_one_the_app_names() {
        // `teardownFailed` in app/src/rpc/agentMessages.ts says a teardown without an exit code was
        // stopped at this limit or killed: change both together.
        assert_eq!(COMMAND_TIMEOUT, Duration::from_secs(60));
    }
    #[tokio::test]
    async fn teardown_timeout_kills_owned_descendants_and_reaps_the_shell() {
        let root = tempfile::tempdir().expect("owned fixture");
        let result = bounded_command_for(
            "bash",
            &["-c", "(sleep .2; printf leaked > sentinel) & wait"],
            Some(root.path()),
            Duration::from_millis(30),
        )
        .await;
        assert!(matches!(result, Ok(Ended::TimedOut)), "{result:?}");
        tokio::time::sleep(Duration::from_millis(250)).await;
        assert!(!root.path().join("sentinel").exists());
    }
}
