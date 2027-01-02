//! Read receipts and wait for results. There is intentionally no "send again"
//! operation in this loop. An unresolved delivery leaves its graph suspended.
use super::*;
use devbox_agents::workflow::WorkStatus;
use devbox_runtime::{Run, RunId, RunKind, RunState, evidence_model::RunOrigin};
use std::time::Duration;

pub(crate) fn launch(s: Arc<Services>, stop: CancellationToken) -> tokio::task::JoinHandle<()> {
    s.workflows.ready.store(false, Ordering::Release);
    tokio::spawn(async move {
        while !stop.is_cancelled() {
            if recover(&s).await.is_ok() {
                s.workflows.ready.store(true, Ordering::Release);
                break;
            }
            tracing::warn!("workflow receipts unavailable, leaving affected executions suspended");
            tokio::select! {_=stop.cancelled()=>return,_=tokio::time::sleep(Duration::from_secs(15))=>{}}
        }
        while !stop.is_cancelled() {
            let delay = tokio::select! {
                _=stop.cancelled()=>return,
                result=cycle(&s)=>result.unwrap_or(Some(Duration::from_secs(15))),
            };
            tokio::select! {
                _=stop.cancelled()=>return,
                _=s.workflows.wake.notified()=>{},
                _=tokio::time::sleep(delay.unwrap_or_default()),if delay.is_some()=>{},
            }
        }
    })
}

async fn cycle(s: &Arc<Services>) -> R<Option<Duration>> {
    let watching = tick(s).await?;
    let automatic = automation::tick(s).await?;
    Ok(watching.into_iter().chain(automatic).min())
}

/// A previous instance may have crashed on either side of every external
/// call. Pause first. The ticker reconciles even a stale Dispatching receipt.
pub(super) async fn recover(s: &Services) -> R<()> {
    let manager = &s.workflows;
    let _guard = manager.writes.lock().await;
    automation::recover(s).await?;
    for mut run in manager.store.live().await? {
        let mut changed = false;
        if run.state == State::Active {
            run.state = State::Paused;
            changed = true;
        }
        for row in &mut run.steps {
            if row.state == S::Dispatching {
                dispatch::uncertain(row);
                if run.state != State::Cancelled {
                    run.state = State::Unconfirmed;
                }
                changed = true;
            }
        }
        if changed {
            manager.store.update(run, crate::now_ms()).await?;
        }
    }
    Ok(())
}

/// A fresh read after slow observations makes cancellation, edits in another
/// window, a parallel step and a late result commute without losing a receipt.
pub(super) async fn apply(
    s: &Services,
    observed: &WorkflowRun,
    index: usize,
    next: WorkflowProgress,
) -> R<()> {
    if observed.steps[index] == next {
        return Ok(());
    }
    let manager = &s.workflows;
    let _guard = manager.writes.lock().await;
    let mut run = manager.store.get(&observed.id).await?;
    if run.steps.get(index) != Some(&observed.steps[index]) {
        return Ok(());
    }
    if run.state == State::Cancelled && next.request_id.is_none() {
        return Ok(());
    }
    run.steps[index] = next;
    if run.state != State::Cancelled {
        if run.steps.iter().any(|p| p.state == S::Unconfirmed) {
            run.state = State::Unconfirmed;
        } else if run.state == State::Unconfirmed {
            // A late acknowledgement is evidence, never authorization to resume.
            run.state = State::Paused;
        }
        settle(&mut run);
    }
    manager.store.update(run, crate::now_ms()).await?;
    manager.wake.notify_one();
    Ok(())
}

pub(super) async fn tick(s: &Services) -> R<Option<Duration>> {
    let mut delay = None;
    for run in s.workflows.store.live().await? {
        for (index, row) in run.steps.iter().enumerate() {
            if run.state == State::Cancelled && row.request_id.is_none() {
                continue;
            }
            match row.state {
                S::Dispatching => {
                    if !s.workflows.flights.contains(row) {
                        let mut lost = row.clone();
                        dispatch::uncertain(&mut lost);
                        apply(s, &run, index, lost).await?;
                    }
                    delay = Some(Duration::from_secs(2));
                    continue;
                }
                S::Running => delay = Some(Duration::from_secs(2)),
                S::Unconfirmed => {
                    delay.get_or_insert(Duration::from_secs(20));
                }
                _ => continue,
            }
            let mut next = row.clone();
            if observe(s, &run, index, &mut next).await.is_err() {
                dispatch::uncertain(&mut next);
            }
            apply(s, &run, index, next).await?;
        }
    }
    Ok(delay)
}

/// A failed start may link to a prerequisite for its logs. Only the requested
/// final node can supply a result. None means a confirmed manual replacement.
pub(super) async fn original_check(
    s: &Services,
    run: &WorkflowRun,
    index: usize,
) -> R<Option<Run>> {
    let row = &run.steps[index];
    let A::Check {
        project_id,
        definition,
        agent_step,
    } = &run.definition.steps[index].action
    else {
        return Err(WorkflowError::InvalidInput.into());
    };
    let request = row
        .request_id
        .as_deref()
        .ok_or(WorkflowError::Unconfirmed)?;
    let id = Uuid::parse_str(request)
        .map_err(|_| WorkflowError::Unconfirmed)?
        .simple()
        .to_string();
    if row.run_id.as_ref().is_some_and(|seen| *seen != id) {
        return Err(WorkflowError::Unconfirmed.into());
    }
    let value = execution(s, &id).await?;
    let task = match agent_step {
        Some(source) => {
            let first = run
                .steps
                .iter()
                .find(|p| p.step == *source && p.state == S::Success)
                .and_then(|p| p.task.as_ref())
                .ok_or(WorkflowError::Unconfirmed)?;
            if value.kind != RunKind::AgentTest {
                return Err(WorkflowError::Unconfirmed.into());
            }
            Some(first)
        }
        None if value.kind == RunKind::Task => None,
        None => return Err(WorkflowError::Unconfirmed.into()),
    };
    if value.id != id
        || value.def_id != *definition
        || value.agent_id.as_ref() != task
        || row.task.as_ref().is_some_and(|id| Some(id) != task)
        || value.project_id.as_ref() != Some(project_id)
    {
        return Err(WorkflowError::Unconfirmed.into());
    }
    let lineage = s
        .runs
        .lineage(RunId { run_id: id.clone() })
        .await
        .map_err(|_| WorkflowError::Unconfirmed)?;
    if lineage.run_id != id || lineage.started_ms != value.started_ms {
        return Err(WorkflowError::Unconfirmed.into());
    }
    // A manual restart replaces both the attempt and its lineage. Only
    // an already acknowledged check can retire its original receipt.
    if lineage.origin == RunOrigin::Direct
        && row.run_id.as_ref() == Some(&id)
        && row.task.as_ref() == task
        && let (Some(old), Some(new)) = (&row.attempt_id, &value.attempt_id)
        && !old.is_empty()
        && !new.is_empty()
        && old != new
    {
        return Ok(None);
    }
    if lineage.origin != RunOrigin::Workflow {
        return Err(WorkflowError::Unconfirmed.into());
    }
    Ok(Some(value))
}

async fn observe(
    s: &Services,
    run: &WorkflowRun,
    index: usize,
    row: &mut WorkflowProgress,
) -> R<()> {
    let step = &run.definition.steps[index];
    match &step.action {
        A::Check { .. } => {
            let Some(value) = original_check(s, run, index).await? else {
                row.state = S::Unknown;
                row.detail =
                    Some("검사가 다시 시작되어 원래 시도의 결과를 확인할 수 없습니다.".into());
                return Ok(());
            };
            row.run_id = Some(value.id.clone());
            row.task = value.agent_id.clone();
            observe_run(s, row, &value, true).await?;
        }
        A::Wait {
            target: WorkflowWait::Run { id },
        } => {
            let value = execution(s, id).await?;
            if !preview::same_wait(run, index, &preview::wait_run(&value)?)?
                || (value.attempt_id != row.attempt_id && row.attempt_id.is_some())
            {
                row.state = S::Unknown;
                row.detail = Some("선택한 실행의 시도가 달라졌습니다.".into());
            } else {
                observe_run(s, row, &value, false).await?;
            }
        }
        A::Agent { .. } | A::FollowUp { .. } | A::Wait { .. } => {
            if row.task.is_none() {
                let request = row.request_id.clone().ok_or(WorkflowError::Unconfirmed)?;
                row.task = match &step.action {
                    A::FollowUp { task, .. } => Some(task.clone()),
                    A::Agent { .. } => {
                        let p = preview::launch(step, preview::instruction(run, index)?, request)?;
                        s.agents
                            .started(p)
                            .await
                            .map_err(|_| WorkflowError::Unconfirmed)?
                            .filter(|v| v.same)
                            .map(|v| v.id)
                    }
                    _ => None,
                };
            }
            let id = row.task.as_deref().ok_or(WorkflowError::Unconfirmed)?;
            let status = match &step.action {
                A::Agent { .. } => s
                    .agents
                    .workflow_first(id)
                    .await
                    .map_err(|_| WorkflowError::Unconfirmed)?,
                A::FollowUp { .. } => s
                    .agents
                    .workflow_follow_up(
                        id,
                        row.request_id
                            .as_deref()
                            .ok_or(WorkflowError::Unconfirmed)?,
                    )
                    .await
                    .map_err(|_| WorkflowError::Unconfirmed)?,
                _ => {
                    let (key, status) = s
                        .agents
                        .workflow_wait(id)
                        .await
                        .map_err(|_| WorkflowError::Unconfirmed)?;
                    if !preview::same_wait(run, index, &key)? {
                        row.state = S::Unknown;
                        row.detail = Some("선택한 대화의 지시가 달라졌습니다.".into());
                        return Ok(());
                    }
                    status
                }
            };
            row.state = match status {
                WorkStatus::Running => S::Running,
                WorkStatus::Success => S::Success,
                WorkStatus::Failure => S::Failure,
                WorkStatus::Unknown => S::Unknown,
                WorkStatus::Unconfirmed => return Err(WorkflowError::Unconfirmed.into()),
            };
            row.detail = None;
        }
        _ => return Err(WorkflowError::InvalidInput.into()),
    }
    Ok(())
}

async fn execution(s: &Services, id: &str) -> R<Run> {
    s.runs
        .get(RunId { run_id: id.into() })
        .await
        .map(|v| v.run)
        .map_err(|_| WorkflowError::Unconfirmed.into())
}

#[tokio::test]
async fn an_unverified_failure_does_not_select_the_fix_branch_of_a_check() {
    use devbox_runtime::exit_record::{ExitRecord, ExitSource};
    let home = tempfile::tempdir().expect("fixture");
    let s = crate::build_services_for_test(home.path());
    let mut value = Run {
        id: "test-run".into(),
        project_id: Some("proj".into()),
        def_id: "check".into(),
        kind: RunKind::Task,
        state: RunState::Failed,
        exit: None,
        started_ms: 1,
        ended_ms: Some(100),
        restarts: 0,
        unit: "owned".into(),
        ready: false,
        pid: None,
        port: None,
        attempt_id: Some("one".into()),
        graph_fingerprint: None,
        agent_id: None,
        windows: None,
    };
    let mut row = WorkflowProgress::pending("wait".into());
    observe_run(&s, &mut row, &value, false)
        .await
        .expect("ordinary wait");
    assert_eq!(row.state, S::Failure);
    observe_run(&s, &mut row, &value, true)
        .await
        .expect("check");
    assert_eq!(row.state, S::Unknown);
    for (state, code) in [(RunState::Failed, 1), (RunState::Exited, 0)] {
        value.state = state;
        value.exit = Some(ExitRecord {
            attempt_id: "one".into(),
            code: Some(code),
            signal: None,
            ended_ms: 100,
            by: ExitSource::Wrapper,
            service_result: None,
        });
        observe_run(&s, &mut row, &value, true)
            .await
            .expect("no proof");
        assert_eq!(row.state, S::Unknown);
    }
}

async fn observe_run(s: &Services, row: &mut WorkflowProgress, value: &Run, check: bool) -> R<()> {
    if row.attempt_id.is_some() && row.attempt_id != value.attempt_id {
        return Err(WorkflowError::Unconfirmed.into());
    }
    row.attempt_id = value.attempt_id.clone();
    row.detail = None;
    if check && !value.state.is_live() {
        row.state = match automation::verified_outcome(s, value).await {
            Ok(Some(true)) => S::Success,
            Ok(Some(false)) => S::Failure,
            Ok(None) | Err(_) => {
                row.detail =
                    Some("실행은 종료했지만 현재 코드의 검사 결과를 확인할 수 없습니다.".into());
                S::Unknown
            }
        };
        return Ok(());
    }
    row.state = match value.state {
        RunState::Stopped => S::Unknown,
        RunState::Failed => S::Failure,
        RunState::Exited => {
            let Some(exit) = value
                .exit
                .as_ref()
                .filter(|e| Some(&e.attempt_id) == value.attempt_id.as_ref())
            else {
                return Err(WorkflowError::Unconfirmed.into());
            };
            if exit.code != Some(0) || exit.signal.is_some() {
                S::Failure
            } else {
                S::Success
            }
        }
        RunState::Running if !check && value.kind == RunKind::Service && value.ready => S::Success,
        _ => S::Running,
    };
    Ok(())
}
