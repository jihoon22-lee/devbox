//! Resolve a single app-selected owner before handing the observation to the Linux reader.
use super::state::Services;
use devbox_agents::{AgentResourceTarget, AgentsError};
use devbox_observe::{
    ObserveError, ResourceAccounting, ResourceOwner, TaskResourceKind, TaskResources,
    TaskResourcesQuery,
};
use devbox_protocol::Fail;
use devbox_runtime::{RunId, RuntimeError};
use devbox_terminal::{SessionKind, TerminalError};
use std::{sync::Arc, time::Duration};

type Result<T> = std::result::Result<T, Fail<ObserveError>>;

// Also bound tmux and agent ownership lookups, which run before the shared proc reader.
static READERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

fn current_run(id: &str, unit: &str, paths: &devbox_core::Paths) -> bool {
    devbox_runtime::exit_record::validate_identity(id).is_ok()
        && devbox_runtime::launch::unit_name(id, paths) == unit
}

async fn resolve(s: &Services, p: &TaskResourcesQuery) -> Result<ResourceOwner> {
    use ResourceOwner::{Inactive, Unavailable};
    let id = &p.id;
    match p.kind {
        TaskResourceKind::Agent => match s.agents.resource_target(id).await {
            Ok(AgentResourceTarget::Scope {
                unit,
                control_group,
                invocation,
                cpu_ns,
                memory_bytes,
            }) => Ok(ResourceOwner::Scope(ResourceAccounting {
                unit,
                control_group,
                invocation,
                cpu_ns,
                memory_bytes,
            })),
            Ok(AgentResourceTarget::Inactive) => Ok(Inactive),
            Ok(AgentResourceTarget::Unavailable) => Ok(Unavailable),
            Err(Fail::Domain(AgentsError::NotFound { .. })) => {
                Err(ObserveError::StateChanged.into())
            }
            Err(_) => Err(ObserveError::SourceUnavailable.into()),
        },
        TaskResourceKind::Run => {
            let detail = s
                .runs
                .get(RunId { run_id: id.clone() })
                .await
                .map_err(|e| match e {
                    Fail::Domain(RuntimeError::RunNotFound { .. }) => ObserveError::RunNotFound,
                    _ => ObserveError::SourceUnavailable,
                })?;
            let run = detail.run;
            if run.id != *id || !current_run(id, &run.unit, &s.paths) {
                return Err(ObserveError::StateChanged.into());
            }
            if !run.state.is_live() {
                return Ok(Inactive);
            }
            // The WSL relay for a Windows command cannot account for the command's workload.
            if run.windows.is_some() || detail.cwd.is_none() {
                return Ok(Unavailable);
            }
            Ok(match run.attempt_id {
                Some(attempt) => ResourceOwner::Run {
                    unit: run.unit,
                    attempt,
                },
                None => Unavailable,
            })
        }
        TaskResourceKind::Terminal => {
            match s.terminal.resource_pane(id, SessionKind::Shell).await {
                Ok(Some(pane)) => {
                    let terminal = s.terminal.clone();
                    let id = id.clone();
                    Ok(ResourceOwner::Session {
                        pane_pid: pane.0,
                        confirm: Box::pin(async move {
                            matches!(terminal.resource_pane(&id,SessionKind::Shell).await,Ok(Some(current)) if current==pane)
                        }),
                    })
                }
                Ok(None) => Ok(Inactive),
                Err(Fail::Domain(TerminalError::NotFound { .. })) => {
                    Err(ObserveError::StateChanged.into())
                }
                Err(_) => Ok(Unavailable),
            }
        }
        TaskResourceKind::Unit => Ok(ResourceOwner::UserUnit {
            directory: s.paths.xdg_config_home.join("systemd/user"),
        }),
    }
}

pub(super) async fn read(s: Arc<Services>, p: TaskResourcesQuery) -> Result<TaskResources> {
    if p.id.trim().is_empty() || p.id.len() > 256 || p.id.chars().any(char::is_control) {
        return Err(ObserveError::InvalidInput.into());
    }
    let _permit = tokio::time::timeout(Duration::from_secs(2), READERS.acquire())
        .await
        .map_err(|_| ObserveError::SourceUnavailable)?
        .map_err(|_| ObserveError::SourceUnavailable)?;
    let owner = tokio::time::timeout(Duration::from_secs(3), resolve(&s, &p))
        .await
        .map_err(|_| ObserveError::SourceUnavailable)??;
    s.observe.task_resources(p, owner).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn task_resources_reject_missing_owners_before_a_host_lookup() {
        let home = tempfile::tempdir().expect("owned fixture");
        let s = crate::build_services_for_test(home.path());
        let unit = devbox_runtime::launch::unit_name("r1", &s.paths);
        assert!(current_run("r1", &unit, &s.paths));
        assert!(!current_run("r1", "devbox-other-run-r1.service", &s.paths));
        for kind in [
            TaskResourceKind::Agent,
            TaskResourceKind::Run,
            TaskResourceKind::Terminal,
        ] {
            let query = TaskResourcesQuery {
                kind,
                id: "absent".into(),
            };
            assert!(resolve(&s, &query).await.is_err());
        }
    }
}
