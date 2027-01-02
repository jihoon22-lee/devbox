//! Cross-domain orchestration. A saved definition never has execution authority.
//! Each delivery first wins a durable, versioned step claim on the app channel.
mod automation;
mod background;
mod dispatch;
mod flight;
mod preview;
#[cfg(test)]
mod tests;

use crate::state::Services;
use devbox_core::{Db, Hub};
use devbox_protocol::{Fail, Internal, Router};
use devbox_workflows::{StepState as S, WorkflowAction as A, WorkflowState as State, *};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tokio::sync::{Mutex, Notify};
use tokio_util::{sync::CancellationToken, task::TaskTracker};
use uuid::Uuid;

pub(super) use background::launch;

pub(super) struct Coordinator {
    store: WorkflowStore,
    /// Never held across Git, tool startup, or a wait for user input.
    writes: Mutex<()>,
    jobs: TaskTracker,
    flights: flight::Flights,
    ready: AtomicBool,
    wake: Notify,
}

impl Coordinator {
    pub(super) fn new(db: Db, hub: Arc<Hub>) -> Self {
        Self {
            store: WorkflowStore::new(db, hub),
            writes: Mutex::new(()),
            jobs: TaskTracker::new(),
            flights: flight::Flights::default(),
            ready: AtomicBool::new(true),
            wake: Notify::new(),
        }
    }

    fn admitting(&self) -> R<()> {
        if !self.ready.load(Ordering::Acquire) || self.jobs.is_closed() {
            return Err(WorkflowError::Busy.into());
        }
        Ok(())
    }

    pub(super) fn stop(&self) {
        self.jobs.close();
    }

    pub(super) async fn finish(&self) {
        self.jobs.wait().await;
    }
}

pub(super) fn register(r: Router<Services>) -> Router<Services> {
    automation::register(r)
        .register::<WorkflowsList, _, _>(|s, _, p| async move { s.workflows.store.list(p).await })
        .register::<WorkflowsDefinition, _, _>(|s, _, p| async move {
            s.workflows.store.definition(&p.id).await
        })
        .register::<WorkflowsRevision, _, _>(|s, _, p| async move {
            s.workflows.store.revision(p).await
        })
        .register::<WorkflowsSave, _, _>(|s, _, p| async move { save(&s, p).await })
        .register::<WorkflowsPreview, _, _>(
            |s, _, p| async move { preview::inspect(&s, &p.id).await },
        )
        .register::<WorkflowsStart, _, _>(|s, _, p| async move { start(&s, p).await })
        .register::<WorkflowsRun, _, _>(|s, _, p| async move { s.workflows.store.get(&p.id).await })
        .register::<WorkflowsPause, _, _>(|s, _, p| async move {
            control_run(&s, p, Control::Pause).await
        })
        .register::<WorkflowsResume, _, _>(|s, _, p| async move {
            control_run(&s, p, Control::Resume).await
        })
        .register::<WorkflowsCancel, _, _>(|s, _, p| async move {
            control_run(&s, p, Control::Cancel).await
        })
        .register::<WorkflowsConfirm, _, _>(|s, _, p| async move { confirm(&s, p).await })
}

async fn save(s: &Services, p: WorkflowDefinition) -> R<WorkflowDefinition> {
    validate(&p)?;
    preview::screen(s, &p).await?;
    s.workflows.store.save(p).await
}

async fn start(s: &Services, p: StartWorkflow) -> R<WorkflowRun> {
    let manager = &s.workflows;
    manager.admitting()?;
    if let Ok(run) = manager.store.get(&p.request_id).await {
        if p.id != run.definition.id
            || preview::stamp(s, &run.definition, &run.bindings)? != p.expect
        {
            return Err(WorkflowError::Changed.into());
        }
        return Ok(run);
    }
    let current = preview::inspect(s, &p.id).await?;
    if current.expect != p.expect {
        return Err(WorkflowError::Changed.into());
    }
    let candidate = new_run(
        p.request_id,
        current.definition,
        current.bindings,
        crate::now_ms(),
    );
    let _lock = manager.writes.lock().await;
    manager.admitting()?;
    let run = manager.store.create(candidate).await?;
    manager.wake.notify_one();
    Ok(run)
}

enum Control {
    Pause,
    Resume,
    Cancel,
}
async fn control_run(s: &Services, p: ControlWorkflow, action: Control) -> R<WorkflowRun> {
    let manager = &s.workflows;
    let _lock = manager.writes.lock().await;
    manager.admitting()?;
    let mut run = manager.store.get(&p.id).await?;
    if p.expect != run.change {
        return Err(WorkflowError::Changed.into());
    }
    match (action, run.state) {
        (Control::Pause, State::Active) => run.state = State::Paused,
        (Control::Resume, State::Paused) => {
            run.state = State::Active;
            settle(&mut run);
        }
        (Control::Cancel, State::Active | State::Paused | State::Unconfirmed) => {
            run.state = State::Cancelled;
            for row in &mut run.steps {
                if matches!(row.state, S::Pending | S::Awaiting) {
                    row.state = S::Skipped;
                }
            }
        }
        _ => return Err(WorkflowError::NotReady.into()),
    }
    let result = manager.store.update(run, crate::now_ms()).await?;
    manager.wake.notify_one();
    Ok(result)
}

fn confirmation_index(run: &WorkflowRun, p: &ConfirmWorkflow) -> R<usize> {
    if p.expect != run.change {
        return Err(WorkflowError::Changed.into());
    }
    let index = run
        .steps
        .iter()
        .position(|r| r.step == p.step)
        .ok_or(WorkflowError::InvalidInput)?;
    if run.state != State::Active || run.steps[index].state != S::Awaiting {
        return Err(WorkflowError::NotReady.into());
    }
    Ok(index)
}

async fn confirm(s: &Arc<Services>, p: ConfirmWorkflow) -> R<WorkflowRun> {
    let manager = &s.workflows;
    manager.admitting()?;
    let mut run = manager.store.get(&p.id).await?;
    let index = confirmation_index(&run, &p)?;
    if manager
        .store
        .grant_for_run(&run.id)
        .await?
        .is_some_and(|g| matches!(g.request.scope, AutomationScope::Task { .. }))
    {
        return Err(WorkflowError::NotReady.into());
    }
    let step = &run.definition.steps[index];
    let effect = p.approve && !matches!(step.action, A::Confirm { .. });
    if effect {
        preview::verify(s, &run, index).await?;
    }
    let _lock = manager.writes.lock().await;
    manager.admitting()?;
    if effect {
        return claim(s, run, index, "user".into(), None).await;
    }
    run.steps[index].state = if p.approve { S::Success } else { S::Failure };
    run.steps[index].detail = Some(
        if p.approve {
            "사용자가 확인했습니다."
        } else {
            "사용자가 거절했습니다."
        }
        .into(),
    );
    settle(&mut run);
    let result = manager.store.update(run, crate::now_ms()).await?;
    manager.wake.notify_one();
    Ok(result)
}

/// The caller holds writes. Limit admitted effects across windows, not just per graph.
async fn claim(
    s: &Arc<Services>,
    mut run: WorkflowRun,
    index: usize,
    cause: String,
    grant: Option<AutomationGrant>,
) -> R<WorkflowRun> {
    let manager = &s.workflows;
    manager.admitting()?;
    if manager.store.in_flight().await? >= 2 {
        return Err(WorkflowError::Busy.into());
    }
    let request = Uuid::new_v4();
    let worker = flight::Flight::start(s, request)?;
    let row = &mut run.steps[index];
    row.request_id = Some(request.to_string());
    row.cause = Some(cause);
    row.state = S::Dispatching;
    let saved = match grant {
        Some(authority) => {
            manager
                .store
                .claim_auto(run, authority, index, crate::now_ms())
                .await?
        }
        None => manager.store.update(run, crate::now_ms()).await?,
    };
    // Nothing below derives authority from the renderer being connected. If the
    // daemon dies between the commit and this spawn, recovery only looks up the id.
    let target = saved.clone();
    let owner = s.clone();
    manager.jobs.spawn(async move {
        let _guard = worker;
        dispatch::perform(&owner, &target, index, request).await;
    });
    Ok(saved)
}
