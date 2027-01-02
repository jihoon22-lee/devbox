use crate::{exit_record::now_ms, run_store::StoredRun, *};
use devbox_core::{Paths, systemd::Systemd};
use devbox_protocol::{Fail, Internal};
use std::{future::Future, pin::Pin, sync::Arc, time::Duration};
use tokio::sync::{Mutex, OwnedMutexGuard};

pub struct StartedRun {
    pub id: String,
    pub kind: RunKind,
}
pub struct ReadyCheck {
    pub unit: String,
    pub pid: Option<u32>,
    pub ports: Vec<u16>,
}
pub type Readiness =
    Arc<dyn Fn(ReadyCheck) -> Pin<Box<dyn Future<Output = bool> + Send>> + Send + Sync>;
pub type WorktreeResolver = Arc<
    dyn Fn(String, String) -> Pin<Box<dyn Future<Output = R<WorktreeLocation>> + Send>>
        + Send
        + Sync,
>;
pub struct WorktreeLocation {
    pub path: String,
    pub port: u16,
}
pub type WindowsObservation = Arc<
    dyn Fn(
            devbox_protocol::windows::ObservationAssigned,
        )
            -> Pin<Box<dyn Future<Output = devbox_protocol::windows::ObservationState> + Send>>
        + Send
        + Sync,
>;
pub type WindowsPaths = Arc<
    dyn Fn(
            Vec<String>,
        )
            -> Pin<Box<dyn Future<Output = devbox_protocol::windows::PathObservation> + Send>>
        + Send
        + Sync,
>;
#[derive(Clone)]
pub struct ExecutionConfig {
    pub paths: Paths,
    pub executable: std::path::PathBuf,
    pub slice: Option<String>,
    pub readiness: Readiness,
    pub worktree: Option<WorktreeResolver>,
    pub windows_root: Option<String>,
    pub windows_config_invalid: Option<String>, // why `[windows]` did not load
    pub windows_owner: String,
    pub windows_observation: WindowsObservation,
    pub windows_holder: crate::WindowsHolder,
    pub windows_paths: WindowsPaths,
    pub windows_listeners: crate::WindowsListeners,
    #[cfg(test)]
    pub(crate) windows_publish_hook: Option<Arc<dyn Fn() + Send + Sync>>,
    pub windows_interop: std::path::PathBuf,
}
impl ExecutionConfig {
    pub fn new(paths: Paths) -> Self {
        let distro = std::env::var("WSL_DISTRO_NAME")
            .ok()
            .or_else(|| std::fs::read_to_string("/etc/machine-id").ok())
            .unwrap_or_else(|| "unidentified-linux".into());
        let windows_owner = format!(
            "{}|{}|{}|{}",
            paths.instance.as_str(),
            paths.instance.channel().config().storage_name,
            distro.trim(),
            paths.data_dir.display()
        );
        Self {
            paths,
            executable: std::env::current_exe().expect("running executable"),
            slice: None,
            readiness: Arc::new(|check| Box::pin(async move { check.ports.is_empty() })),
            worktree: None,
            windows_root: None,
            windows_config_invalid: None,
            windows_owner,
            windows_observation: crate::windows_observation::unavailable_observation(),
            windows_holder: crate::windows_observation::unavailable_holder(),
            windows_paths: Arc::new(|_| {
                Box::pin(async { devbox_protocol::windows::PathObservation::Unavailable })
            }),
            windows_listeners: crate::windows_ready::unavailable_listeners(),
            #[cfg(test)]
            windows_publish_hook: None,
            windows_interop: devbox_secrets::keystore::POWERSHELL.into(),
        }
    }
}
impl RuntimeService {
    pub fn with_execution(mut self, execution: ExecutionConfig) -> Self {
        self.execution = Some(execution);
        self
    }
    pub(crate) fn execution(&self) -> R<&ExecutionConfig> {
        self.execution
            .as_ref()
            .ok_or_else(|| Fail::Internal("execution runtime is not configured".into()))
    }
    pub(crate) async fn run_lock(&self, id: &str) -> OwnedMutexGuard<()> {
        self.run_gate(id).lock_owned().await
    }
    pub(crate) fn run_gate(&self, id: &str) -> Arc<Mutex<()>> {
        let mut locks = self.run_locks.lock().expect("run locks");
        locks.retain(|_, lock| lock.strong_count() > 0);
        if let Some(lock) = locks.get(id).and_then(std::sync::Weak::upgrade) {
            lock
        } else {
            let lock = Arc::new(Mutex::new(()));
            locks.insert(id.into(), Arc::downgrade(&lock));
            lock
        }
    }
    pub async fn start(&self, p: StartRun) -> R<Run> {
        let prepared = self.authorize_run_graph(&p).await?;
        self.start_prepared_graph(prepared).await
    }
    pub async fn start_prepared_graph(&self, prepared: PreparedGraph) -> R<Run> {
        self.start_graph(prepared, None, None, &mut Vec::new(), &mut None)
            .await
    }
    pub async fn start_prepared_graph_reporting(
        &self,
        mut prepared: PreparedGraph,
        started: &mut Vec<StartedRun>,
    ) -> R<Run> {
        prepared.origin = crate::evidence_model::RunOrigin::Launch;
        self.start_graph(prepared, None, None, started, &mut None)
            .await
    }
    pub(crate) async fn start_scheduled(
        &self,
        mut prepared: PreparedGraph,
        current: &mut Option<String>,
    ) -> R<Run> {
        prepared.origin = crate::evidence_model::RunOrigin::Schedule;
        self.start_graph(prepared, None, None, &mut Vec::new(), current)
            .await
    }
    fn check_starting(&self) -> R<()> {
        if self.stopping.is_cancelled() {
            return Err(Fail::Internal(
                "execution coordination stopped for daemon shutdown".into(),
            ));
        }
        Ok(())
    }
    pub(crate) async fn coordinate<T>(&self, wait: impl Future<Output = T>) -> R<T> {
        tokio::select! {
            biased;
            _ = self.stopping.cancelled() => {
                self.check_starting()?;
                unreachable!("shutdown token is cancelled")
            }
            result = wait => Ok(result),
        }
    }
    pub(crate) async fn wait_ready(&self, mut run: Run, service: &ServiceDef) -> R<Run> {
        let execution = self.execution()?;
        let until =
            tokio::time::Instant::now() + Duration::from_secs(service.ready_timeout_sec.into());
        loop {
            self.check_starting()?;
            if !run.state.is_live() {
                // A directly requested short-lived service still returns its observable result.
                return Ok(run);
            }
            if tokio::time::Instant::now() >= until {
                return Err(RuntimeError::NotReady {
                    id: service.id.clone(),
                    run_id: run.id.clone(),
                    attempt_id: run.attempt_id.clone(),
                }
                .into());
            }
            let ready = if service.target == RunTarget::Windows {
                service.ports_hint.is_empty() || run.ready
            } else {
                self.coordinate(tokio::time::timeout_at(
                    until,
                    (execution.readiness)(ReadyCheck {
                        unit: run.unit.clone(),
                        pid: run.pid,
                        ports: service.ports_hint.clone(),
                    }),
                ))
                .await?
                .map_err(|_| RuntimeError::NotReady {
                    id: service.id.clone(),
                    run_id: run.id.clone(),
                    attempt_id: run.attempt_id.clone(),
                })?
            };
            // timeout_at may poll an immediately-ready future before its expired timer.
            if tokio::time::Instant::now() >= until {
                return Err(RuntimeError::NotReady {
                    id: service.id.clone(),
                    run_id: run.id.clone(),
                    attempt_id: run.attempt_id.clone(),
                }
                .into());
            }
            if ready {
                let _guard = self.run_lock(&run.id).await;
                let mut stored = self.stored(&run.id).await?;
                if !stored.run.state.is_live() {
                    return Ok(stored.run);
                }
                if stored.run.state == RunState::Running
                    && stored.run.attempt_id == run.attempt_id
                    && stored.run.started_ms == run.started_ms
                {
                    stored.run.ready = true;
                    if !run.ready {
                        self.save_run(&stored).await?;
                    }
                    return Ok(stored.run);
                }
                // An old attempt's successful check cannot authorize its replacement.
                run = stored.run;
            }
            if tokio::time::Instant::now() >= until {
                return Err(RuntimeError::NotReady {
                    id: service.id.clone(),
                    run_id: run.id.clone(),
                    attempt_id: run.attempt_id.clone(),
                }
                .into());
            }
            let next_poll = tokio::time::Instant::now() + Duration::from_secs(1);
            self.coordinate(tokio::time::sleep_until(next_poll.min(until)))
                .await?;
            if tokio::time::Instant::now() >= until {
                return Err(RuntimeError::NotReady {
                    id: service.id.clone(),
                    run_id: run.id.clone(),
                    attempt_id: run.attempt_id.clone(),
                }
                .into());
            }
            run = self.reconcile_one(&run.id).await?;
        }
    }
    pub(crate) fn verify_unit(&self, run: &Run) -> R<()> {
        if exit_record::validate_identity(&run.id).is_err()
            || launch::unit_name(&run.id, &self.execution()?.paths) != run.unit
        {
            return Err(RuntimeError::StateChanged.into());
        }
        Ok(())
    }
    async fn stop_unit(&self, unit: &str) -> R<Option<String>> {
        let state = Systemd
            .show(unit)
            .await
            .internal("inspect execution before stop")?;
        if state.load_state == "not-found" {
            return Ok(None);
        }
        if state.active_state == "failed" {
            Systemd
                .reset_failed(unit)
                .await
                .internal("reset failed execution")?;
        } else {
            Systemd.stop(unit).await.internal("stop execution")?;
        }
        Ok(state.invocation_id)
    }
    pub async fn stop(&self, p: RunId) -> R<Run> {
        let _guard = self.run_lock(&p.run_id).await;
        let mut value = self.stored(&p.run_id).await?;
        self.verify_unit(&value.run)?;
        if let Some(reference) = value.windows.as_ref().and_then(|w| w.copy.as_ref()) {
            self.seal_windows_copy(&reference.launch_id).await?;
        }
        if let Some(attempt) = self.stop_unit(&value.run.unit).await? {
            value.run.attempt_id = Some(attempt);
        }
        value.run.state = RunState::Stopped;
        value.run.ready = false;
        value.run.pid = None;
        value.run.ended_ms = Some(now_ms());
        self.save_run(&value).await?;
        if let Some(reference) = value.windows.as_ref().and_then(|w| w.copy.as_ref()) {
            self.reconcile_windows_target(&reference.key).await?;
        }
        Ok(value.run)
    }
    pub async fn restart(&self, p: RunId) -> R<Run> {
        self.replace(&p.run_id, None).await
    }
    pub async fn undo_stop(&self, p: UndoStop) -> R<Run> {
        self.replace(&p.run_id, Some(&p)).await
    }
    async fn replace(&self, id: &str, undo: Option<&UndoStop>) -> R<Run> {
        let value = self.stored(id).await?;
        self.verify_unit(&value.run)?;
        if let Some(request) = undo {
            undo::verify(&value.run, request)?;
        }
        if value.run.kind == RunKind::AgentTest {
            return Err(RuntimeError::DefInvalid {
                id: value.run.def_id,
                reason: "rerun agent tests through agents.test".into(),
            }
            .into());
        }
        // An undo reserves its final service through the prerequisites. Serialize undos
        // per owner to avoid two reservations waiting for each other's dependencies.
        let _serial = if undo.is_some() {
            Some(
                self.run_lock(&format!(
                    "undo:{}",
                    RunOwner::of(value.run.project_id.as_deref()).key()
                ))
                .await,
            )
        } else {
            None
        };
        let reserved = if undo.is_some() {
            let identity = (
                RunOwner::of(value.run.project_id.as_deref()).key(),
                &value.worktree,
                value.run.def_id.as_str(),
            );
            Some(self.run_lock(&format!("service:{identity:?}")).await)
        } else {
            None
        };
        let mut prepared = self
            .authorize_target(&crate::graph::StartTarget {
                owner: RunOwner::of(value.run.project_id.as_deref()),
                id: value.run.def_id.clone(),
                worktree: value.worktree.clone(),
            })
            .await
            .map_err(|error| match &error {
                Fail::Domain(
                    RuntimeError::ProjectTrustRequired { .. }
                    | RuntimeError::ProjectConfigChanged { .. },
                ) => error,
                _ if undo.is_some() => RuntimeError::StateChanged.into(),
                _ => error,
            })?;
        if prepared.automatic_ports.contains(&value.run.def_id)
            && let Some(port) = value.run.port
        {
            match prepared.nodes.last_mut().expect("requested definition") {
                RunDef::Task(d) => {
                    d.env.insert("DEVBOX_PORT".into(), port.to_string());
                }
                RunDef::Service(d) => {
                    d.env.insert("DEVBOX_PORT".into(), port.to_string());
                }
                _ => (),
            }
        }
        if let Some(request) = undo {
            let def = prepared.nodes.last().expect("requested service");
            undo::verify(&self.stored(id).await?.run, request)?;
            if !matches!(def, RunDef::Service(_))
                || Some(undo::fingerprint(&prepared, def.id())) != request.graph_fingerprint
                || !self.reusable_dependencies(&prepared, def).await?.is_empty()
            {
                return Err(RuntimeError::StateChanged.into());
            }
        }
        self.start_graph(prepared, Some(value), reserved, &mut Vec::new(), &mut None)
            .await
    }
}

mod records;
mod start;
mod undo;
pub(crate) mod workflow;
pub use workflow::{WorkflowCheck, WorkflowReview};
