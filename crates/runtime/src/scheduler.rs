//! Event-driven scheduling. Each due occurrence is durably claimed before launching a worker.
use crate::{
    schedule_model::ScheduleClaim,
    schedule_service::{ScheduleFailure, next},
    service::project_error,
    *,
};
use chrono::Utc;
use devbox_core::HubMessage;
use devbox_projects::{ListProjects, TrustPreviewStatus};
use devbox_protocol::{Fail, Internal};
use std::{
    collections::{HashMap, HashSet},
    future::Future,
    pin::Pin,
    sync::Arc,
    time::Duration,
};
use tokio::{sync::Mutex, task::JoinSet, time::Instant};
use tokio_util::sync::CancellationToken;

type Runner =
    Arc<dyn Fn(PreparedGraph) -> Pin<Box<dyn Future<Output = R<Run>> + Send>> + Send + Sync>;
type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;
enum Wake {
    Startup,
    All,
    Owner(RunOwner),
    Due,
}

/// Calendar occurrences use wall time. An outage must expire independently of
/// wall-clock corrections, and must not turn a late live tick into a missed one.
#[derive(Clone, Copy)]
struct Retry {
    at: Instant,
    seconds: u64,
    startup: Option<i64>,
}

impl Retry {
    fn after(previous: Option<Self>, startup: Option<i64>) -> Self {
        let seconds = previous.map_or(1, |retry| (retry.seconds * 2).min(30));
        Self {
            at: Instant::now() + Duration::from_secs(seconds),
            seconds,
            startup,
        }
    }
}

#[derive(Clone, Copy)]
enum Pending {
    Occurrence(i64),
    Retry(Retry),
}

impl Pending {
    fn ready(self, now: i64, instant: Instant) -> bool {
        match self {
            Self::Occurrence(at) => at <= now,
            Self::Retry(retry) => retry.at <= instant,
        }
    }
}

#[derive(Default)]
struct Timers {
    owners: HashMap<RunOwner, Pending>,
    discovery: Option<Retry>,
}

impl Timers {
    async fn wait(&self, now: i64) -> Wake {
        let instant = Instant::now();
        let deadline = self
            .owners
            .values()
            .map(|item| match item {
                Pending::Occurrence(at) => {
                    instant + Duration::from_millis(at.saturating_sub(now).max(0) as u64)
                }
                Pending::Retry(retry) => retry.at,
            })
            .chain(self.discovery.map(|retry| retry.at))
            .min();
        let Some(at) = deadline else {
            return std::future::pending().await;
        };
        if at > instant {
            tokio::time::sleep_until(at).await;
        }
        if self
            .discovery
            .is_some_and(|retry| retry.at <= Instant::now())
        {
            Wake::All
        } else {
            Wake::Due
        }
    }
}

pub struct Scheduler {
    service: Arc<RuntimeService>,
    clock: Clock,
    runner: Runner,
    workers: Mutex<JoinSet<()>>,
    tick_lock: Mutex<()>,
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
        }
    }
    /// An explicit scan reports errors to its caller. The background loop also
    /// keeps the failed timers, without discarding other projects' deadlines.
    pub async fn tick(&self, startup: bool) -> R<Option<i64>> {
        let mut timers = Timers::default();
        self.scan(&mut timers, if startup { Wake::Startup } else { Wake::All })
            .await?;
        Ok(timers
            .owners
            .values()
            .filter_map(|timer| match timer {
                Pending::Occurrence(at) => Some(*at),
                Pending::Retry(_) => None,
            })
            .min())
    }

    async fn scan(&self, timers: &mut Timers, wake: Wake) -> R<()> {
        let _guard = self.tick_lock.lock().await;
        while self.workers.lock().await.try_join_next().is_some() {}
        let now = (self.clock)();
        let instant = Instant::now();
        let mut startup = matches!(wake, Wake::Startup).then_some(now);
        let owners = match wake {
            Wake::Startup | Wake::All => {
                if let Some(retry) = timers.discovery {
                    if retry.at > instant {
                        return Ok(());
                    }
                    startup = retry.startup;
                }
                let projects = match self.service.projects.list(ListProjects {}).await {
                    Ok(list) => list.items,
                    Err(error) => {
                        timers.discovery = Some(Retry::after(timers.discovery, startup));
                        return Err(project_error(error));
                    }
                };
                timers.discovery = None;
                let owners: Vec<_> = projects
                    .into_iter()
                    .map(|project| RunOwner::Project { id: project.id })
                    .collect();
                let listed: HashSet<_> = owners.iter().collect();
                timers.owners.retain(|owner, _| listed.contains(owner));
                owners
            }
            Wake::Owner(owner) => {
                // The first full scan establishes the missed-policy boundary.
                if timers
                    .discovery
                    .is_some_and(|retry| retry.startup.is_some())
                {
                    return Ok(());
                }
                vec![owner]
            }
            Wake::Due => timers
                .owners
                .iter()
                .filter(|(_, timer)| timer.ready(now, instant))
                .map(|(owner, _)| owner.clone())
                .collect(),
        };
        let mut failure = None;
        let mut writer_busy = false;
        for owner in owners {
            let previous = match timers.owners.get(&owner) {
                Some(Pending::Retry(retry)) if retry.at > instant => continue,
                Some(Pending::Retry(retry)) => Some(*retry),
                _ => None,
            };
            let cutoff = previous.and_then(|retry| retry.startup).or(startup);
            if !writer_busy {
                match self.tick_owner(&owner, now, cutoff).await {
                    Ok(Some(at)) => {
                        timers.owners.insert(owner, Pending::Occurrence(at));
                        continue;
                    }
                    Ok(None) => {
                        timers.owners.remove(&owner);
                        continue;
                    }
                    Err(error) => {
                        writer_busy = error.writer_busy();
                        failure.get_or_insert(error.into());
                    }
                }
            }
            // A locked SQLite writer is shared by the rest of the batch.
            // Preserve each deadline's startup policy without waiting N times.
            timers
                .owners
                .insert(owner, Pending::Retry(Retry::after(previous, cutoff)));
        }
        failure.map_or(Ok(()), Err)
    }
    async fn tick_owner(
        &self,
        owner: &RunOwner,
        now: i64,
        startup: Option<i64>,
    ) -> Result<Option<i64>, ScheduleFailure> {
        // Personal schedules are not read yet.
        let Some(project_id) = owner.project_id() else {
            return Ok(None);
        };
        let mut earliest = None;
        let state = match self.service.projects.run_config_status(project_id).await {
            Ok(state) => state,
            Err(Fail::Domain(_)) => return Ok(None), // Never authorize cached definitions.
            Err(error) => return Err(project_error(error).into()),
        };
        let (local, _) = self.service.local(owner).await?;
        let merged = match merge(state.config.definitions(), local) {
            Ok(merged) => merged,
            Err(_) => return Ok(None),
        };
        let stored = owner.clone();
        let known = self
            .service
            .db
            .read(move |tx| schedule_store::ids(tx, &stored))
            .await
            .internal("read schedule identities")?;
        for id in known {
            if !merged
                .defs
                .iter()
                .any(|d| matches!(&d.def,RunDef::Schedule(s) if s.id==id))
            {
                self.service.remove_schedule_state(owner, &id).await?;
            }
        }
        for definition in &merged.defs {
            let RunDef::Schedule(def) = &definition.def else {
                continue;
            };
            let encoded =
                serde_json::to_string(definition).internal("encode schedule definition")?;
            let stored = owner.clone();
            let id = def.id.clone();
            let previous = self
                .service
                .db
                .read(move |tx| schedule_store::state(tx, &stored, &id))
                .await
                .internal("read schedule cursor")?;
            let approval_stamp = state.approval_stamp.clone().unwrap_or_default();
            let keep_notice = previous.as_ref().is_some_and(|prior| {
                prior.has_notice
                    && prior.approval_stamp == approval_stamp
                    && matches!(state.trust, TrustPreviewStatus::ApprovalRequired)
                    && merged.matches_schedule_notice(&prior.definition, definition.source, def)
            });
            let cursor = match previous {
                Some(previous) if previous.definition == encoded => {
                    if previous.approval_stamp != approval_stamp
                        || previous.has_notice && !keep_notice
                    {
                        let stored = owner.clone();
                        let id = def.id.clone();
                        let approval_stamp = approval_stamp.clone();
                        self.service
                            .db
                            .write(move |tx| {
                                schedule_store::clear_notice(tx, &stored, &id, &approval_stamp)
                            })
                            .await
                            .map_err(|e| {
                                ScheduleFailure::Write("reset approved schedule notification", e)
                            })?;
                    }
                    previous.cursor
                }
                _ => {
                    let stored = owner.clone();
                    let id = def.id.clone();
                    let encoded = encoded.clone();
                    self.service
                        .db
                        .write(move |tx| {
                            schedule_store::establish(
                                tx,
                                &stored,
                                &id,
                                &encoded,
                                now,
                                &approval_stamp,
                                keep_notice,
                            )
                        })
                        .await
                        .map_err(|e| ScheduleFailure::Write("establish schedule baseline", e))?;
                    now
                }
            };
            let mut future = next(def, cursor)?;
            if let Some(at) = future.filter(|at| *at <= now) {
                // A retry can straddle the first live occurrence. Coalesce only
                // through startup, leaving the next live deadline in the queue.
                let missed = startup.filter(|cutoff| at < *cutoff);
                let through = missed.unwrap_or(now);
                let outcome = if missed.is_some() && def.missed == MissedPolicy::Skip {
                    ScheduleOutcome::SkippedMissed
                } else {
                    ScheduleOutcome::Claimed
                };
                let claim = ScheduleClaim {
                    project_id: Some(project_id.to_owned()),
                    schedule_id: def.id.clone(),
                    task: def.task.clone(),
                    at,
                };
                let stored = claim.clone();
                let (claimed, rev) = self
                    .service
                    .db
                    .write(move |tx| {
                        schedule_store::claim(tx, &stored, &encoded, cursor, through, outcome)
                    })
                    .await
                    .map_err(|e| ScheduleFailure::Write("claim schedule occurrence", e))?;
                if claimed {
                    self.service.changed(owner, rev);
                    if outcome == ScheduleOutcome::Claimed {
                        // Authorization is repeated for both normal and missed occurrences, and
                        // its immutable graph is the only input handed to the runner.
                        match self.service.authorize_schedule(owner, definition).await {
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
                            Err(graph::GraphFailure::ApprovalRequired(stamp)) => {
                                self.service.skip_unapproved_schedule(claim, stamp).await?;
                            }
                            Err(_) => {
                                self.service
                                    .finish_schedule(claim, ScheduleOutcome::Failed, None)
                                    .await?;
                            }
                        }
                    }
                }
                future = next(def, through)?;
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
        let mut timers = Timers::default();
        if scheduler.scan(&mut timers, Wake::Startup).await.is_err() {
            tracing::warn!("schedule startup scan incomplete; retrying");
        }
        let join = tokio::spawn(async move {
            loop {
                let now = (scheduler.clock)();
                let wake = tokio::select! {
                    _ = stopped.cancelled() => break,
                    wake = timers.wait(now) => wake,
                    event = changes.recv() => match event {
                        None => break,
                        Some(HubMessage::Event { payload, .. }) => {
                            match serde_json::from_str::<RuntimeChange>(payload.as_ref()) {
                                Ok(change) => {
                                    Wake::Owner(RunOwner::of(change.project_id.as_deref()))
                                }
                                Err(_) => Wake::All,
                            }
                        }
                        Some(HubMessage::Resync) => Wake::All,
                    },
                    event = approvals.recv() => if event.is_none() {break} else { Wake::All },
                };
                if scheduler.scan(&mut timers, wake).await.is_err() {
                    tracing::warn!("schedule recomputation incomplete; retrying");
                }
            }
            scheduler.stop().await;
        });
        Ok(crate::watch::WatchHandle { cancel, join })
    }
}
#[cfg(test)]
#[test]
fn scheduler_monotonic_backoff_is_bounded() {
    let mut previous = None;
    for seconds in [1, 2, 4, 8, 16, 30, 30] {
        let before = Instant::now();
        let retry = Retry::after(previous, None);
        assert_eq!(retry.seconds, seconds);
        assert!(retry.at >= before + Duration::from_secs(seconds));
        previous = Some(retry);
    }
}

#[cfg(test)]
pub(crate) fn test_scheduler(
    service: Arc<RuntimeService>,
    clock: Clock,
    runner: Runner,
) -> Scheduler {
    Scheduler::with_boundaries(service, clock, runner)
}
