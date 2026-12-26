//! A personal schedule has no project file to approve. The user confirms the digest of what it
//! starts, and it runs only while the stored definitions still have that digest.
use crate::{
    folder_identity::FolderIds,
    graph::{GraphFailure, StartTarget},
    personal::stored_folder,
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
            Some(confirmed)
                if digest
                    .strip_suffix(":unavailable")
                    .is_some_and(|prefix| confirmed.starts_with(prefix)) =>
            {
                Self::Unavailable
            }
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
    found
        .map(|d| {
            let mut def = d.def.clone();
            // Legacy conflicts remain visible for repair. Confirmation checks them again.
            let _ = crate::personal_env::normalize(&mut def);
            def
        })
        .collect()
}

/// What the user has to have confirmed of a personal schedule, wherever it is read.
pub(crate) fn current_digest(merged: &MergedDefinitions, schedule: &ScheduleDef) -> String {
    digest(schedule, &steps(merged, schedule))
}

pub(crate) fn bound_digest(
    merged: &MergedDefinitions,
    schedule: &ScheduleDef,
    folders: &FolderIds,
) -> String {
    let steps = steps(merged, schedule);
    crate::schedule_digest::bind(&digest(schedule, &steps), &steps, folders)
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
}

impl Compared<'_> {
    fn bound(&self, folders: &FolderIds) -> String {
        crate::schedule_digest::bind(&self.digest, &self.steps, folders)
    }
    fn validate(&self, folders: &FolderIds) -> Result<(), RuntimeError> {
        for step in &self.steps {
            crate::personal_env::normalize(&mut step.clone())?;
            let path = stored_folder(step);
            if !folders.contains_key(path) {
                return Err(crate::folder_identity::changed(step.id(), path));
            }
        }
        Ok(())
    }
}

impl Stored {
    fn schedules(&self) -> impl Iterator<Item = Compared<'_>> {
        self.merged.defs.iter().filter_map(|definition| {
            let RunDef::Schedule(schedule) = &definition.def else {
                return None;
            };
            let state = self.states.get(&schedule.id);
            let steps = steps(&self.merged, schedule);
            let digest = digest(schedule, &steps);
            Some(Compared {
                definition,
                schedule,
                state,
                steps,
                digest,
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
        let folders = self.folder_ids(shown.steps.iter()).await;
        for step in &shown.steps {
            let path = stored_folder(step);
            if !folders.contains_key(path) {
                return Err(crate::folder_identity::changed(step.id(), path).into());
            }
        }
        let digest = shown.bound(&folders);
        let state = ScheduleUse::of(shown.state, &digest);
        let folder_changed = state == ScheduleUse::Changed
            && shown
                .state
                .and_then(|s| s.confirmed.as_ref())
                .is_some_and(|prior| prior.starts_with(&shown.digest));
        let answer = SchedulePreviewed {
            folder_changed: folder_changed.then_some(true),
            state,
            schedule: shown.schedule.clone(),
            steps: shown.steps,
            digest,
            next_ms,
        };
        check_size(&answer)?;
        Ok(answer)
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
        let seen = stored.schedule(&p.id).ok_or_else(|| changed(&p.id))?;
        let folders = self.folder_ids(seen.steps.iter()).await;
        seen.validate(&folders)?;
        if seen.bound(&folders) != p.digest {
            return Err(changed(&p.id).into());
        }

        let owner = RunOwner::Personal;
        let _guard = self.owner_lock(&owner).await;
        let stored = self.stored_schedules().await?;
        let found = stored
            .schedule(&p.id)
            .filter(|found| found.digest == seen.digest)
            .ok_or_else(|| changed(&p.id))?;
        let (id, digest) = (p.id.clone(), p.digest.clone());
        let ((), rev) = if ScheduleUse::of(found.state, &digest) == ScheduleUse::On {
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
                .internal("clear personal schedule notice")?
        } else {
            let definition =
                serde_json::to_string(found.definition).internal("encode confirmed schedule")?;
            let now = now();
            let confirmations = self.confirmations.clone();
            let schedule = id.clone();
            self.db
                .write_checked_with_durability(
                    true,
                    move |tx| {
                        schedule_store::confirm(tx, &id, &definition, now, &digest)?;
                        Ok(Ok::<_, RuntimeError>(()))
                    },
                    move |_, rev| {
                        confirmations
                            .lock()
                            .expect("schedule confirmations")
                            .insert(schedule, rev);
                    },
                )
                .await
                .internal("confirm personal schedule")??
        };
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
        claim: &ScheduleClaim,
    ) -> Result<PreparedGraph, GraphFailure> {
        // Another occurrence can advance the cursor while the folder is
        // opening. Only a new confirmation supersedes this consent.
        let generation = || {
            self.confirmations
                .lock()
                .expect("schedule confirmations")
                .get(&claim.schedule_id)
                .copied()
        };
        let before = generation();
        let stored = self.stored_schedules().await?;
        drop(held);
        // A deleted one has no digest, and no row that a notice could be kept in.
        let seen = stored
            .schedule(expected.def.id())
            .ok_or_else(|| GraphFailure::ApprovalRequired(String::new()))?;
        let folders = self.folder_ids(seen.steps.iter()).await;

        // Saving or deleting a definition can finish while a mount is answering.
        // Compare again under the same lock, then release it before preflight.
        let guard = self.owner_lock(&RunOwner::Personal).await;
        let current = self.stored_schedules().await?;
        let found = current
            .schedule(expected.def.id())
            .ok_or_else(|| GraphFailure::ApprovalRequired(String::new()))?;
        let digest = found.bound(&folders);
        if found.definition != expected
            || found.digest != seen.digest
            || found.validate(&folders).is_err()
            || ScheduleUse::of(seen.state, &digest) != ScheduleUse::On
            || ScheduleUse::of(found.state, &digest) != ScheduleUse::On
            || generation() != before
            || found.schedule.task != claim.task
            || found.schedule.id != claim.schedule_id
        {
            return Err(GraphFailure::ApprovalRequired(digest));
        }
        let occurrence = claim.clone();
        let pending = self
            .db
            .read(move |tx| schedule_store::pending_personal(tx, &occurrence))
            .await
            .internal("check personal occurrence")?;
        if !pending {
            return Err(GraphFailure::ApprovalRequired(digest));
        }
        if let Some(state) = found.state
            && let Some(notice) = state.notice_at.filter(|at| *at < claim.at)
        {
            let stamp = state.approval_stamp.clone();
            let id = claim.schedule_id.clone();
            let (cleared, rev) = self
                .db
                .write(move |tx| schedule_store::clear_restored(tx, &id, &stamp, notice, &digest))
                .await
                .internal("clear restored schedule notice")?;
            if cleared {
                self.changed(&RunOwner::Personal, rev);
            }
        }
        drop(guard);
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
        Ok(crate::graph::prepare_with_folders(
            self,
            &target,
            "/",
            only(found.steps),
            roots,
            folders,
        )
        .await?)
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
        if !stored
            .states
            .values()
            .any(|state| state.notice_at.is_some())
        {
            return Vec::new();
        }
        let folders = self.scheduled_folders(&stored.merged).await;
        let told = stored.schedules().filter_map(|found| {
            let state = found.state?;
            let at = state.notice_at?;
            let digest = found.bound(&folders);
            let same = state.approval_stamp == digest;
            if !matches!(
                ScheduleUse::of(Some(state), &digest),
                ScheduleUse::Changed | ScheduleUse::Unavailable
            ) || !same
            {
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

/// Count the escaped wire bytes without allocating a second copy of the graph.
/// The largest JSON response header has a ten-digit request id.
fn check_size(preview: &SchedulePreviewed) -> Result<(), RuntimeError> {
    use devbox_protocol::{frame::MAX_JSON_BYTES, message::ServerMessage};
    let envelope = ServerMessage::Response {
        id: u32::MAX,
        result: Some(serde_json::value::RawValue::NULL.to_owned()),
        error: None,
        diagnostic_id: None,
    };
    let overhead = serde_json::to_vec(&envelope)
        .expect("response envelope")
        .len()
        - 4;
    struct Budget(usize);
    impl std::io::Write for Budget {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0 = self
                .0
                .checked_sub(bytes.len())
                .ok_or_else(|| std::io::Error::other("preview too large"))?;
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    serde_json::to_writer(Budget(MAX_JSON_BYTES - overhead), preview)
        .map_err(|_| RuntimeError::ScheduleTooLarge)
}
