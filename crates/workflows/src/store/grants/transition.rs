//! Compare the exact approved run and every earlier delivery before granting
//! one new claim. Subsequent observations can settle that receipt, never reissue it.
use super::*;

fn in_progress(g: &Grant) -> bool {
    g.deliveries.iter().any(|d| d.state == S::Dispatching)
}

fn request_for(
    old: &WorkflowRun,
    next: &WorkflowRun,
    index: usize,
    g: &Grant,
    now: i64,
) -> Result<AutomationDelivery, Error> {
    if g.phase != Phase::Armed
        || old.state != State::Active
        || !within(g, now)
        || now < g.updated_ms
    {
        return Err(Error::NotReady);
    }
    let row = next.steps.get(index).ok_or(Error::InvalidInput)?;
    let Some(previous) = old.steps.get(index) else {
        return Err(Error::InvalidInput);
    };
    if previous.state != S::Awaiting
        || previous.step != row.step
        || !selected(g, &row.step)
        || g.deliveries.iter().any(|d| d.step == row.step)
    {
        return Err(Error::Changed);
    }
    let request = row.request_id.as_deref().ok_or(Error::InvalidInput)?;
    uuid(request, true)?;
    let cause = row
        .cause
        .as_deref()
        .filter(|c| ledger::cause(c))
        .ok_or(Error::InvalidInput)?;
    let mut allowed = old.clone();
    allowed.steps[index].state = S::Dispatching;
    allowed.steps[index].cause = row.cause.clone();
    allowed.steps[index].request_id = row.request_id.clone();
    if allowed != *next {
        return Err(Error::Changed);
    }
    let model_call = ledger::model_call(&old.definition.steps[index].action);
    if model_call && g.used >= g.request.max_calls {
        // A simultaneous sibling may still need to consume its already reserved slot.
        return Err(if in_progress(g) {
            Error::Busy
        } else {
            Error::Limit
        });
    }
    Ok(AutomationDelivery {
        step: row.step.clone(),
        request_id: request.into(),
        cause: cause.into(),
        at_ms: now,
        model_call,
        state: S::Dispatching,
    })
}

impl WorkflowStore {
    pub async fn claim_auto(
        &self,
        run: WorkflowRun,
        mut grant: Grant,
        index: usize,
        now: i64,
    ) -> R<WorkflowRun> {
        uuid(&run.id, true)?;
        self.commit(run.id.clone(), move |tx| {
            let Some(old) = records::get(tx, &run.id)? else {
                return reject(Error::NotFound);
            };
            if ledger::bound(tx, &old)?.as_ref() != Some(&grant) {
                return reject(Error::Changed);
            }
            let delivery = match request_for(&old, &run, index, &grant, now) {
                Ok(d) => d,
                Err(e) => return reject(e),
            };
            let saved = match advance(tx, &old, run, now)? {
                Ok(saved) => saved,
                Err(stop) => return Ok(Err(stop)),
            };
            if tx.execute(
                "UPDATE workflow_deliveries SET grant_id=?1,at_ms=?2,model_call=?3
                 WHERE request=?4 AND cause=?5 AND run_id=?6 AND step=?7 AND grant_id IS NULL",
                params![
                    grant.id,
                    now,
                    delivery.model_call,
                    delivery.request_id,
                    delivery.cause,
                    grant.run_id,
                    delivery.step
                ],
            )? != 1
            {
                return reject(Error::Changed);
            }
            grant.used += u32::from(delivery.model_call);
            grant.deliveries.push(delivery);
            ledger::save(tx, &mut grant, now)?;
            Ok(Ok(saved))
        })
        .await
    }
}

fn closing(g: &Grant, old: &WorkflowRun, next: &WorkflowRun) -> Option<(Phase, Option<Reason>)> {
    let uncertain = g.deliveries.iter().any(|d| d.state == S::Unconfirmed);
    if g.phase == Phase::Consumed && uncertain {
        return Some((Phase::Unconfirmed, Some(Reason::Unconfirmed)));
    }
    if g.phase == Phase::Unconfirmed
        && !uncertain
        && old
            .steps
            .iter()
            .any(|p| p.state == S::Unconfirmed && p.cause.as_deref().is_some_and(ledger::cause))
    {
        // A late receipt resolves the warning, never the original permission.
        return Some((Phase::Consumed, None));
    }
    if g.phase != Phase::Armed {
        return None;
    }
    match next.state {
        State::Paused => return Some((Phase::Held, Some(Reason::Paused))),
        State::Cancelled => return Some((Phase::Revoked, Some(Reason::Stopped))),
        State::Unconfirmed if uncertain => {
            return Some((Phase::Unconfirmed, Some(Reason::Unconfirmed)));
        }
        State::Unconfirmed => return Some((Phase::Held, Some(Reason::Unknown))),
        _ => {}
    }
    // Manual approval or refusal of one of the selected steps intervenes in the
    // pre-authorized sequence. Ordinary gates and unrelated siblings do not.
    if old
        .steps
        .iter()
        .zip(&next.steps)
        .any(|(a, b)| selected(g, &a.step) && a.state == S::Awaiting && a != b)
    {
        return Some((Phase::Held, Some(Reason::User)));
    }
    let remaining = next
        .steps
        .iter()
        .any(|p| selected(g, &p.step) && matches!(p.state, S::Pending | S::Awaiting));
    (!remaining && !in_progress(g)).then_some((Phase::Consumed, None))
}

pub(crate) fn update(
    tx: &Transaction<'_>,
    old: &WorkflowRun,
    mut next: WorkflowRun,
    now: i64,
) -> Write<WorkflowRun> {
    let grant = ledger::bound(tx, old)?;
    let task = grant.as_ref().and_then(direct).is_some();
    for (a, b) in old.steps.iter().zip(&next.steps) {
        if a.request_id.is_none()
            && b.request_id.is_some()
            && (task || !matches!(b.cause.as_deref(), Some("manual" | "user")))
        {
            return reject(Error::NotReady);
        }
    }
    // A direct follow-up is not a reusable user workflow. On recovery or
    // pause, retire a still unissued synthetic run along with its grant.
    if task
        && old.steps[0].state == S::Awaiting
        && next.state == State::Paused
        && next.steps == old.steps
    {
        next.state = State::Cancelled;
        next.steps[0].state = S::Skipped;
    }
    let saved = match advance(tx, old, next, now)? {
        Ok(saved) => saved,
        Err(stop) => return Ok(Err(stop)),
    };
    if let Some(mut g) = grant {
        let mut changed = false;
        for d in &mut g.deliveries {
            let Some(row) = saved.steps.iter().find(|p| p.step == d.step) else {
                return invalid();
            };
            changed |= d.state != row.state;
            d.state = row.state;
        }
        if let Some((phase, reason)) = closing(&g, old, &saved) {
            g.phase = phase;
            g.reason = reason;
            changed = true;
        }
        if changed {
            ledger::save(tx, &mut g, now)?;
        }
    }
    Ok(Ok(saved))
}

/// None means no authority. Hand the chat actor the observed condition
/// to compare to the current conversation in this very transaction.
pub(crate) fn approved_condition(
    tx: &Transaction<'_>,
    run: &str,
    step: &str,
    request: &str,
    cause: &str,
    now: i64,
) -> rusqlite::Result<Option<DeliveryCondition>> {
    let Some(g) = ledger::by_run(tx, run)? else {
        return Ok(None);
    };
    if g.phase != Phase::Armed
        || !within(&g, now)
        || !selected(&g, step)
        || !g.deliveries.iter().any(|d| {
            d.step == step
                && d.request_id == request
                && d.cause == cause
                && d.state == S::Dispatching
                && d.at_ms <= now
        })
    {
        return Ok(None);
    }
    let reset_ms = reset(&g);
    let delegation = match &g.request.scope {
        Scope::Task {
            trigger: Trigger::Delegation { child },
            ..
        } => Some(DelegationCondition {
            child: child.clone(),
            point: g.observation.point,
            accepted_ms: g.accepted_ms,
            cause: cause.into(),
        }),
        _ => None,
    };
    let prerequisite = match g.request.scope {
        Scope::Task {
            trigger: Trigger::Prerequisite { task },
            ..
        } => Some((task, g.observation.key)),
        _ => None,
    };
    Ok(Some(DeliveryCondition {
        delegation,
        reset_ms,
        prerequisite,
    }))
}
