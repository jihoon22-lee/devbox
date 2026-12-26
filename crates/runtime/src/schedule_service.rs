use crate::{
    owner::required,
    personal_schedule::bound_digest,
    schedule_model::ScheduleClaim,
    service::{project_error, publish_changed},
    *,
};
use chrono::{DateTime, Local, Utc};
use devbox_core::{
    CoreError,
    notify::{Notification, NotificationReason, raise},
};
use devbox_projects::TrustPreviewStatus;
use devbox_protocol::{Fail, Internal};

/// Keep the typed writer error until the scheduler has decided whether other
/// projects can still make progress in this scan.
#[derive(Debug)]
pub(crate) enum ScheduleFailure {
    Write(&'static str, CoreError),
    Other(Fail<RuntimeError>),
}

impl ScheduleFailure {
    pub(crate) fn writer_busy(&self) -> bool {
        use rusqlite::ErrorCode::{DatabaseBusy, DatabaseLocked};
        matches!(self, Self::Write(_, CoreError::Db(error))
            if matches!(error.sqlite_error_code(), Some(DatabaseBusy | DatabaseLocked)))
    }
}

impl From<Fail<RuntimeError>> for ScheduleFailure {
    fn from(error: Fail<RuntimeError>) -> Self {
        Self::Other(error)
    }
}

impl From<ScheduleFailure> for Fail<RuntimeError> {
    fn from(error: ScheduleFailure) -> Self {
        match error {
            ScheduleFailure::Write(context, cause) => Self::Internal(format!("{context}: {cause}")),
            ScheduleFailure::Other(error) => error,
        }
    }
}

pub(crate) fn next(def: &ScheduleDef, after: i64) -> R<Option<i64>> {
    let after =
        DateTime::<Utc>::from_timestamp_millis(after).ok_or_else(|| RuntimeError::DefInvalid {
            id: def.id.clone(),
            reason: "invalid schedule time".into(),
        })?;
    let result = if let Some(tz) = &def.tz {
        let tz: chrono_tz::Tz = tz.parse().map_err(|_| RuntimeError::DefInvalid {
            id: def.id.clone(),
            reason: "invalid timezone".into(),
        })?;
        cron::next_after(&def.cron, &tz, after)
    } else {
        cron::next_after(&def.cron, &Local, after)
    };
    result
        .map(|date| date.map(|date| date.timestamp_millis()))
        .map_err(|_| {
            RuntimeError::DefInvalid {
                id: def.id.clone(),
                reason: "invalid cron occurrence".into(),
            }
            .into()
        })
}
/// The next time a schedule shows: after its cursor, when the scheduler keeps
/// one for this very definition. A personal schedule not in use has none.
pub(crate) fn upcoming(
    def: &ScheduleDef,
    encoded: &str,
    state: Option<schedule_store::State>,
    consent: Option<ScheduleUse>,
    now: i64,
) -> R<Option<i64>> {
    if consent.is_some_and(|consent| consent != ScheduleUse::On) {
        return Ok(None);
    }
    let cursor = state
        .filter(|s| s.definition == encoded)
        .map_or(now, |s| s.cursor.max(now));
    next(def, cursor)
}
pub(crate) fn timestamp(ms: i64) -> String {
    DateTime::<Utc>::from_timestamp_millis(ms)
        .expect("validated schedule time")
        .to_rfc3339()
}
impl RuntimeService {
    pub(crate) async fn remove_schedule_state(
        &self,
        owner: &RunOwner,
        id: &str,
    ) -> Result<(), ScheduleFailure> {
        let owner = owner.clone();
        let id = id.to_owned();
        self.db
            .write(move |tx| schedule_store::remove(tx, &owner, &id))
            .await
            .map_err(|e| ScheduleFailure::Write("remove schedule cursor", e))?;
        Ok(())
    }

    /// Once per start: every execution unit was looked at, and nothing is claimed yet.
    pub(crate) async fn settle_open_claims(&self) {
        let mut captured = None;
        for delay in [0, 100, 400] {
            if delay != 0 {
                tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
            }
            if captured.is_none() {
                // No scheduler can start until this initial capture is complete.
                let Ok(open) = self.db.read(schedule_store::open_claims).await else {
                    continue;
                };
                if open.is_empty() {
                    return;
                }
                captured = Some(std::sync::Arc::new(open));
            }
            let snapshot = captured.clone().expect("startup claims");
            if self.settle_captured(snapshot).await.is_ok() {
                return;
            }
        }
        if let Some(snapshot) = captured {
            self.schedule_results.defer_open(snapshot);
        }
        tracing::warn!("open schedule claims are not settled");
    }

    pub(crate) async fn settle_captured(
        &self,
        snapshot: std::sync::Arc<Vec<schedule_store::Open>>,
    ) -> Result<(), CoreError> {
        let settled = self
            .db
            .write_checked(move |tx| {
                let owners = schedule_store::settle_open(tx, &snapshot)?;
                Ok(if owners.is_empty() {
                    Err(())
                } else {
                    Ok(owners)
                })
            })
            .await?;
        if let Ok((owners, rev)) = settled {
            for owner in owners {
                self.changed(&owner, rev);
            }
        }
        Ok(())
    }

    /// A read-only view of unresolved skips. No timers, authorization, launch
    /// preparation or event publication are involved in recovering a notice.
    pub async fn pending_schedule_notices(&self) -> R<PendingScheduleNotices> {
        let projects = self
            .db
            .read(schedule_store::pending_projects)
            .await
            .internal("read projects with pending schedule notices")?;
        let mut items = self.personal_schedule_notices().await;
        for project in projects {
            let owner = RunOwner::Project {
                id: project.clone(),
            };
            let _guard = self.owner_lock(&owner).await;
            let state = match self.projects.run_config_status(&project).await {
                Ok(state) if matches!(state.trust, TrustPreviewStatus::ApprovalRequired) => state,
                Ok(_) | Err(Fail::Domain(_)) => continue,
                Err(error) => return Err(project_error(error)),
            };
            // An edit may have removed and re-added a definition while we
            // waited. Read its marker together with the local definitions.
            let stamp = state.approval_stamp.unwrap_or_default();
            let (pending, local) = self
                .db
                .read(move |tx| {
                    Ok((
                        schedule_store::pending(tx, &owner, &stamp, state.approved_ms)?,
                        store::definitions(tx, &owner)?,
                    ))
                })
                .await
                .map_err(|_| Fail::Internal("read pending schedule definitions".into()))?;
            let Ok(merged) = merge(state.config.definitions(), local) else {
                continue;
            };
            for definition in &merged.defs {
                let RunDef::Schedule(schedule) = &definition.def else {
                    continue;
                };
                let Some(notice) = pending.get(&schedule.id) else {
                    continue;
                };
                if !merged.matches_schedule_notice(&notice.definition, definition.source, schedule)
                {
                    continue;
                }
                let claim = ScheduleClaim {
                    project_id: Some(project.clone()),
                    schedule_id: schedule.id.clone(),
                    at: notice.at,
                    task: schedule.task.clone(),
                };
                items.push(schedule_notification(
                    &claim,
                    ScheduleOutcome::SkippedTrust,
                    None,
                ));
            }
        }
        Ok(PendingScheduleNotices { items })
    }

    pub async fn schedules(&self, p: SchedulesQuery) -> R<SchedulesResult> {
        let owner = required(p.owner, p.project_id)?;
        // Personal work has no project file to read.
        let file = match owner.project_id() {
            Some(project_id) => {
                let state = self.projects.run_config_status(project_id).await;
                state.map_err(project_error)?.config.definitions()
            }
            None => Vec::new(),
        };
        let (local, _) = self.local(&owner).await?;
        let merged = merge(file, local)?;
        let folders = if owner == RunOwner::Personal {
            self.scheduled_folders(&merged).await
        } else {
            Default::default()
        };
        let mut items = Vec::new();
        for definition in &merged.defs {
            let encoded = serde_json::to_string(definition).internal("encode current schedule")?;
            if let RunDef::Schedule(def) = &definition.def {
                let personal = owner == RunOwner::Personal;
                let owner = owner.clone();
                let id = def.id.clone();
                let task = def.task.clone();
                let (state, last) = self
                    .db
                    .read(move |tx| {
                        Ok((
                            schedule_store::state(tx, &owner, &id)?,
                            schedule_store::last(tx, &owner, &id, &task)?,
                        ))
                    })
                    .await
                    .internal("read schedule status")?;
                let consent = personal.then(|| {
                    ScheduleUse::of(state.as_ref(), &bound_digest(&merged, def, &folders))
                });
                let now = Utc::now().timestamp_millis();
                items.push(ScheduleStatus {
                    id: def.id.clone(),
                    cron: def.cron.clone(),
                    next: upcoming(def, &encoded, state, consent, now)?.map(timestamp),
                    last: last.map(|(at, result, run_id)| ScheduleLast {
                        run_id,
                        at: timestamp(at),
                        result,
                    }),
                    consent,
                });
            }
        }
        Ok(SchedulesResult { items })
    }
    pub(crate) async fn finish_schedule(
        &self,
        claim: ScheduleClaim,
        outcome: ScheduleOutcome,
        run: Option<String>,
    ) -> Result<(), ScheduleFailure> {
        if self.schedule_results.terminal(&claim) {
            // A runner and its worker can report the same occurrence. The first result wins.
            return Ok(());
        }
        self.record_schedule_result(claim, outcome, run, None).await
    }

    pub(crate) async fn skip_unapproved_schedule(
        &self,
        claim: ScheduleClaim,
        stamp: String,
    ) -> Result<(), ScheduleFailure> {
        // A delayed write still settles this claim, but may only publish against
        // the definition and consent in place when the rejection was observed.
        let owner = RunOwner::of(claim.project_id.as_deref());
        let id = claim.schedule_id.clone();
        let rejection = self
            .db
            .read(move |tx| schedule_store::state(tx, &owner, &id))
            .await
            .ok()
            .flatten()
            .map(|expected| schedule_store::Rejection { stamp, expected });
        self.record_schedule_result(claim, ScheduleOutcome::SkippedTrust, None, rejection)
            .await
    }

    async fn record_schedule_result(
        &self,
        claim: ScheduleClaim,
        outcome: ScheduleOutcome,
        run: Option<String>,
        rejection: Option<schedule_store::Rejection>,
    ) -> Result<(), ScheduleFailure> {
        let result = self
            .persist_schedule_result(claim.clone(), outcome, run.clone(), rejection.clone())
            .await;
        if result.is_err() {
            self.schedule_results.defer(
                claim,
                crate::schedule_results::ResultWrite::Claim {
                    outcome,
                    run,
                    rejection,
                },
            );
        }
        result
    }

    pub(crate) async fn persist_schedule_result(
        &self,
        claim: ScheduleClaim,
        outcome: ScheduleOutcome,
        run: Option<String>,
        rejection: Option<schedule_store::Rejection>,
    ) -> Result<(), ScheduleFailure> {
        let event_claim = claim.clone();
        let event_run = run.clone();
        let hub = self.hub.clone();
        let area = self.area_rev.clone();
        self.db
            .write_checked_with_commit(
                move |tx| {
                    let (changed, mut alert) =
                        schedule_store::finish(tx, &claim, outcome, run.as_deref())?;
                    if changed && let Some(rejection) = rejection {
                        alert = schedule_store::mark_trust_notice(tx, &claim, &rejection)?;
                    }
                    Ok(Ok::<_, RuntimeError>((changed, alert)))
                },
                move |(changed, alert), rev| {
                    if *alert {
                        schedule_alert(&hub, rev, &event_claim, outcome, event_run);
                    }
                    if *changed {
                        let owner = RunOwner::of(event_claim.project_id.as_deref());
                        publish_changed(&hub, &area, &owner, rev);
                    }
                },
            )
            .await
            .map_err(|e| ScheduleFailure::Write("record schedule result", e))?
            .map_err(Fail::Domain)?;
        Ok(())
    }
}
pub(crate) fn schedule_alert(
    hub: &devbox_core::Hub,
    rev: u64,
    claim: &ScheduleClaim,
    outcome: ScheduleOutcome,
    run_id: Option<String>,
) {
    raise(hub, rev, &schedule_notification(claim, outcome, run_id));
}

pub(crate) fn schedule_notification(
    claim: &ScheduleClaim,
    outcome: ScheduleOutcome,
    run_id: Option<String>,
) -> Notification {
    // The app keeps the IDs it has shown: a project's must never change.
    let scope = claim.project_id.as_deref().unwrap_or("personal");
    let unapproved = outcome == ScheduleOutcome::SkippedTrust;
    Notification {
        id: format!("schedule-{scope}-{}-{}", claim.schedule_id, claim.at),
        project_id: claim.project_id.clone(),
        // A personal schedule is confirmed at its own row, so its notice leads there.
        task: Some(if run_id.is_none() && claim.project_id.is_none() {
            claim.schedule_id.clone()
        } else {
            claim.task.clone()
        }),
        run_id,
        reason: if unapproved {
            NotificationReason::ScheduleTrustRequired
        } else {
            NotificationReason::ScheduleFailed
        },
    }
}

#[cfg(test)]
#[test]
fn a_personal_notice_names_no_project() {
    let claim: ScheduleClaim =
        serde_json::from_str(r#"{"schedule_id":"daily","task":"backup","at":7}"#)
            .expect("a claim without a project");
    let notice = schedule_notification(&claim, ScheduleOutcome::Failed, None);
    assert_eq!(notice.id, "schedule-personal-daily-7");
    assert_eq!(notice.project_id, None);
}
