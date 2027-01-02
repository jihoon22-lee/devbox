//! Grant admission and closing share the workflow writer and revision.
//! Only an exact preflight of the pinned graph can be armed. Direct tasks
//! get an immutable, single-use graph in the same commit as their approval.
use super::*;
use crate::engine::validation::text;
use crate::{
    AutomationGrant as Grant, AutomationPhase as Phase, AutomationReason as Reason,
    AutomationScope as Scope, AutomationTrigger as Trigger, StepState as S, WorkflowAction as A,
    WorkflowError as Error, WorkflowState as State,
};
use rusqlite::OptionalExtension;

mod idle;
mod ledger;
mod queries;
mod transition;
pub(crate) use transition::approved_condition;
pub(super) use transition::update;

/// Recovery writes an observed run back through the same grant checks as a
/// new claim. Reject a damaged owner here, before it can stall other runs.
pub(super) fn recoverable(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Option<WorkflowRun>> {
    let run = records::get(tx, id)?;
    if let Some(value) = &run {
        ledger::bound(tx, value)?;
    }
    Ok(run)
}

/// After validating the receipt transition, a single-use graph has no future
/// work to resume. Only derive its final outcome. Never persist Active here.
pub(super) fn settle_direct(tx: &Transaction<'_>, run: &mut WorkflowRun) -> rusqlite::Result<()> {
    if run.state == State::Paused
        && run.steps.len() == 1
        && run.steps[0].request_id.is_some()
        && matches!(run.steps[0].state, S::Success | S::Failure | S::Unknown)
        && ledger::synthetic(tx, &run.id)?
    {
        run.state = State::Active;
        settle(run);
        if !matches!(run.state, State::Completed | State::Failed) {
            return invalid();
        }
    }
    Ok(())
}

fn hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

fn direct(g: &Grant) -> Option<&str> {
    match &g.request.scope {
        Scope::Task { task, .. } => Some(task),
        Scope::Workflow { .. } => None,
    }
}

fn selected(g: &Grant, key: &str) -> bool {
    match &g.request.scope {
        Scope::Task { .. } => key == "follow",
        Scope::Workflow { steps, .. } => steps.iter().any(|s| s == key),
    }
}

fn reset(g: &Grant) -> Option<i64> {
    matches!(
        g.request.scope,
        Scope::Task {
            trigger: Trigger::UsageReset {},
            ..
        }
    )
    .then_some(g.observation.point)
}

fn within(g: &Grant, time: i64) -> bool {
    time >= g.accepted_ms
        && time < g.request.expires_ms
        && g.request.not_before_ms.is_none_or(|start| time >= start)
        && reset(g).is_none_or(|point| time >= point)
}

fn validate_grant(g: &Grant) -> Result<(), Error> {
    g.request.validate(g.accepted_ms)?;
    opaque(&g.daemon_id)?;
    text(&g.observation.detail, 2048, true)?;
    if g.id != g.request.id
        || !hash(&g.expect)
        || !hash(&g.observation.key)
        || g.observation.point < 0
        || g.updated_ms < g.accepted_ms
        || g.version == 0
        || g.used > g.request.max_calls
        || g.deliveries.len() > 32
        || (g.phase == Phase::Armed && g.reason.is_some())
        || reset(g).is_some_and(|point| point <= g.accepted_ms || point >= g.request.expires_ms)
    {
        return Err(Error::InvalidInput);
    }
    match &g.request.scope {
        Scope::Workflow { run, .. } if run == &g.run_id => Ok(()),
        Scope::Task { trigger, .. }
            if g.run_id == g.id
                && (!matches!(trigger, Trigger::AtTime {})
                    || g.request.not_before_ms == Some(g.observation.point)) =>
        {
            Ok(())
        }
        _ => Err(Error::InvalidInput),
    }
}

fn stop_unissued(tx: &Transaction<'_>, mut run: WorkflowRun, now: i64) -> rusqlite::Result<()> {
    if matches!(run.state, State::Active | State::Paused)
        && run.steps.iter().all(|s| s.request_id.is_none())
    {
        let old = run.clone();
        run.state = State::Cancelled;
        for p in &mut run.steps {
            if matches!(p.state, S::Pending | S::Awaiting) {
                p.state = S::Skipped;
            }
        }
        if advance(tx, &old, run, now)?.is_err() {
            return invalid();
        }
    }
    Ok(())
}

impl WorkflowStore {
    pub async fn approve(
        &self,
        preview: AutomationPreview,
        daemon_id: String,
        now: i64,
    ) -> R<Grant> {
        let AutomationPreview {
            request,
            run,
            observation,
            expect,
            now_ms,
        } = preview;
        uuid(&request.id, true)?;
        self.commit(run.id.clone(), move |tx| {
            if let Some(existing) = ledger::by_id(tx, &request.id)? {
                return if existing.request == request && existing.expect == expect {
                    Ok(Err(Stop::Replay(existing)))
                } else {
                    reject(Error::Changed)
                };
            }
            let g = Grant {
                id: request.id.clone(),
                run_id: run.id.clone(),
                request,
                observation,
                expect,
                version: 1,
                daemon_id,
                accepted_ms: now,
                updated_ms: now,
                phase: Phase::Armed,
                reason: None,
                used: 0,
                deliveries: vec![],
            };
            if now_ms < 0 || now_ms > now {
                return reject(Error::Changed);
            }
            if let Err(e) = validate_grant(&g)
                .and_then(|()| admission::check(&run))
                .and_then(|()| g.request.check_run(&run))
            {
                return reject(e);
            }
            if tx
                .prepare_cached("SELECT 1 FROM workflow_grants WHERE run_id=?1")?
                .exists([&run.id])?
            {
                return reject(Error::Changed);
            }
            if let Some(task) = direct(&g) {
                if tx
                    .prepare_cached(
                        "SELECT 1 FROM workflow_grants WHERE task=?1 AND phase='armed'",
                    )?
                    .exists([task])?
                    || listing::live_count(tx)? >= MAX_LIVE
                {
                    return reject(Error::Busy);
                }
                if tx
                    .prepare_cached(
                        "SELECT 1 FROM workflow_runs WHERE id=?1
                        UNION ALL SELECT 1 FROM workflow_revisions WHERE id=?1
                        UNION ALL SELECT 1 FROM workflow_definitions WHERE id=?1",
                    )?
                    .exists([&g.id])?
                    || run
                        != new_run(
                            run.id.clone(),
                            run.definition.clone(),
                            run.bindings.clone(),
                            run.created_ms,
                        )
                {
                    return reject(Error::Changed);
                }
                let d = &run.definition;
                tx.execute(
                    "INSERT INTO workflow_revisions(id,version,name,body) VALUES (?1,?2,?3,?4)",
                    params![d.id, d.version, d.name, encode(d)?],
                )?;
                match records::write(tx, run, None)? {
                    Ok(_) => {}
                    Err(Stop::Reject(e)) => return reject(e),
                    Err(Stop::Replay(_)) => return invalid(),
                }
                tx.execute(
                    "UPDATE workflow_runs SET synthetic=1 WHERE id=?1",
                    [&g.run_id],
                )?;
            } else if records::get(tx, &run.id)?.as_ref() != Some(&run)
                || ledger::synthetic(tx, &run.id)?
            {
                return reject(Error::Changed);
            }
            ledger::insert(tx, &g)?;
            Ok(Ok(g))
        })
        .await
    }

    pub async fn revoke(&self, p: RevokeAutomation, now: i64) -> R<Grant> {
        self.finish_grant(&p.id, p.expect, Phase::Revoked, Reason::User, now)
            .await
    }

    pub async fn finish_grant(
        &self,
        id: &str,
        version: u32,
        phase: Phase,
        reason: Reason,
        now: i64,
    ) -> R<Grant> {
        uuid(id, true)?;
        if phase == Phase::Armed {
            return Err(Error::InvalidInput.into());
        }
        let id = id.to_owned();
        self.commit(id.clone(), move |tx| {
            let Some(mut g) = ledger::by_id(tx, &id)? else {
                return reject(Error::NotFound);
            };
            if g.version != version || g.phase != Phase::Armed {
                return reject(Error::Changed);
            }
            if direct(&g).is_some() {
                let Some(run) = records::get(tx, &g.run_id)? else {
                    return invalid();
                };
                stop_unissued(tx, run, now)?;
            }
            g.phase = phase;
            g.reason = Some(reason);
            ledger::save(tx, &mut g, now)?;
            Ok(Ok(g))
        })
        .await
    }
}
