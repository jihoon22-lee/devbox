//! Event-driven scheduling. A due occurrence is claimed on the disk before anything starts, and
//! a claim is started once: one whose start was cut short is settled, never started again.
use crate::{
    personal_schedule::current_digest,
    schedule_model::ScheduleClaim,
    schedule_service::{ScheduleFailure, next},
    schedule_timers::{Pending, Retry, Timers, Wake},
    service::project_error,
    *,
};
use chrono::Utc;
use devbox_core::HubMessage;
use devbox_projects::{ListProjects, TrustPreviewStatus};
use devbox_protocol::{Fail, Internal};
use std::{collections::HashSet, future::Future, pin::Pin, sync::Arc};
use tokio::{sync::Mutex, task::JoinSet, time::Instant};
use tokio_util::sync::CancellationToken;

type Runner =
    Arc<dyn Fn(PreparedGraph) -> Pin<Box<dyn Future<Output = R<Run>> + Send>> + Send + Sync>;
type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// Starts the steps of a claimed occurrence for real.
pub(crate) fn start_runner(runs: Arc<RuntimeService>) -> Runner {
    Arc::new(move |graph| {
        let runs = runs.clone();
        Box::pin(async move {
            let claim = graph.schedule.clone();
            let mut current = None;
            let result = runs.start_scheduled(graph, &mut current).await;
            if result.is_err()
                && !runs.stopping.is_cancelled()
                && let Some(claim) = claim
            {
                runs.finish_schedule(
                    claim,
                    if matches!(&result, Err(Fail::Domain(RuntimeError::OutcomeUnknown))) {
                        ScheduleOutcome::Unknown
                    } else {
                        ScheduleOutcome::Failed
                    },
                    current,
                )
                .await?;
            }
            result
        })
    })
}

#[derive(PartialEq)]
enum Scope {
    Both,
    Personal,
    Projects,
}

pub struct Scheduler {
    service: Arc<RuntimeService>,
    clock: Clock,
    runner: Runner,
    workers: Mutex<JoinSet<()>>,
    tick_lock: Mutex<()>,
    scope: Scope,
    after: std::sync::Mutex<Option<String>>,
    preparing: Arc<tokio::sync::Semaphore>,
    #[cfg(test)]
    pub(crate) project_gate: Option<Arc<[tokio::sync::Notify; 2]>>,
}
/// What the owners of one scan share.
#[derive(Default)]
struct Batch {
    failure: Option<Fail<RuntimeError>>,
    writer_busy: bool,
    recovery: Vec<recovery::Due>,
}
impl Scheduler {
    pub fn new(service: Arc<RuntimeService>) -> Self {
        let runner = start_runner(service.clone());
        Self::with_boundaries(service, Arc::new(|| Utc::now().timestamp_millis()), runner)
    }
    fn with_boundaries(service: Arc<RuntimeService>, clock: Clock, runner: Runner) -> Self {
        Self {
            service,
            clock,
            runner,
            workers: Mutex::new(JoinSet::new()),
            tick_lock: Mutex::new(()),
            scope: Scope::Both,
            after: std::sync::Mutex::default(),
            preparing: Arc::new(tokio::sync::Semaphore::new(4)),
            #[cfg(test)]
            project_gate: None,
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
                Pending::Retry(_) | Pending::Unread(_) => None,
            })
            .min())
    }

    async fn scan(&self, timers: &mut Timers, wake: Wake) -> R<()> {
        let _guard = self.tick_lock.lock().await;
        while self.workers.lock().await.try_join_next().is_some() {}
        let now = (self.clock)();
        let instant = Instant::now();
        let wake = if timers.jumped(now, instant) {
            Wake::Startup
        } else {
            wake
        };
        let mut startup = matches!(wake, Wake::Startup).then_some(now);
        let mut batch = Batch::default();
        // Personal schedules are in the database alone. They wait for no project list and
        // take no missed-time boundary from its retry.
        let personal = match &wake {
            Wake::Startup | Wake::All => true,
            Wake::Owner(owner) => *owner == RunOwner::Personal,
            Wake::Due => timers
                .owners
                .get(&RunOwner::Personal)
                .is_some_and(|timer| timer.ready(now, instant)),
        };
        if personal && self.scope != Scope::Projects {
            let owners = vec![RunOwner::Personal];
            self.measure(timers, owners, (now, instant), startup, &mut batch)
                .await;
        }
        if self.scope == Scope::Personal {
            return batch.result();
        }
        let owners = match wake {
            Wake::Startup | Wake::All => {
                if let Some(retry) = timers.discovery {
                    if retry.at > instant {
                        return batch.result();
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
                timers
                    .owners
                    .retain(|owner, _| *owner == RunOwner::Personal || listed.contains(owner));
                owners
            }
            Wake::Owner(RunOwner::Personal) => Vec::new(),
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
                .filter(|(owner, _)| **owner != RunOwner::Personal)
                .filter(|(_, timer)| timer.ready(now, instant))
                .map(|(owner, _)| owner.clone())
                .collect(),
        };
        self.measure(timers, owners, (now, instant), startup, &mut batch)
            .await;
        batch.result()
    }
    /// Looks at each owner and keeps when to look at it again.
    async fn measure(
        &self,
        timers: &mut Timers,
        owners: Vec<RunOwner>,
        (now, instant): (i64, Instant),
        startup: Option<i64>,
        batch: &mut Batch,
    ) {
        for owner in owners {
            if batch.recovery.len() >= recovery::LIMIT {
                batch.flush(self, timers).await;
            }
            let waited = timers.owners.get(&owner).copied();
            let previous = match waited {
                Some(Pending::Retry(retry)) if retry.at > instant => continue,
                Some(Pending::Retry(retry)) => Some(retry),
                _ => None,
            };
            let cutoff = waited.and_then(Pending::startup).or(startup);
            if !batch.writer_busy {
                match self.tick_owner(&owner, now, cutoff, previous, batch).await {
                    Ok(Some(pending)) => {
                        timers.owners.insert(owner, pending);
                        continue;
                    }
                    Ok(None) => {
                        timers.owners.remove(&owner);
                        continue;
                    }
                    Err(error) => {
                        batch.failed(error);
                    }
                }
            }
            // A locked SQLite writer is shared by the rest of the batch.
            // Preserve each deadline's startup policy without waiting N times.
            timers
                .owners
                .insert(owner, Pending::Retry(Retry::after(previous, cutoff)));
        }
        batch.flush(self, timers).await;
    }
    async fn tick_owner(
        &self,
        owner: &RunOwner,
        now: i64,
        startup: Option<i64>,
        retry: Option<Retry>,
        batch: &mut Batch,
    ) -> Result<Option<Pending>, ScheduleFailure> {
        let mut earliest = None;
        let personal = *owner == RunOwner::Personal;
        // Until a claimed start is compared, nothing is defined, deleted or confirmed: a
        // confirmation must not reach back to a time that came before it.
        let mut held = if personal {
            Some(self.service.owner_lock(owner).await)
        } else {
            None
        };
        // Personal work has no project file to read or to trust.
        #[cfg(test)]
        if !personal && let Some(gate) = &self.project_gate {
            gate[0].notify_one();
            gate[1].notified().await;
        }
        let (file, trust, approval_stamp) = match owner.project_id() {
            Some(id) => match self.service.projects.run_config_status(id).await {
                Ok(state) => (
                    state.config.definitions(),
                    state.trust,
                    state.approval_stamp.unwrap_or_default(),
                ),
                // Never authorize cached definitions.
                Err(Fail::Domain(_)) => return Ok(startup.map(Pending::Unread)),
                Err(error) => return Err(project_error(error).into()),
            },
            None => (Vec::new(), TrustPreviewStatus::NotRequired, String::new()),
        };
        let (local, _) = self.service.local(owner).await?;
        let merged = match merge(file, local) {
            Ok(merged) => merged,
            Err(_) => return Ok(startup.map(Pending::Unread)),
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
        // One claim per snapshot. Start after the last ID even if it has
        // become due again by the time the next snapshot is available.
        let mut schedules: Vec<_> = merged
            .defs
            .iter()
            .filter(|d| matches!(&d.def, RunDef::Schedule(_)))
            .collect();
        if personal && let Some(after) = self.after.lock().expect("schedule position").as_deref() {
            let start = schedules
                .iter()
                .position(|d| d.def.id() == after)
                .map_or(0, |n| n + 1);
            schedules.rotate_left(start);
        }
        for definition in schedules {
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
            // A personal schedule has a digest where a project has its approval.
            let (approval_stamp, consent) = if personal {
                let definitions = current_digest(&merged, def);
                // Keep a folder rejection across scans. Authorization after claiming
                // reads the actual directories outside the owner lock.
                let digest = previous
                    .as_ref()
                    .map(|s| &s.approval_stamp)
                    .filter(|stamp| stamp.starts_with(&definitions))
                    .cloned()
                    .unwrap_or(definitions);
                let consent = ScheduleUse::of(previous.as_ref(), &digest);
                (digest, Some(consent))
            } else {
                (approval_stamp.clone(), None)
            };
            if consent == Some(ScheduleUse::Off) {
                continue;
            }
            let keep_notice = previous.as_ref().is_some_and(|prior| {
                prior.notice_at.is_some()
                    && prior.approval_stamp == approval_stamp
                    && match consent {
                        Some(ScheduleUse::Changed | ScheduleUse::Unavailable) => true,
                        Some(_) => false,
                        None => {
                            matches!(trust, TrustPreviewStatus::ApprovalRequired)
                                && merged.matches_schedule_notice(
                                    &prior.definition,
                                    definition.source,
                                    def,
                                )
                        }
                    }
            });
            let cursor = match previous {
                Some(previous) if previous.definition == encoded => {
                    if previous.approval_stamp != approval_stamp
                        || previous.notice_at.is_some() && !keep_notice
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
                // What comes due while the daemon stops is missed at its next start, not lost.
                if self.service.stopping.is_cancelled() {
                    return Ok(None);
                }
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
                    project_id: owner.project_id().map(str::to_owned),
                    schedule_id: def.id.clone(),
                    task: def.task.clone(),
                    at,
                };
                if !personal && let Some(cutoff) = startup {
                    batch.recovery.push(recovery::Due {
                        claim,
                        definition: definition.clone(),
                        encoded,
                        cursor,
                        through,
                        outcome,
                        cutoff,
                        previous: retry,
                    });
                } else {
                    let permit = if personal && outcome == ScheduleOutcome::Claimed {
                        let Ok(permit) = self.preparing.clone().try_acquire_owned() else {
                            // Leave it unclaimed until a worker can take the snapshot.
                            return Ok(Some(Pending::Retry(Retry::after(None, startup))));
                        };
                        Some(permit)
                    } else {
                        None
                    };
                    let stored = claim.clone();
                    let (claimed, rev) = self
                        .service
                        .db
                        .write_durable(move |tx| {
                            schedule_store::claim(tx, &stored, &encoded, cursor, through, outcome)
                        })
                        .await
                        .map_err(|e| ScheduleFailure::Write("claim schedule occurrence", e))?;
                    if claimed {
                        self.service.changed(owner, rev);
                        if outcome == ScheduleOutcome::Claimed {
                            // Authorization is repeated for both normal and missed occurrences, and
                            // its immutable graph is the only input handed to the runner.
                            if let Some(held) = held.take() {
                                let service = self.service.clone();
                                let runner = self.runner.clone();
                                *self.after.lock().expect("schedule position") =
                                    Some(def.id.clone());
                                let definition = definition.clone();
                                // authorize_confirmed drops held immediately after its database snapshot.
                                #[cfg(test)]
                                let gate = personal_schedule::COMPARED.try_with(Arc::clone).ok();
                                self.workers.lock().await.spawn(async move {
                                    let prepare = service.authorize_confirmed(
                                        &definition,
                                        held,
                                        &claim,
                                        through,
                                    );
                                    #[cfg(test)]
                                    let prepare = async {
                                        match gate {
                                            Some(gate) => {
                                                personal_schedule::COMPARED
                                                    .scope(gate, prepare)
                                                    .await
                                            }
                                            None => prepare.await,
                                        }
                                    };
                                    let result = prepare.await;
                                    drop(permit);
                                    if worker::finish(&service, runner, claim, result)
                                        .await
                                        .is_err()
                                    {
                                        tracing::warn!(
                                            "personal schedule completion record failed"
                                        );
                                    }
                                });
                            } else {
                                self.start_project(owner, definition, claim).await?;
                            }
                            // The lock was free meanwhile, so the rest is read again.
                            if personal {
                                return Ok(Some(Pending::Retry(Retry::at_once(startup))));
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
        Ok(earliest.map(Pending::Occurrence))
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
        // Each loop owns its own lock, event subscriptions, retries and deadlines.
        // A suspended project filesystem must never hold the personal timer.
        let mut personal = Self::with_boundaries(
            self.service.clone(),
            self.clock.clone(),
            self.runner.clone(),
        );
        personal.scope = Scope::Personal;
        let mut projects = self;
        projects.scope = Scope::Projects;
        let (mine, others) = tokio::join!(personal.start_loop(), projects.start_loop());
        let (mine, others) = (mine?, others?);
        let cancel = CancellationToken::new();
        let stopped = cancel.clone();
        let join = tokio::spawn(async move {
            stopped.cancelled().await;
            tokio::join!(mine.stop(), others.stop());
        });
        Ok(crate::watch::WatchHandle { cancel, join })
    }
    async fn start_loop(self) -> R<crate::watch::WatchHandle> {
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
                    _ = scheduler.service.watcher_ready.notified(), if scheduler.scope == Scope::Projects => Wake::All,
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
                match (&scheduler.scope, &wake) {
                    (Scope::Personal, Wake::Owner(RunOwner::Project { .. }))
                    | (Scope::Projects, Wake::Owner(RunOwner::Personal)) => continue,
                    _ => {}
                }
                let result = tokio::select! {
                    _=stopped.cancelled()=>break,
                    result=scheduler.scan(&mut timers,wake)=>result,
                };
                if result.is_err() {
                    tracing::warn!("schedule recomputation incomplete; retrying");
                }
            }
            scheduler.stop().await;
        });
        Ok(crate::watch::WatchHandle { cancel, join })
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

mod recovery;
mod worker;
