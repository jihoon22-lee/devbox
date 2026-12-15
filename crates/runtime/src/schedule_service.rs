use crate::{schedule_model::ScheduleClaim, service::project_error, *};
use chrono::{DateTime, Local, Utc};
use devbox_core::{
    CoreError,
    notify::{Notification, NotificationReason, raise},
};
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
pub(crate) fn timestamp(ms: i64) -> String {
    DateTime::<Utc>::from_timestamp_millis(ms)
        .expect("validated schedule time")
        .to_rfc3339()
}
impl RuntimeService {
    pub(crate) async fn remove_schedule_state(
        &self,
        project: &str,
        id: &str,
    ) -> Result<(), ScheduleFailure> {
        let project = project.to_owned();
        let id = id.to_owned();
        self.db
            .write(move |tx| schedule_store::remove(tx, &project, &id))
            .await
            .map_err(|e| ScheduleFailure::Write("remove schedule cursor", e))?;
        Ok(())
    }

    pub async fn schedules(&self, p: SchedulesQuery) -> R<SchedulesResult> {
        let state = self
            .projects
            .run_config_status(&p.project_id)
            .await
            .map_err(project_error)?;
        let (local, _) = self.local(&p.project_id).await?;
        let merged = merge(state.config.definitions(), local)?;
        let mut items = Vec::new();
        for definition in merged.defs {
            let encoded = serde_json::to_string(&definition).internal("encode current schedule")?;
            if let RunDef::Schedule(def) = definition.def {
                let project = p.project_id.clone();
                let id = def.id.clone();
                let (state, last) = self
                    .db
                    .read(move |tx| {
                        Ok((
                            schedule_store::state(tx, &project, &id)?,
                            schedule_store::last(tx, &project, &id)?,
                        ))
                    })
                    .await
                    .internal("read schedule status")?;
                let now = Utc::now().timestamp_millis();
                let cursor = state
                    .filter(|s| s.definition == encoded)
                    .map_or(now, |s| s.cursor.max(now));
                items.push(ScheduleStatus {
                    id: def.id.clone(),
                    cron: def.cron.clone(),
                    next: next(&def, cursor)?.map(timestamp),
                    last: last.map(|(at, result)| ScheduleLast {
                        at: timestamp(at),
                        result,
                    }),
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
        let event_claim = claim.clone();
        let event_run = run.clone();
        let hub = self.hub.clone();
        self.db
            .write_checked_with_commit(
                move |tx| {
                    Ok(Ok::<_, RuntimeError>(schedule_store::finish(
                        tx,
                        &claim,
                        outcome,
                        run.as_deref(),
                    )?))
                },
                move |(changed, alert), rev| {
                    if *alert {
                        schedule_alert(&hub, rev, &event_claim, outcome, event_run);
                    }
                    if *changed {
                        hub.publish::<RuntimeChanged>(
                            rev,
                            &RuntimeChange {
                                rev: rev.to_string(),
                                project_id: event_claim.project_id,
                            },
                        );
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
    raise(
        hub,
        rev,
        &Notification {
            id: format!(
                "schedule-{}-{}-{}",
                claim.project_id, claim.schedule_id, claim.at
            ),
            project_id: claim.project_id.clone(),
            task: Some(claim.task.clone()),
            run_id,
            reason: if outcome == ScheduleOutcome::SkippedTrust {
                NotificationReason::ScheduleTrustRequired
            } else {
                NotificationReason::ScheduleFailed
            },
        },
    );
}
