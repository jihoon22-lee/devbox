//! A step may advance only from its stored predecessor. Deterministic transitions
//! (including record drafts and skipped branches) are recomputed, never trusted.
use super::*;
use crate::engine::{first, validation::text};
use crate::{StepState as S, WorkflowAction as A, WorkflowError as Error, WorkflowState as State};
use std::collections::HashSet;

type Checked = Result<(), Error>;
fn require(condition: bool) -> Checked {
    if condition {
        Ok(())
    } else {
        Err(Error::InvalidInput)
    }
}
pub(super) fn live(state: State) -> bool {
    matches!(state, State::Active | State::Paused | State::Unconfirmed)
}

fn binding(step: &WorkflowStep, value: &WorkflowBinding) -> Checked {
    require(
        step.id == value.step
            && value.marker.len() == 64
            && value
                .marker
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f')),
    )?;
    text(&value.detail, 2048, true)?;
    for (field, limit) in [
        (&value.project_id, 256),
        (&value.path, 4096),
        (&value.branch, 256),
        (&value.profile, 512),
        (&value.model, 512),
        (&value.permission, 2048),
    ] {
        if let Some(v) = field {
            text(v, limit, false)?;
        }
    }
    if let A::Agent { project_id, .. } | A::Check { project_id, .. } = &step.action {
        require(value.project_id.as_ref() == Some(project_id))?;
    }
    Ok(())
}

fn progress(p: &WorkflowProgress) -> Checked {
    match (&p.request_id, &p.cause) {
        (Some(id), Some(cause)) => {
            uuid(id, true)?;
            text(cause, 256, false)?;
        }
        (None, None) => {}
        _ => return Err(Error::InvalidInput),
    }
    for id in [&p.task, &p.run_id, &p.attempt_id].into_iter().flatten() {
        opaque(id)?;
    }
    if let Some(value) = &p.detail {
        text(value, 2048, true)?;
    }
    if let Some(value) = &p.draft {
        text(value, 16 * 1024, true)?;
    }
    Ok(())
}

fn external(action: &A, row: &WorkflowProgress) -> Checked {
    require(row.draft.is_none())?;
    if row.request_id.is_none() {
        return require(
            row.state == S::Failure
                && row.task.is_none()
                && row.run_id.is_none()
                && row.attempt_id.is_none(),
        );
    }
    require(matches!(
        row.state,
        S::Dispatching | S::Running | S::Success | S::Failure | S::Unknown | S::Unconfirmed
    ))?;
    let observed = matches!(row.state, S::Running | S::Success);
    match action {
        A::Agent { .. } => require(!observed || row.task.is_some()),
        A::FollowUp { task, .. } => require(
            row.task.as_ref().is_none_or(|id| id == task) && (!observed || row.task.is_some()),
        ),
        A::Check { .. } => require(!observed || row.run_id.is_some()),
        _ => Err(Error::InvalidInput),
    }
}

fn legal(run: &WorkflowRun, index: usize) -> Checked {
    let row = &run.steps[index];
    let step = &run.definition.steps[index];
    require(row.step == step.id)?;
    progress(row)?;
    if row.state == S::Pending {
        return require(
            run.state != State::Cancelled && *row == WorkflowProgress::pending(step.id.clone()),
        );
    }
    if row.state == S::Skipped && run.state == State::Cancelled {
        let mut skipped = WorkflowProgress::pending(step.id.clone());
        skipped.state = S::Skipped;
        return require(row == &skipped);
    }
    let start = first(run, index).ok_or(Error::InvalidInput)?;
    if start.state == S::Skipped || row.state == S::Awaiting {
        return require(*row == start && run.state != State::Cancelled);
    }
    match &step.action {
        A::Agent { .. } | A::FollowUp { .. } | A::Check { .. } => external(&step.action, row),
        A::Wait { .. } => require(
            row.task == start.task
                && row.run_id == start.run_id
                && row.request_id.is_none()
                && row.draft.is_none()
                && matches!(
                    row.state,
                    S::Running | S::Success | S::Failure | S::Unknown | S::Unconfirmed
                ),
        ),
        A::Confirm { .. } => require(
            matches!(row.state, S::Success | S::Failure)
                && row.request_id.is_none()
                && row.task.is_none()
                && row.run_id.is_none()
                && row.attempt_id.is_none()
                && row.draft.is_none(),
        ),
        A::Parallel {} | A::Branch { .. } | A::Record { .. } => require(*row == start),
    }
}

pub(super) fn check(run: &WorkflowRun) -> Checked {
    validate(&run.definition)?;
    uuid(&run.id, true)?;
    require(
        run.change > 0
            && run.definition.version > 0
            && run.created_ms >= 0
            && run.updated_ms >= run.created_ms
            && run.steps.len() == run.definition.steps.len()
            && run.bindings.len() == run.steps.len(),
    )?;
    let mut requests = HashSet::new();
    for (i, entry) in run.bindings.iter().enumerate() {
        binding(&run.definition.steps[i], entry)?;
        legal(run, i)?;
        if let Some(id) = &run.steps[i].request_id {
            require(requests.insert(id))?;
        }
    }
    let uncertain = run.steps.iter().any(|p| p.state == S::Unconfirmed);
    if run.state != State::Cancelled {
        require((run.state == State::Unconfirmed) == uncertain)?;
    }
    if matches!(run.state, State::Active | State::Completed | State::Failed) {
        let mut derived = run.clone();
        derived.state = State::Active;
        settle(&mut derived);
        require(derived == *run)?;
    }
    Ok(())
}

fn changed_step(
    old: &WorkflowProgress,
    next: &WorkflowProgress,
    action: &A,
    state: State,
) -> Checked {
    if old.step != next.step
        || [
            (&old.request_id, &next.request_id),
            (&old.cause, &next.cause),
            (&old.task, &next.task),
            (&old.run_id, &next.run_id),
            (&old.attempt_id, &next.attempt_id),
        ]
        .iter()
        .any(|(from, to)| from.is_some() && from != to)
    {
        return Err(Error::Changed);
    }
    if state == State::Cancelled
        && (old.request_id.is_none()
            || !matches!(old.state, S::Dispatching | S::Running | S::Unconfirmed))
    {
        return Err(Error::NotReady);
    }
    let permitted = match old.state {
        S::Awaiting if state == State::Active => match action {
            A::Confirm { .. } => matches!(next.state, S::Success | S::Failure),
            A::Agent { .. } | A::Check { .. } | A::FollowUp { .. } => {
                next.state == S::Dispatching
                    || (next.state == S::Failure && next.request_id.is_none())
            }
            _ => false,
        },
        S::Dispatching | S::Running | S::Unconfirmed => {
            old.request_id == next.request_id
                && old.cause == next.cause
                && matches!(
                    next.state,
                    S::Running | S::Success | S::Failure | S::Unknown | S::Unconfirmed
                )
        }
        _ => false,
    };
    if !permitted {
        return Err(Error::NotReady);
    }
    Ok(())
}

pub(super) fn transition(old: &WorkflowRun, next: &WorkflowRun) -> Checked {
    if old.id != next.id
        || old.change != next.change
        || old.definition != next.definition
        || old.bindings != next.bindings
        || old.created_ms != next.created_ms
        || old.steps.len() != next.steps.len()
    {
        return Err(Error::Changed);
    }
    if matches!(old.state, State::Completed | State::Failed)
        || (old.state == State::Cancelled && next.state != State::Cancelled)
        || (old.state == State::Unconfirmed
            && !matches!(
                next.state,
                State::Unconfirmed | State::Paused | State::Cancelled
            ))
    {
        return Err(Error::NotReady);
    }
    let mut replay = old.clone();
    if next.state == State::Cancelled && old.state != State::Cancelled {
        for p in &mut replay.steps {
            if matches!(p.state, S::Pending | S::Awaiting) {
                p.state = S::Skipped;
            }
        }
        return require(replay.steps == next.steps);
    }
    for (index, (from, to)) in old.steps.iter().zip(&next.steps).enumerate() {
        if from == to || from.state == S::Pending {
            continue;
        }
        if to.state == S::Dispatching && next.state != State::Active {
            return Err(Error::NotReady);
        }
        changed_step(from, to, &old.definition.steps[index].action, old.state)?;
        replay.steps[index] = to.clone();
    }
    replay.state = match next.state {
        State::Completed | State::Failed => State::Active,
        state => state,
    };
    settle(&mut replay);
    require(replay.state == next.state && replay.steps == next.steps)
}
