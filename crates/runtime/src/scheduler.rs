//! Event-driven scheduling. Each due occurrence is durably claimed before launching a worker.
use crate::{schedule_model::ScheduleClaim, schedule_service::next, service::project_error, *};
use chrono::Utc;
use devbox_core::HubMessage;
use devbox_projects::{ListProjects, TrustPreviewStatus};
use devbox_protocol::{Fail, Internal};
use std::{collections::HashMap, future::Future, pin::Pin, sync::Arc, time::Duration};
use tokio::{sync::Mutex, task::JoinSet};
use tokio_util::sync::CancellationToken;

type Runner =
    Arc<dyn Fn(PreparedGraph) -> Pin<Box<dyn Future<Output = R<Run>> + Send>> + Send + Sync>;
type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;
pub struct Scheduler {
    service: Arc<RuntimeService>,
    clock: Clock,
    runner: Runner,
    workers: Mutex<JoinSet<()>>,
    tick_lock: Mutex<()>,
    project_next: Mutex<HashMap<String, Option<i64>>>,
}
impl Scheduler {
    pub fn new(service: Arc<RuntimeService>) -> Self {
        let runs = service.clone();
        Self::with_boundaries(
            service,
            Arc::new(|| Utc::now().timestamp_millis()),
            Arc::new(move |graph| {
                let runs = runs.clone();
                Box::pin(async move {
                    let claim = graph.schedule.clone();
                    let mut started = Vec::new();
                    let result = runs
                        .start_prepared_graph_reporting(graph, &mut started)
                        .await;
                    if result.is_err()
                        && let Some(claim) = claim
                    {
                        runs.finish_schedule(
                            claim,
                            ScheduleOutcome::Failed,
                            started.last().map(|run| run.id.clone()),
                        )
                        .await?;
                    }
                    result
                })
            }),
        )
    }
    fn with_boundaries(service: Arc<RuntimeService>, clock: Clock, runner: Runner) -> Self {
        Self {
            service,
            clock,
            runner,
            workers: Mutex::new(JoinSet::new()),
            tick_lock: Mutex::new(()),
            project_next: Mutex::new(HashMap::new()),
        }
    }
    /// `startup` applies the missed policy; regular wakeups execute a due tick even if late.
    pub async fn tick(&self, startup: bool) -> R<Option<i64>> {
        let _guard = self.tick_lock.lock().await;
        while self.workers.lock().await.try_join_next().is_some() {}
        let now = (self.clock)();
        let projects = self
            .service
            .projects
            .list(ListProjects {})
            .await
            .map_err(project_error)?
            .items;
        let mut next_map = HashMap::with_capacity(projects.len());
        for project in projects {
            let next = self.tick_project(&project.id, now, startup).await?;
            next_map.insert(project.id, next);
        }
        let mut cached = self.project_next.lock().await;
        *cached = next_map;
        Ok(earliest_from(&cached))
    }
    /// Re-evaluates only one changed project so unrelated `devbox.toml` files are not reread.
    async fn tick_for(&self, project_id: &str) -> R<Option<i64>> {
        let _guard = self.tick_lock.lock().await;
        while self.workers.lock().await.try_join_next().is_some() {}
        let now = (self.clock)();
        let next = self.tick_project(project_id, now, false).await?;
        let exists = self
            .service
            .projects
            .get(project_id)
            .await
            .map_err(project_error)?
            .is_some();
        let mut cached = self.project_next.lock().await;
        if exists {
            cached.insert(project_id.to_owned(), next);
        } else {
            cached.remove(project_id);
        }
        Ok(earliest_from(&cached))
    }
    /// Re-evaluates only projects whose cached next occurrence is due at or before `now`.
    async fn tick_due(&self) -> R<Option<i64>> {
        let _guard = self.tick_lock.lock().await;
        while self.workers.lock().await.try_join_next().is_some() {}
        let now = (self.clock)();
        let due: Vec<String> = {
            let cached = self.project_next.lock().await;
            cached
                .iter()
                .filter_map(|(id, at)| at.filter(|at| *at <= now).map(|_| id.clone()))
                .collect()
        };
        if due.is_empty() {
            return Ok(earliest_from(&*self.project_next.lock().await));
        }
        for project_id in due {
            let next = self.tick_project(&project_id, now, false).await?;
            let exists = self
                .service
                .projects
                .get(&project_id)
                .await
                .map_err(project_error)?
                .is_some();
            let mut cached = self.project_next.lock().await;
            if exists {
                cached.insert(project_id, next);
            } else {
                cached.remove(&project_id);
            }
        }
        Ok(earliest_from(&*self.project_next.lock().await))
    }
    async fn tick_project(&self, project_id: &str, now: i64, startup: bool) -> R<Option<i64>> {
        let mut earliest = None;
        let state = match self.service.projects.run_config_status(project_id).await {
            Ok(state) => state,
            Err(_) => return Ok(None), // invalid project bytes never authorize or run cached definitions
        };
        let (local, _) = self.service.local(project_id).await?;
        let merged = match merge(state.config.definitions(), local) {
            Ok(merged) => merged,
            Err(_) => return Ok(None),
        };
        let pid = project_id.to_owned();
        let known = self
            .service
            .db
            .read(move |tx| schedule_store::ids(tx, &pid))
            .await
            .internal("read schedule identities")?;
        for id in known {
            if !merged
                .defs
                .iter()
                .any(|d| matches!(&d.def,RunDef::Schedule(s) if s.id==id))
            {
                self.service.remove_schedule_state(project_id, &id).await?;
            }
        }
        for definition in merged.defs {
            let RunDef::Schedule(def) = &definition.def else {
                continue;
            };
            let encoded =
                serde_json::to_string(&definition).internal("encode schedule definition")?;
            let pid = project_id.to_owned();
            let id = def.id.clone();
            let previous = self
                .service
                .db
                .read(move |tx| schedule_store::state(tx, &pid, &id))
                .await
                .internal("read schedule cursor")?;
            let approval_stamp = state.approval_stamp.clone().unwrap_or_default();
            let cursor = match previous {
                Some(previous) if previous.definition == encoded => {
                    if previous.approval_stamp != approval_stamp
                        || previous.trust_notified
                            && matches!(
                                state.trust,
                                TrustPreviewStatus::Approved | TrustPreviewStatus::NotRequired
                            )
                    {
                        let pid = project_id.to_owned();
                        let id = def.id.clone();
                        let approval_stamp = approval_stamp.clone();
                        self.service
                            .db
                            .write(move |tx| {
                                schedule_store::approved(tx, &pid, &id, &approval_stamp)
                            })
                            .await
                            .internal("reset approved schedule notification")?;
                    }
                    previous.cursor
                }
                _ => {
                    let pid = project_id.to_owned();
                    let id = def.id.clone();
                    let encoded = encoded.clone();
                    self.service
                        .db
                        .write(move |tx| {
                            schedule_store::establish(tx, &pid, &id, &encoded, now, &approval_stamp)
                        })
                        .await
                        .internal("establish schedule baseline")?;
                    now
                }
            };
            let mut future = next(def, cursor)?;
            if let Some(at) = future.filter(|at| *at <= now) {
                let outcome = if startup && at < now && def.missed == MissedPolicy::Skip {
                    ScheduleOutcome::SkippedMissed
                } else {
                    ScheduleOutcome::Claimed
                };
                let claim = ScheduleClaim {
                    project_id: project_id.to_owned(),
                    schedule_id: def.id.clone(),
                    task: def.task.clone(),
                    at,
                };
                let stored = claim.clone();
                let (claimed, rev) = self
                    .service
                    .db
                    .write(move |tx| {
                        schedule_store::claim(tx, &stored, &encoded, cursor, now, outcome)
                    })
                    .await
                    .internal("claim schedule occurrence")?;
                if claimed {
                    self.service.changed(project_id, rev);
                    if outcome == ScheduleOutcome::Claimed {
                        // Authorization is repeated for both normal and missed occurrences, and
                        // its immutable graph is the only input handed to the runner.
                        match self
                            .service
                            .authorize_schedule(project_id, &definition)
                            .await
                        {
                            Ok(mut graph) => {
                                graph.schedule = Some(claim.clone());
                                let service = self.service.clone();
                                let runner = self.runner.clone();
                                self.workers.lock().await.spawn(async move {
                                    let result = runner(graph).await;
                                    let (outcome, run) = match result {
                                        Ok(run) => (
                                            ScheduleOutcome::from_run_state(run.state),
                                            Some(run.id),
                                        ),
                                        Err(_) => (ScheduleOutcome::Failed, None),
                                    };
                                    if service.finish_schedule(claim, outcome, run).await.is_err() {
                                        tracing::warn!("schedule completion record failed");
                                    }
                                });
                            }
                            Err(Fail::Domain(
                                RuntimeError::ProjectTrustRequired { .. }
                                | RuntimeError::ProjectConfigChanged { .. },
                            )) => {
                                self.service
                                    .finish_schedule(claim, ScheduleOutcome::SkippedTrust, None)
                                    .await?;
                            }
                            Err(_) => {
                                self.service
                                    .finish_schedule(claim, ScheduleOutcome::Failed, None)
                                    .await?;
                            }
                        }
                    }
                }
                future = next(def, now)?;
            }
            if let Some(next) = future {
                earliest = Some(earliest.map_or(next, |prior: i64| prior.min(next)));
            }
        }
        Ok(earliest)
    }
    pub(crate) async fn stop(&self) {
        let mut workers = self.workers.lock().await;
        workers.abort_all();
        while workers.join_next().await.is_some() {}
    }
    #[cfg(test)]
    pub(crate) async fn drain(&self) {
        while self.workers.lock().await.join_next().await.is_some() {}
    }
    pub(crate) async fn launch(service: Arc<RuntimeService>) -> R<crate::watch::WatchHandle> {
        Self::new(service).start().await
    }
    pub(super) async fn start(self) -> R<crate::watch::WatchHandle> {
        let scheduler = self;
        let mut changes = scheduler.service.hub.subscribe("runtime.changed");
        let mut approvals = scheduler.service.hub.subscribe("projects.changed");
        let cancel = CancellationToken::new();
        let stopped = cancel.clone();
        let mut next = scheduler.tick(true).await?;
        let join = tokio::spawn(async move {
            let mut retry = None;
            loop {
                let now = (scheduler.clock)();
                let delay =
                    next.map(|at| Duration::from_millis(at.saturating_sub(now).max(0) as u64));
                let deadline = retry.unwrap_or_else(|| {
                    tokio::time::Instant::now() + delay.unwrap_or(Duration::from_secs(86400))
                });
                enum Wake {
                    All,
                    Project(String),
                    Due,
                }
                let wake = tokio::select! {
                    _=stopped.cancelled()=>break,
                    event=changes.recv()=>match event {
                        None => break,
                        Some(HubMessage::Event { payload, .. }) => {
                            if retry.is_none()
                                && let Ok(change) = serde_json::from_str::<RuntimeChange>(payload.as_ref())
                            {
                                Wake::Project(change.project_id)
                            } else {
                                Wake::All
                            }
                        }
                        Some(HubMessage::Resync) => Wake::All,
                    },
                    event=approvals.recv()=>if event.is_none(){break} else { Wake::All },
                    _=tokio::time::sleep_until(deadline), if next.is_some() || retry.is_some()=>{
                        if retry.is_some() { Wake::All } else { Wake::Due }
                    },
                };
                let result = match wake {
                    Wake::All => scheduler.tick(false).await,
                    Wake::Project(id) => scheduler.tick_for(&id).await,
                    Wake::Due => scheduler.tick_due().await,
                };
                match result {
                    Ok(value) => {
                        next = value;
                        retry = None;
                    }
                    Err(_) => {
                        tracing::warn!("schedule recomputation failed");
                        next = None;
                        // A failed scan has no reliable next occurrence. Retry on a
                        // monotonic deadline, distinct from a successful empty scan.
                        retry = Some(tokio::time::Instant::now() + Duration::from_secs(1));
                    }
                }
            }
            scheduler.stop().await;
        });
        Ok(crate::watch::WatchHandle { cancel, join })
    }
}
fn earliest_from(map: &HashMap<String, Option<i64>>) -> Option<i64> {
    map.values().flatten().copied().min()
}
#[cfg(test)]
pub(crate) fn test_scheduler(
    service: Arc<RuntimeService>,
    clock: Clock,
    runner: Runner,
) -> Scheduler {
    Scheduler::with_boundaries(service, clock, runner)
}
