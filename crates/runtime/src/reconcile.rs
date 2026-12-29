use crate::{
    exit_record::{ExitSource, ExitStore, Exited},
    *,
};
use devbox_core::{
    notify::{Notification, NotificationReason, raise},
    systemd::Systemd,
};
use devbox_protocol::{Done, Internal};
use std::{sync::Arc, time::Duration};
use tokio_util::sync::CancellationToken;

#[path = "watch_exits.rs"]
mod watch_exits;

// Only services can switch invocations without an explicit restart.
fn other_invocation(run: &Run, observed: &str) -> bool {
    run.kind != RunKind::Service && run.attempt_id.as_deref().is_some_and(|id| id != observed)
}

impl RuntimeService {
    pub async fn exited(&self, p: Exited) -> R<Done> {
        exit_record::validate_identity(&p.run_id).internal("validate exit run identity")?;
        exit_record::validate_identity(&p.attempt_id).internal("validate exit attempt identity")?;
        self.recorded_exit(&p.run_id, Some(&p.attempt_id)).await?;
        Ok(Done {
            rev: self.db.rev().to_string(),
        })
    }

    pub(crate) async fn reconcile_one(&self, id: &str) -> R<Run> {
        self.reconcile(id, false).await
    }

    /// At daemon startup a run may have lost its unit and left only its files.
    async fn reconcile(&self, id: &str, starting: bool) -> R<Run> {
        let _guard = self.run_lock(id).await;
        self.observe_locked(id, starting, None).await
    }

    /// Retry observation alone. systemd may have received the request even
    /// though its helper never returned. Never submit the command a second time.
    pub(crate) async fn observe_submission(
        &self,
        submitted: &run_store::StoredRun,
        ambiguous: bool,
    ) -> R<Run> {
        for delay in [0, 100, 400] {
            if delay != 0 {
                tokio::time::sleep(Duration::from_millis(delay)).await;
            }
            if let Ok(run) = self
                .observe_locked(&submitted.run.id, false, Some(ambiguous))
                .await
            {
                return Ok(run);
            }
        }
        // No trustworthy observation. Preserve the unit for Stop and later
        // reconciliation; the schedule itself must not report a failure.
        if let Some(claim) = &submitted.schedule {
            // The starting row is already durable. A failed claim write is queued
            // by finish_schedule and must not replace the observation error.
            let _ = self
                .finish_schedule(
                    claim.clone(),
                    ScheduleOutcome::Unknown,
                    Some(submitted.run.id.clone()),
                )
                .await;
        }
        Err(RuntimeError::OutcomeUnknown.into())
    }

    async fn observe_locked(
        &self,
        id: &str,
        starting: bool,
        submission_ambiguous: Option<bool>,
    ) -> R<Run> {
        let value = self.stored(id).await?;
        self.observe_value(value, starting, submission_ambiguous)
            .await
    }

    async fn observe_value(
        &self,
        mut value: run_store::StoredRun,
        starting: bool,
        submission_ambiguous: Option<bool>,
    ) -> R<Run> {
        self.verify_unit(&value.run)?;
        let before = value.clone();
        let paths = &self.execution()?.paths;
        let store = ExitStore::new(&paths.data_dir.join("runs"), &value.run.id)
            .internal("resolve execution result")?;
        let unit = Systemd
            .show(&value.run.unit)
            .await
            .internal("inspect execution unit")?;
        let mut current = store.current_attempt().internal("read execution attempt")?;
        let other = |id: &str| other_invocation(&value.run, id);
        let stale_unit = unit.invocation_id.as_deref().is_some_and(other);
        let failed = !stale_unit && unit.active_state == "failed";
        let personal = value.run.project_id.is_none();
        // Without a folder the wrapper never ran. Check the unit's identity before
        // keep_out can retire the current attempt and archive its exit.
        let no_folder = personal && failed && unit.main_status == Some(launch::NO_FOLDER_EXIT);
        if no_folder
            && unit.invocation_id != current
            && let Some(attempt) = unit.invocation_id.clone()
        {
            let store = store.clone();
            let recorded = tokio::task::spawn_blocking(move || {
                store.keep_out(&attempt, launch::NO_FOLDER_EXIT, ExitSource::Systemd)?;
                store.current_attempt()
            });
            match recorded.await {
                Ok(Ok(attempt)) => current = attempt,
                // The run ends all the same, only without its reason.
                _ => tracing::warn!("the end of a run without its folder is not recorded"),
            }
        }
        let record = store
            .current_exit(current.as_deref())
            .internal("read execution exit")?;
        let active = matches!(
            unit.active_state.as_str(),
            "active" | "activating" | "deactivating"
        );
        // Only the explicit replacement marker proves the disk still names the old attempt.
        let attempt = if active || no_folder {
            unit.invocation_id.clone().or(current)
        } else if starting
            && let Some(old) = current.as_deref()
            && other(old)
            && store.was_replaced(old).internal("read replaced attempt")?
        {
            value.run.attempt_id.clone()
        } else {
            current
        };
        let record = record.filter(|r| Some(&r.attempt_id) == attempt.as_ref());
        // An unrelated inactive unit cannot settle a claim. Only a matching
        // exit file can, including on startup without a notification.
        if attempt.as_deref().is_some_and(other) || (stale_unit && record.is_none()) {
            return Ok(value.run);
        }
        let new_attempt = value.run.attempt_id != attempt;
        value.run.attempt_id = attempt;
        if !stale_unit && unit.load_state != "not-found" {
            value.run.pid = unit.main_pid;
            value.run.restarts = unit.n_restarts;
        }
        if new_attempt {
            value.run.ready = false;
        }
        let mut unknown = false;
        let hit_limit = !stale_unit
            && start_limit_hit(
                &unit,
                personal,
                value.restart,
                value.start_limit.as_ref(),
                record.as_ref(),
            );
        if value.run.state != RunState::Stopped {
            let restart_pending = value.run.kind == RunKind::Service
                && !hit_limit
                && (unit.sub_state.starts_with("auto-restart")
                    || active
                        && record.as_ref().is_some_and(|exit| match value.restart {
                            RestartPolicy::No => false,
                            RestartPolicy::Always => true,
                            RestartPolicy::OnFailure => {
                                exit.code != Some(0) || exit.signal.is_some()
                            }
                        }));
            if hit_limit || failed {
                value.run.state = RunState::Failed;
                value.run.ended_ms = Some(
                    record
                        .as_ref()
                        .map_or_else(exit_record::now_ms, |r| r.ended_ms),
                );
            } else if restart_pending {
                value.run.state = RunState::Restarting;
                value.run.ended_ms = None;
                value.run.ready = false;
            } else if let Some(exit) = &record {
                value.run.state = if exit.code == Some(0) && exit.signal.is_none() {
                    RunState::Exited
                } else {
                    RunState::Failed
                };
                value.run.ended_ms = Some(exit.ended_ms);
            } else if active {
                value.run.state = RunState::Running;
                value.run.ended_ms = None;
            } else {
                if submission_ambiguous == Some(true) {
                    return Err(RuntimeError::OutcomeUnknown.into());
                }
                value.run.state = RunState::Failed;
                value.run.ended_ms.get_or_insert_with(exit_record::now_ms);
                // systemd may identify a replacement before its wrapper starts.
                unknown =
                    starting && unit.load_state == "not-found" && value.run.attempt_id.is_some();
            }
            value.run.exit = record;
        }
        if !value.run.state.is_live() {
            value.run.ready = false;
            value.run.pid = None;
        }
        let alert = if hit_limit && !value.start_limit_notified {
            value.start_limit_notified = true;
            Some(NotificationReason::StartLimit)
        } else if !hit_limit
            && before.run.state.is_live()
            && value.run.state == RunState::Failed
            && value.run.kind == RunKind::Service
            && value.restart != RestartPolicy::No
            && kept_out_of_folder(&unit, personal)
        {
            // It leaves the live states only once, so this is told only once.
            Some(NotificationReason::FolderChanged)
        } else {
            None
        };
        if value != before {
            let outcome = if unknown {
                ScheduleOutcome::Unknown
            } else {
                ScheduleOutcome::from_run_state(value.run.state)
            };
            let rev = match self.save_run_as(&value, outcome).await {
                // Initialization starts the worker that will persist this queued exit.
                Err(_) if starting && self.schedule_results.queued_exit(&value) => {
                    return Ok(value.run);
                }
                // The scheduled start already has a durable row and claim. A failed write
                // cannot undo the observation or make the worker finish it as unknown.
                Err(_) if submission_ambiguous.is_some() && value.schedule.is_some() => {
                    return Ok(value.run);
                }
                result => result?,
            };
            if let Some(reason) = alert {
                raise(&self.hub, rev, &service_notification(&value.run, reason));
            }
        }
        Ok(value.run)
    }
    pub(crate) async fn initialize_runs(self: &Arc<Self>) -> R<()> {
        if self.execution.is_none() {
            return Ok(());
        }
        self.reconcile_windows_copies().await?;
        let has_runs = self
            .db
            .read(run_store::has_any)
            .await
            .internal("check tracked executions")?;
        if has_runs {
            let instance = self.execution()?.paths.instance.as_str().to_owned();
            let pattern = format!("devbox-{instance}-run-*");
            let units: std::collections::HashSet<String> = Systemd
                .list_units(&pattern)
                .await
                .internal("list owned execution units")?
                .into_iter()
                .collect();
            let ids = self
                .db
                .read(move |tx| run_store::reconcile_candidate_ids(tx, &instance, &units))
                .await
                .internal("read reconcile candidate executions")?;
            for id in ids {
                match self.reconcile(&id, true).await {
                    Err(devbox_protocol::Fail::Domain(
                        RuntimeError::RunNotFound { .. } | RuntimeError::StateChanged,
                    )) => tracing::warn!("skipping inconsistent execution"),
                    result => {
                        result?;
                    }
                }
            }
        }
        self.settle_open_claims().await;
        let mut watcher_slot = self.run_watcher.lock().await;
        let cancel = CancellationToken::new();
        let stopped = cancel.clone();
        let service = self.clone();
        let mut changes = self.hub.subscribe("runtime.changed");
        let join = tokio::spawn(async move {
            let probes = async {
                let mut next_poll = None;
                loop {
                    let needs_poll = service
                        .db
                        .read(|tx| {
                            Ok(run_store::has_live_services(tx)?
                                || crate::windows_copy_store::needs_reconcile(tx)?)
                        })
                        .await
                        .unwrap_or(true);
                    let deadline =
                        polling_deadline(&mut next_poll, needs_poll, tokio::time::Instant::now())
                            .unwrap_or_else(|| {
                                tokio::time::Instant::now() + Duration::from_secs(86400)
                            });
                    tokio::select! {
                        _ = stopped.cancelled() => break,
                        event = changes.recv() => { if event.is_none() { break; } },
                        _ = tokio::time::sleep_until(deadline), if needs_poll => {
                            let started = std::time::Instant::now();
                            if service.reconcile_windows_copies().await.is_err() {tracing::warn!("Windows copy reconciliation unavailable");}
                            next_poll = Some(service.probe_cadence.next_poll(started).into());
                            if let Ok(ids) = service.db.read(run_store::live_service_ids).await {
                                for id in ids {
                                    if service.reconcile_one(&id).await.is_err() {
                                        tracing::warn!("service state reconciliation failed");
                                    }
                                }
                            }
                        }
                    }
                }
            };
            tokio::join!(probes, service.watch_exits(&stopped));
        });
        *watcher_slot = Some(crate::watch::WatchHandle { cancel, join });
        Ok(())
    }
}

fn polling_deadline(
    next: &mut Option<tokio::time::Instant>,
    active: bool,
    now: tokio::time::Instant,
) -> Option<tokio::time::Instant> {
    if active {
        next.get_or_insert(now + Duration::from_secs(10));
    } else {
        *next = None;
    }
    *next
}

/// The folder of a personal run was gone or another one at the last start.
fn kept_out_of_folder(unit: &devbox_core::systemd::UnitState, personal: bool) -> bool {
    personal
        && unit
            .main_status
            .is_some_and(|s| launch::FOLDER_EXITS.contains(&s))
}

fn start_limit_hit(
    unit: &devbox_core::systemd::UnitState,
    personal: bool,
    policy: RestartPolicy,
    limit: Option<&StartLimit>,
    exit: Option<&exit_record::ExitRecord>,
) -> bool {
    if unit.result == "start-limit-hit" {
        return true;
    }
    // Its folder, not the limit, ended the restarts of this service.
    if kept_out_of_folder(unit, personal) {
        return false;
    }
    let Some(limit) = limit else {
        return false;
    };
    if limit.burst == 0
        || limit.interval_sec == 0
        || unit.n_restarts < limit.burst
        || unit.active_state != "failed"
        || unit.sub_state != "failed"
    {
        return false;
    }
    // systemd can retain the previous invocation's Result when the automatic
    // restart job hits its start limit (systemd/systemd#32203).
    match unit.result.as_str() {
        "success" => {
            policy == RestartPolicy::Always
                && exit.is_some_and(|e| e.code == Some(0) && e.signal.is_none())
        }
        "exit-code" => {
            policy != RestartPolicy::No && exit.is_some_and(|e| e.code.is_some_and(|c| c != 0))
        }
        "signal" | "core-dump" => {
            policy != RestartPolicy::No && exit.is_some_and(|e| e.signal.is_some())
        }
        _ => false,
    }
}
/// Why a service is no longer started again.
fn service_notification(run: &Run, reason: NotificationReason) -> Notification {
    let what = match reason {
        NotificationReason::FolderChanged => "folder",
        _ => "start-limit",
    };
    Notification {
        id: format!("run-{}-{what}-{}", run.id, run.started_ms),
        project_id: run.project_id.clone(),
        run_id: Some(run.id.clone()),
        task: Some(run.def_id.clone()),
        reason,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn start_limit_notification_names_the_definition() {
        let run = Run {
            id: "r1".into(),
            project_id: Some("p".into()),
            def_id: "api".into(),
            kind: RunKind::Service,
            state: RunState::Failed,
            exit: None,
            started_ms: 42,
            ended_ms: None,
            restarts: 3,
            unit: "u".into(),
            ready: false,
            pid: None,
            port: None,
            attempt_id: None,
            graph_fingerprint: None,
            agent_id: None,
            windows: None,
        };
        let n = service_notification(&run, NotificationReason::StartLimit);
        assert_eq!(n.task.as_deref(), Some("api"));
        assert_eq!(n.id, "run-r1-start-limit-42");
        assert_eq!(n.project_id.as_deref(), Some("p"));
        assert_eq!(n.run_id.as_deref(), Some("r1"));
        assert!(matches!(n.reason, NotificationReason::StartLimit));
        // Both can be told of one run, so they do not share an ID.
        let folder = service_notification(&run, NotificationReason::FolderChanged);
        assert_eq!(folder.id, "run-r1-folder-42");
    }
    #[test]
    fn start_limit_fallback_requires_a_restartable_failure_and_enabled_limit() {
        let mut unit = devbox_core::systemd::UnitState {
            load_state: "loaded".into(),
            active_state: "failed".into(),
            sub_state: "failed".into(),
            result: "exit-code".into(),
            n_restarts: 3,
            main_pid: None,
            main_status: Some(1),
            invocation_id: Some("attempt".into()),
        };
        let mut limit = StartLimit {
            burst: 3,
            interval_sec: 60,
        };
        let exit = exit_record::ExitRecord {
            attempt_id: "attempt".into(),
            code: Some(1),
            signal: None,
            ended_ms: 1,
            by: exit_record::ExitSource::Wrapper,
            service_result: None,
        };
        assert!(start_limit_hit(
            &unit,
            false,
            RestartPolicy::OnFailure,
            Some(&limit),
            Some(&exit)
        ));
        assert!(!start_limit_hit(
            &unit,
            false,
            RestartPolicy::No,
            Some(&limit),
            Some(&exit)
        ));
        assert!(!start_limit_hit(
            &unit,
            false,
            RestartPolicy::OnFailure,
            Some(&limit),
            None
        ));
        limit.interval_sec = 0;
        assert!(!start_limit_hit(
            &unit,
            false,
            RestartPolicy::OnFailure,
            Some(&limit),
            Some(&exit)
        ));
        limit.interval_sec = 60;
        unit.n_restarts = 2;
        assert!(!start_limit_hit(
            &unit,
            false,
            RestartPolicy::OnFailure,
            Some(&limit),
            Some(&exit)
        ));
        unit.n_restarts = 3;
        unit.active_state = "activating".into();
        unit.sub_state = "auto-restart".into();
        assert!(!start_limit_hit(
            &unit,
            false,
            RestartPolicy::OnFailure,
            Some(&limit),
            Some(&exit)
        ));
        unit.active_state = "failed".into();
        unit.sub_state = "failed".into();
        unit.result = "resources".into();
        assert!(!start_limit_hit(
            &unit,
            false,
            RestartPolicy::OnFailure,
            Some(&limit),
            Some(&exit)
        ));
        unit.result = "start-limit-hit".into();
        assert!(start_limit_hit(
            &unit,
            false,
            RestartPolicy::OnFailure,
            Some(&limit),
            None
        ));
    }
    /// The wrapper's refusal ends the unit with 79, a folder systemd cannot enter with 200.
    #[test]
    fn a_personal_service_kept_out_of_its_folder_reached_no_start_limit() {
        let mut unit = devbox_core::systemd::UnitState {
            load_state: "loaded".into(),
            active_state: "failed".into(),
            sub_state: "failed".into(),
            result: "exit-code".into(),
            n_restarts: 7,
            main_pid: None,
            main_status: None,
            invocation_id: None,
        };
        let mut exit = exit_record::ExitRecord {
            attempt_id: "attempt".into(),
            code: Some(79),
            signal: None,
            ended_ms: 1,
            by: exit_record::ExitSource::Wrapper,
            service_result: None,
        };
        let limit = StartLimit::default();
        let hit = |unit: &_, personal, exit: &_| {
            let policy = RestartPolicy::OnFailure;
            start_limit_hit(unit, personal, policy, Some(&limit), Some(exit))
        };
        for (status, recorded) in [(79, 79), (200, 1)] {
            unit.main_status = Some(status);
            exit.code = Some(recorded);
            assert!(!hit(&unit, true, &exit), "{status}");
            // A project's command may end with the same code and is restarted.
            assert!(hit(&unit, false, &exit), "{status}");
        }
        // A personal command's own 79 leaves its unit with 1, so it is restarted as well.
        unit.main_status = Some(1);
        exit.code = Some(79);
        assert!(hit(&unit, true, &exit));
        unit.main_status = Some(79);
        unit.result = "start-limit-hit".into();
        assert!(hit(&unit, true, &exit), "systemd says so");
    }
    #[test]
    fn service_observation_deadline_survives_frequent_run_changes() {
        let now = tokio::time::Instant::now();
        let mut next = None;
        for seconds in 0..10 {
            assert_eq!(
                polling_deadline(&mut next, true, now + Duration::from_secs(seconds)),
                Some(now + Duration::from_secs(10))
            );
        }
        assert_eq!(
            polling_deadline(&mut next, false, now + Duration::from_secs(11)),
            None
        );
        assert_eq!(
            polling_deadline(&mut next, true, now + Duration::from_secs(100)),
            Some(now + Duration::from_secs(110))
        );
    }
}
