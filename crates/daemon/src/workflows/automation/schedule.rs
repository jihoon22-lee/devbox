//! Entirely daemon-owned. It observes approved identities and claims a step
//! exactly once. It never retries a delivery, reconstructs a prompt from an
//! event, or reads application drafts.
use super::*;

const REFRESH: Duration = Duration::from_secs(3);
const IDLE: Duration = Duration::from_secs(30);

async fn finish(s: &Services, g: &AutomationGrant, phase: Phase, reason: Reason) -> R<()> {
    let manager = &s.workflows;
    let _lock = manager.writes.lock().await;
    match manager
        .store
        .finish_grant(&g.id, g.version, phase, reason, crate::now_ms())
        .await
    {
        Ok(_) | Err(Fail::Domain(WorkflowError::Changed)) => Ok(()),
        Err(e) => Err(e),
    }
}

/// Called before normal receipt recovery, with the writer locked. Even a
/// grant restored from an earlier DB snapshot may never automatically resume.
pub(in crate::workflows) async fn recover(s: &Services) -> R<()> {
    let store = &s.workflows.store;
    for g in store.active_grants().await? {
        let unclear = g.deliveries.iter().any(|d| d.state == S::Dispatching);
        let (phase, reason) = if unclear {
            (Phase::Unconfirmed, Reason::Unconfirmed)
        } else {
            (Phase::Held, Reason::Restarted)
        };
        store
            .finish_grant(&g.id, g.version, phase, reason, crate::now_ms())
            .await?;
    }
    Ok(())
}

fn deadline(g: &AutomationGrant) -> i64 {
    let reset = matches!(
        g.request.scope,
        Scope::Task {
            trigger: T::UsageReset {},
            ..
        }
    )
    .then_some(g.observation.point);
    g.request
        .not_before_ms
        .into_iter()
        .chain(reset)
        .max()
        .unwrap_or(g.accepted_ms)
}

fn in_time(s: &Services, g: &AutomationGrant, now: i64) -> Result<(), Reason> {
    if g.phase != Phase::Armed || g.daemon_id != s.daemon_id {
        return Err(Reason::Restarted);
    }
    if now < g.updated_ms || now < g.accepted_ms {
        return Err(Reason::Missed);
    }
    if now >= g.request.expires_ms {
        return Err(Reason::Expired);
    }
    Ok(())
}

pub(super) fn slot(g: &AutomationGrant, run: &WorkflowRun) -> Option<usize> {
    // Claims from one grant enter a domain in order. Once accepted they
    // can run concurrently, without the next preview revoking an earlier
    // sibling that has yet to enter its transaction.
    if g.deliveries.iter().any(|d| d.state == S::Dispatching) {
        return None;
    }
    run.steps
        .iter()
        .position(|p| p.state == S::Awaiting && selected(&g.request.scope, &p.step))
}

async fn signal(
    s: &Services,
    g: &AutomationGrant,
    run: &WorkflowRun,
    index: usize,
    now: i64,
) -> R<Signal> {
    if g.run_id != run.id
        || run.state != State::Active
        || !selected(&g.request.scope, &run.steps[index].step)
    {
        return Ok(Signal::Hold(Reason::TargetChanged));
    }
    match g.request.scope {
        Scope::Task { .. } => {
            if authorization(s, &g.request, run, &g.observation)? != g.expect {
                return Ok(Signal::Hold(Reason::TargetChanged));
            }
            condition::task_signal(s, g, run, now).await
        }
        Scope::Workflow { .. } => predecessors::workflow_signal(s, g, run, index).await,
    }
}

async fn ready(
    s: &Services,
    g: &AutomationGrant,
    run: &WorkflowRun,
    index: usize,
    now: i64,
) -> R<Signal> {
    let event = signal(s, g, run, index, now).await?;
    let Signal::Due(key) = event else {
        return Ok(event);
    };
    if journal::duplicate(s, &key).await? {
        return Ok(Signal::Hold(Reason::Duplicate));
    }
    preview::verify(s, run, index).await?;
    Ok(Signal::Due(key))
}

async fn consider(s: &Arc<Services>, g: &AutomationGrant) -> R<Duration> {
    let now = crate::now_ms();
    if let Err(cause) = in_time(s, g, now) {
        let state = if cause == Reason::Expired {
            Phase::Expired
        } else {
            Phase::Held
        };
        finish(s, g, state, cause).await?;
        return Ok(IDLE);
    }
    let wait = deadline(g) - now;
    if wait > 0 {
        return Ok(Duration::from_millis(wait as u64).min(IDLE));
    }
    let manager = &s.workflows;
    let run = manager.store.get(&g.run_id).await?;
    let Some(index) = slot(g, &run) else {
        return Ok(REFRESH);
    };
    if manager.store.in_flight().await? >= 2 {
        return Ok(REFRESH);
    }
    let cause = match ready(s, g, &run, index, now)
        .await
        .unwrap_or_else(|e| Signal::Hold(reason(e)))
    {
        Signal::Waiting => return Ok(REFRESH),
        Signal::Hold(why) => {
            finish(s, g, Phase::Held, why).await?;
            return Ok(IDLE);
        }
        Signal::Due(id) => id,
    };
    let locked = manager.writes.lock().await;
    manager.admitting()?;
    // An independent step may have completed during the preview. A stale
    // check cannot install or invalidate authorization for another revision.
    if manager.store.get(&run.id).await? != run {
        return Ok(REFRESH);
    }
    let result = claim(s, run, index, cause, Some(g.clone())).await;
    drop(locked);
    match result {
        Ok(_) => manager.wake.notify_one(),
        Err(Fail::Domain(WorkflowError::Busy)) => return Ok(REFRESH),
        Err(e) => finish(s, g, Phase::Held, reason(e)).await?,
    }
    Ok(REFRESH)
}

pub(in crate::workflows) async fn tick(s: &Arc<Services>) -> R<Option<Duration>> {
    let manager = &s.workflows;
    manager.admitting()?;
    let mut wait = None;
    for grant in manager.store.active_grants().await? {
        let next = match consider(s, &grant).await {
            Ok(delay) => delay,
            Err(e) => {
                tracing::warn!("could not verify an automatic follow-up");
                finish(s, &grant, Phase::Held, reason(e)).await?;
                IDLE
            }
        };
        wait = Some(next.min(wait.unwrap_or(IDLE)));
    }
    Ok(wait)
}

/// Called after the SQL claim and final target review, **before** any
/// runtime, chat or worktree can accept the request. No claim in this daemon
/// can authorize a send with a stale, different or previously recorded cause.
pub(in crate::workflows) async fn admit(
    s: &Services,
    run: &WorkflowRun,
    index: usize,
    request: Uuid,
) -> R<()> {
    let g = s
        .workflows
        .store
        .grant_for_run(&run.id)
        .await?
        .ok_or(WorkflowError::Changed)?;
    let now = crate::now_ms();
    in_time(s, &g, now).map_err(|_| WorkflowError::NotReady)?;
    if deadline(&g) > now {
        return Err(WorkflowError::NotReady.into());
    }
    let Signal::Due(event) = signal(s, &g, run, index, now).await? else {
        return Err(WorkflowError::Changed.into());
    };
    let row = &run.steps[index];
    if row.cause.as_ref() != Some(&event)
        || !g.deliveries.iter().any(|d| {
            d.step == row.step
                && d.cause == event
                && d.request_id == request.to_string()
                && d.state == S::Dispatching
        })
    {
        return Err(WorkflowError::Changed.into());
    }
    journal::reserve(s, &g, event, request).await
}
