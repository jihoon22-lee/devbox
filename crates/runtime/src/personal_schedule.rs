//! A personal schedule has no project file to approve. The user confirms the digest of what it
//! starts, and it runs only while the stored definitions still have that digest.
use crate::{
    graph::{GraphFailure, StartTarget},
    personal::unchanged_folders,
    schedule_digest::digest,
    schedule_model::ScheduleClaim,
    schedule_service::{next, schedule_notification},
    schedule_store::State,
    *,
};
use chrono::Utc;
use devbox_core::{current_rev, notify::Notification};
use devbox_protocol::{Done, Fail, Internal};
use std::collections::HashMap;
use tokio::sync::OwnedMutexGuard;

// Lets a test hold a start right after its definitions were compared.
#[cfg(test)]
tokio::task_local!(pub(crate) static COMPARED: std::sync::Arc<[tokio::sync::Notify; 2]>);

impl ScheduleUse {
    pub(crate) fn of(state: Option<&State>, digest: &str) -> Self {
        match state.and_then(|state| state.confirmed.as_deref()) {
            None => Self::Off,
            Some(confirmed) if confirmed == digest => Self::On,
            Some(_) => Self::Changed,
        }
    }
}

/// What a personal schedule starts, in start order; its task is the last.
fn steps(merged: &MergedDefinitions, schedule: &ScheduleDef) -> Vec<RunDef> {
    let order = merged.order_for(&schedule.task);
    let found = order
        .iter()
        .filter_map(|id| merged.defs.iter().find(|d| d.def.id() == id));
    found.map(|d| d.def.clone()).collect()
}

/// What the user has to have confirmed of a personal schedule, wherever it is read.
pub(crate) fn current_digest(merged: &MergedDefinitions, schedule: &ScheduleDef) -> String {
    digest(schedule, &steps(merged, schedule))
}

/// The personal definitions and what is kept of their schedules, as of one moment.
struct Stored {
    merged: MergedDefinitions,
    states: HashMap<String, State>,
    rev: u64,
}

/// One schedule as it is stored, compared with what the user confirmed.
struct Compared<'a> {
    definition: &'a Definition,
    schedule: &'a ScheduleDef,
    state: Option<&'a State>,
    steps: Vec<RunDef>,
    digest: String,
    consent: ScheduleUse,
}

impl Stored {
    fn schedules(&self) -> impl Iterator<Item = Compared<'_>> {
        self.merged.defs.iter().filter_map(|definition| {
            let RunDef::Schedule(schedule) = &definition.def else {
                return None;
            };
            let state = self.states.get(&schedule.id);
            let digest = current_digest(&self.merged, schedule);
            let consent = ScheduleUse::of(state, &digest);
            Some(Compared {
                definition,
                schedule,
                state,
                steps: steps(&self.merged, schedule),
                digest,
                consent,
            })
        })
    }
    fn schedule(&self, id: &str) -> Option<Compared<'_>> {
        self.schedules().find(|found| found.schedule.id == id)
    }
}

/// Exactly the compared steps, for the check of their folders and for the start.
fn only(steps: Vec<RunDef>) -> MergedDefinitions {
    let source = DefinitionSource::ThisPc;
    MergedDefinitions {
        defs: steps
            .into_iter()
            .map(|def| Definition { source, def })
            .collect(),
        shadowed: Vec::new(),
    }
}

fn changed(id: &str) -> RuntimeError {
    RuntimeError::ScheduleChanged { id: id.into() }
}

impl RuntimeService {
    async fn stored_schedules(&self) -> R<Stored> {
        let (local, states, rev) = self
            .db
            .read(|tx| {
                let owner = RunOwner::Personal;
                let local = store::definitions(tx, &owner)?;
                let mut states = HashMap::new();
                for def in &local {
                    if let RunDef::Schedule(schedule) = def
                        && let Some(state) = schedule_store::state(tx, &owner, &schedule.id)?
                    {
                        states.insert(schedule.id.clone(), state);
                    }
                }
                Ok((local, states, current_rev(tx)?))
            })
            .await
            // The cause may quote what is stored, and an internal error is logged.
            .map_err(|_| Fail::Internal("read personal schedules".into()))?;
        Ok(Stored {
            merged: merge(Vec::new(), local)?,
            states,
            rev,
        })
    }

    pub async fn schedule_preview(&self, p: PersonalScheduleId) -> R<SchedulePreviewed> {
        let stored = self.stored_schedules().await?;
        let shown = stored
            .schedule(&p.id)
            .ok_or_else(|| RuntimeError::DefInvalid {
                id: p.id.clone(),
                reason: "definition not found".into(),
            })?;
        let mut next_ms = Vec::new();
        let mut after = Utc::now().timestamp_millis();
        while next_ms.len() < 3
            && let Some(at) = next(shown.schedule, after)?
        {
            next_ms.push(at);
            after = at;
        }
        Ok(SchedulePreviewed {
            state: shown.consent,
            schedule: shown.schedule.clone(),
            steps: shown.steps,
            digest: shown.digest,
            next_ms,
        })
    }

    pub async fn schedule_use(&self, p: UseSchedule) -> R<Done> {
        self.confirm_schedule(p, || Utc::now().timestamp_millis())
            .await
    }

    /// The digest names the folders too, so they are checked before the lock is taken: one
    /// that does not answer holds up no schedule.
    pub(crate) async fn confirm_schedule(
        &self,
        p: UseSchedule,
        now: impl Fn() -> i64 + Send,
    ) -> R<Done> {
        let stored = self.stored_schedules().await?;
        let seen = stored
            .schedule(&p.id)
            .filter(|found| found.digest == p.digest)
            .ok_or_else(|| changed(&p.id))?;
        if seen.consent != ScheduleUse::On {
            let order: Vec<_> = seen.steps.iter().map(|def| def.id().to_owned()).collect();
            unchanged_folders(self.folders, &only(seen.steps), &order).await?;
        }

        let owner = RunOwner::Personal;
        let _guard = self.owner_lock(&owner).await;
        let stored = self.stored_schedules().await?;
        let found = stored
            .schedule(&p.id)
            .filter(|found| found.digest == p.digest)
            .ok_or_else(|| changed(&p.id))?;
        let (id, digest) = (p.id.clone(), p.digest.clone());
        let written = if found.consent == ScheduleUse::On {
            // Its next time stays: one that just came must not be passed over.
            if found.state.is_none_or(|state| state.notice_at.is_none()) {
                return Ok(Done {
                    rev: stored.rev.to_string(),
                });
            }
            self.db
                .write(move |tx| {
                    schedule_store::clear_notice(tx, &RunOwner::Personal, &id, &digest)
                })
                .await
        } else {
            let definition =
                serde_json::to_string(found.definition).internal("encode confirmed schedule")?;
            let now = now();
            self.db
                .write(move |tx| schedule_store::confirm(tx, &id, &definition, now, &digest))
                .await
        };
        let ((), rev) = written.internal("confirm personal schedule")?;
        self.changed(&owner, rev);
        Ok(Done {
            rev: rev.to_string(),
        })
    }

    /// Read again after the claim, together with what was confirmed: the schedule must still be
    /// the one whose time was claimed. What was compared is what starts, so a change saved from
    /// here on waits for the next time. `held` is the personal lock of the scan that claimed.
    pub(crate) async fn authorize_confirmed(
        &self,
        expected: &Definition,
        held: OwnedMutexGuard<()>,
    ) -> Result<PreparedGraph, GraphFailure> {
        let stored = self.stored_schedules().await?;
        drop(held);
        // A deleted one has no digest, and no row that a notice could be kept in.
        let found = stored
            .schedule(expected.def.id())
            .ok_or_else(|| GraphFailure::ApprovalRequired(String::new()))?;
        if found.definition != expected || found.consent != ScheduleUse::On {
            return Err(GraphFailure::ApprovalRequired(found.digest));
        }
        #[cfg(test)]
        if let Ok(gate) = COMPARED.try_with(std::sync::Arc::clone) {
            gate[0].notify_one();
            gate[1].notified().await;
        }
        let target = StartTarget {
            owner: RunOwner::Personal,
            id: found.schedule.task.clone(),
            worktree: None,
        };
        let roots = std::slice::from_ref(&target.id);
        // Every stored folder is absolute, so the root leaves it as it is.
        Ok(crate::graph::prepare(self, &target, "/", only(found.steps), roots).await?)
    }

    /// The skips of changed schedules that the user was told of and has not answered.
    /// Empty when they cannot be read: that must not hide what the projects have to say.
    pub(crate) async fn personal_schedule_notices(&self) -> Vec<Notification> {
        let stored = match self.stored_schedules().await {
            Ok(stored) => stored,
            Err(error) => {
                if matches!(error, Fail::Internal(_)) {
                    tracing::warn!("personal schedules are unreadable, so are their notices");
                }
                return Vec::new();
            }
        };
        let told = stored.schedules().filter_map(|found| {
            let state = found.state?;
            let at = state.notice_at?;
            let same = state.approval_stamp == found.digest;
            if found.consent != ScheduleUse::Changed || !same {
                return None;
            }
            let claim = ScheduleClaim {
                project_id: None,
                schedule_id: found.schedule.id.clone(),
                task: found.schedule.task.clone(),
                at,
            };
            Some(schedule_notification(
                &claim,
                ScheduleOutcome::SkippedTrust,
                None,
            ))
        });
        told.collect()
    }
}
