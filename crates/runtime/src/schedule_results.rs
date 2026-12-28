//! Only failed writes wait here. A claim can be in preparation for a long time,
//! so an ordinary scan must never settle all open claims like startup does.
use crate::{Run, RuntimeService, ScheduleOutcome, schedule_model::ScheduleClaim};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio::sync::Notify;

pub(crate) enum ResultWrite {
    Claim {
        outcome: ScheduleOutcome,
        run: Option<String>,
        rejection: Option<crate::schedule_store::Rejection>,
    },
    // Keep no command or environment. Reload the rest under the run lock.
    Ended(Box<Run>, ScheduleOutcome),
}

impl ResultWrite {
    fn terminal(&self) -> bool {
        !matches!(
            self,
            Self::Claim {
                outcome: ScheduleOutcome::Running,
                ..
            }
        )
    }
}

#[derive(Default)]
pub(crate) struct Results {
    pending: Mutex<HashMap<ScheduleClaim, Arc<ResultWrite>>>,
    startup: Mutex<Option<Arc<Vec<crate::schedule_store::Open>>>>,
    ready: Notify,
}

impl Results {
    pub fn defer_open(&self, snapshot: Arc<Vec<crate::schedule_store::Open>>) {
        *self.startup.lock().expect("startup claims") = Some(snapshot);
        self.ready.notify_one();
    }

    fn has_pending(&self) -> bool {
        self.startup.lock().expect("startup claims").is_some()
            || !self.pending.lock().expect("schedule results").is_empty()
    }

    pub fn queued_exit(&self, value: &crate::run_store::StoredRun) -> bool {
        let Some(claim) = &value.schedule else {
            return false;
        };
        let pending = self.pending.lock().expect("schedule results");
        matches!(pending.get(claim).map(Arc::as_ref), Some(ResultWrite::Ended(run, _)) if run.id == value.run.id)
    }

    // A lost submission response may have settled the claim in memory first.
    // Even if writes have recovered, persist the actual exit with that outcome.
    pub fn queued_unknown(&self, claim: &ScheduleClaim, run_id: &str) -> bool {
        let pending = self.pending.lock().expect("schedule results");
        match pending.get(claim).map(Arc::as_ref) {
            Some(ResultWrite::Claim {
                outcome: ScheduleOutcome::Unknown,
                run: Some(id),
                ..
            }) => id == run_id,
            Some(ResultWrite::Ended(run, ScheduleOutcome::Unknown)) => run.id == run_id,
            _ => false,
        }
    }

    pub fn defer(&self, claim: ScheduleClaim, write: ResultWrite) {
        let mut pending = self.pending.lock().expect("schedule results");
        // A terminal claim keeps its outcome, but its run can still need an exit write.
        let write = match (pending.get(&claim).map(Arc::as_ref), write) {
            (
                Some(ResultWrite::Claim {
                    outcome: ScheduleOutcome::Unknown,
                    run: Some(id),
                    ..
                }),
                ResultWrite::Ended(run, _),
            ) if *id == run.id => ResultWrite::Ended(run, ScheduleOutcome::Unknown),
            (Some(prior), _) if prior.terminal() => return,
            (_, write) => write,
        };
        pending.insert(claim, Arc::new(write));
        self.ready.notify_one();
    }

    pub fn terminal(&self, claim: &ScheduleClaim) -> bool {
        self.pending
            .lock()
            .expect("schedule results")
            .get(claim)
            .is_some_and(|write| write.terminal())
    }
}

impl RuntimeService {
    pub(crate) async fn retry_schedule_results(&self) {
        // Never rescan for orphans once the scheduler can claim new work.
        let startup = &self.schedule_results.startup;
        let captured = startup.lock().expect("startup claims").clone();
        if let Some(snapshot) = captured
            && self.settle_captured(snapshot).await.is_ok()
        {
            *startup.lock().expect("startup claims") = None;
        }
        let pending = &self.schedule_results.pending;
        let snapshot = pending.lock().expect("schedule results").clone();
        for (claim, write) in snapshot {
            let saved = match write.as_ref() {
                ResultWrite::Claim {
                    outcome,
                    run,
                    rejection,
                } => self
                    .persist_schedule_result(
                        claim.clone(),
                        *outcome,
                        run.clone(),
                        rejection.clone(),
                    )
                    .await
                    .is_ok(),
                ResultWrite::Ended(run, outcome) => {
                    let _held = self.run_lock(&run.id).await;
                    match self.stored(&run.id).await {
                        Ok(mut current)
                            if current.schedule.as_ref() == Some(&claim)
                                && current.run.state.is_live() =>
                        {
                            current.run = run.as_ref().clone();
                            self.persist_run(&current, *outcome).await.is_ok()
                        }
                        // An explicit restart reuses the ID without the schedule.
                        Ok(_)
                        | Err(devbox_protocol::Fail::Domain(crate::RuntimeError::RunNotFound {
                            ..
                        })) => true,
                        Err(_) => false,
                    }
                }
            };
            if saved {
                let mut pending = pending.lock().expect("schedule results");
                if pending.get(&claim).is_some_and(|v| Arc::ptr_eq(v, &write)) {
                    pending.remove(&claim);
                }
            }
        }
    }

    pub(crate) async fn retry_results_when_idle(&self) {
        loop {
            self.schedule_results.ready.notified().await;
            let mut seconds = 1;
            while self.schedule_results.has_pending() {
                tokio::time::sleep(std::time::Duration::from_secs(seconds)).await;
                self.retry_schedule_results().await;
                seconds = (seconds * 2).min(30);
            }
        }
    }
}
