//! The only path from a workflow receipt to an agent or runtime. A transport
//! failure never schedules a second attempt. Recovery has no access to send().
use super::{preview::Permit, *};
use devbox_agents::{AgentTest, AgentsError};
use devbox_runtime::{AgentTestRequest, Run, RuntimeError};

fn failed(row: &mut WorkflowProgress, detail: &str) {
    row.state = S::Failure;
    row.detail = Some(detail.into());
}

pub(super) fn uncertain(row: &mut WorkflowProgress) {
    row.state = S::Unconfirmed;
    row.detail =
        Some("접수 여부나 결과를 확인할 수 없습니다. 자동으로 다시 보내지 않습니다.".into());
}

pub(super) async fn perform(s: &Arc<Services>, run: &WorkflowRun, index: usize, request: Uuid) {
    let original = &run.steps[index];
    let mut row = original.clone();
    if let Err(error) = send(s, run, index, request, &mut row).await {
        match error {
            Fail::Domain(WorkflowError::Unconfirmed) | Fail::Internal(_) => uncertain(&mut row),
            Fail::Domain(WorkflowError::Sensitive) => failed(
                &mut row,
                "가릴 내용과 비밀 보관함을 확인하세요. 전송하지 않았습니다.",
            ),
            _ => failed(
                &mut row,
                "대상이나 승인이 달라졌거나 작업을 시작할 수 없습니다. 다시 검토하세요.",
            ),
        }
    }
    if background::apply(s, run, index, row).await.is_err() {
        tracing::warn!("workflow delivery requires receipt reconciliation");
    }
    s.workflows.wake.notify_one();
}

/// A cancellation or pause that won while the potentially slow preflight ran
/// must not initiate a delivery. Already accepted agent work belongs to that task.
async fn admitted(s: &Services, run: &WorkflowRun, index: usize) -> R<()> {
    let manager = &s.workflows;
    let current = manager.store.get(&run.id).await.map_err(before_send)?;
    manager.admitting()?;
    if current.state != State::Active
        || current.steps.get(index) != Some(&run.steps[index])
        || current.steps[index].state != S::Dispatching
    {
        return Err(WorkflowError::Changed.into());
    }
    Ok(())
}

// No external operation has happened yet. A refusal here does not need
// receipt recovery, even if the private marker could not be synchronized.
fn before_send(error: Fail<WorkflowError>) -> Fail<WorkflowError> {
    match error {
        Fail::Internal(_) | Fail::Domain(WorkflowError::Unconfirmed) => {
            WorkflowError::NotReady.into()
        }
        other => other,
    }
}

async fn send(
    s: &Services,
    run: &WorkflowRun,
    index: usize,
    request: Uuid,
    row: &mut WorkflowProgress,
) -> R<()> {
    let step = &run.definition.steps[index];
    let delivery = DeliveryPermit::for_claim(run, index)?;
    if delivery.request() != request {
        return Err(WorkflowError::Changed.into());
    }
    let permit = preview::verify(s, run, index).await.map_err(before_send)?;
    if delivery.automatic() {
        automation::admit(s, run, index, request)
            .await
            .map_err(before_send)?;
    }
    match (&step.action, permit) {
        (A::Agent { .. }, Permit::Agent(fixed)) => {
            let input =
                preview::launch(step, preview::instruction(run, index)?, request.to_string())?;
            let bound = s
                .agents
                .bind_start(&input)
                .await
                .map_err(|_| WorkflowError::Changed)?;
            if !fixed.same_environment(&bound) {
                return Err(WorkflowError::Changed.into());
            }
            admitted(s, run, index).await?;
            let id = match s
                .agents
                .start_bound(input.clone(), bound.with_delivery(delivery))
                .await
            {
                Ok(task) => task.id,
                Err(error) => match s.agents.started(input).await {
                    Ok(Some(found)) if found.same => found.id,
                    Ok(None) if matches!(error, Fail::Domain(_)) => {
                        return Err(WorkflowError::NotReady.into());
                    }
                    _ => return Err(WorkflowError::Unconfirmed.into()),
                },
            };
            row.task = Some(id);
            row.state = S::Running;
        }
        (A::FollowUp { task, .. }, Permit::FollowUp(marker)) => {
            let text = preview::instruction(run, index)?;
            admitted(s, run, index).await?;
            row.task = Some(task.clone());
            match s
                .agents
                .workflow_submit(task, &marker, &request.to_string(), &text, delivery)
                .await
            {
                Ok(()) => row.state = S::Running,
                Err(Fail::Domain(_)) => {
                    failed(row, "대화가 달라져 후속 지시를 예약하지 못했습니다.")
                }
                Err(Fail::Internal(_)) => uncertain(row),
            }
        }
        (
            A::Check {
                agent_step: None, ..
            },
            Permit::Check(check),
        ) => {
            admitted(s, run, index).await?;
            check_result(row, s.runs.start_workflow_check(check, delivery).await);
        }
        (
            A::Check {
                project_id,
                agent_step: Some(source),
                ..
            },
            Permit::AgentTest(proof, review),
        ) => {
            let origin = run
                .steps
                .iter()
                .find(|r| r.step == *source && r.state == S::Success)
                .and_then(|r| r.task.clone())
                .ok_or(WorkflowError::NotReady)?;
            admitted(s, run, index).await?;
            let branch = run.bindings[index]
                .branch
                .as_deref()
                .ok_or(WorkflowError::NotReady)?;
            let id = agent_check(s, project_id, &origin, branch, &proof, delivery, review).await?;
            row.run_id = Some(id);
            row.task = Some(origin);
            row.state = S::Running;
        }
        _ => return Err(WorkflowError::InvalidInput.into()),
    }
    Ok(())
}

#[test]
fn a_known_windows_copy_refusal_is_not_an_unresolved_submission() {
    let mut row = WorkflowProgress::pending("check".into());
    check_result(&mut row, Err(Fail::Domain(RuntimeError::WindowsCopyBusy)));
    assert_eq!(row.state, S::Failure);
    assert!(row.run_id.is_none());
    check_result(&mut row, Err(Fail::Domain(RuntimeError::OutcomeUnknown)));
    assert_eq!(row.state, S::Unconfirmed);
}

fn check_result(row: &mut WorkflowProgress, answer: Result<Run, Fail<RuntimeError>>) {
    match answer {
        Ok(run) => {
            row.state = S::Running;
            row.run_id = Some(run.id);
            row.attempt_id = run.attempt_id;
        }
        Err(Fail::Domain(
            RuntimeError::DependencyFailed {
                run_id, attempt_id, ..
            }
            | RuntimeError::NotReady {
                run_id, attempt_id, ..
            },
        )) => {
            row.run_id = Some(run_id);
            row.attempt_id = attempt_id;
            failed(row, "선행 실행이 실패했거나 준비되지 않았습니다.");
        }
        Err(Fail::Domain(RuntimeError::WindowsCopyBusy)) => failed(
            row,
            "Windows 작업 사본을 사용 중이라 검사를 시작하지 못했습니다.",
        ),
        Err(Fail::Domain(
            RuntimeError::StateChanged
            | RuntimeError::FolderChanged { .. }
            | RuntimeError::ProjectTrustRequired { .. }
            | RuntimeError::ProjectConfigChanged { .. }
            | RuntimeError::DefInvalid { .. },
        )) => failed(row, "검사 정의와 승인된 작업 폴더를 다시 확인하세요."),
        Err(_) => uncertain(row),
    }
}

async fn agent_check(
    s: &Services,
    project: &str,
    id: &str,
    reviewed_branch: &str,
    proof: &str,
    delivery: DeliveryPermit,
    review: devbox_runtime::WorkflowReview,
) -> R<String> {
    let result = s
        .agents
        .test_with_runner(id, |prepared| async move {
            let task = s.agents.get(id).await?;
            let branch = if task.worktree_path.is_some() {
                task.branch.ok_or(AgentsError::UnsafeWorktree)?
            } else {
                reviewed_branch.to_owned()
            };
            let actual = preview::digest(&(
                &prepared.project_id,
                prepared.snapshot.canonical_path(),
                &prepared.command,
            ))
            .map_err(|_| AgentsError::InvalidInput)?;
            if prepared.project_id != project || proof != actual || s.workflows.jobs.is_closed() {
                return Err(AgentsError::InvalidInput.into());
            }
            let test = AgentTestRequest {
                agent_id: id.into(),
                project_id: prepared.project_id,
                cwd: prepared.cwd,
                command: prepared.command,
                snapshot: prepared.snapshot,
            };
            let run = s
                .runs
                .workflow_agent_test(test, delivery, branch, review)
                .await
                .map_err(|error| match error {
                    Fail::Domain(
                        RuntimeError::StateChanged
                        | RuntimeError::FolderChanged { .. }
                        | RuntimeError::ProjectTrustRequired { .. }
                        | RuntimeError::ProjectConfigChanged { .. }
                        | RuntimeError::DefInvalid { .. },
                    ) => Fail::Domain(AgentsError::UnsafeWorktree),
                    _ => Fail::Internal("verify workflow test submission".into()),
                })?;
            Ok(AgentTest { run_id: run.id })
        })
        .await;
    match result {
        Ok(test) => Ok(test.run_id),
        Err(Fail::Domain(_)) => Err(WorkflowError::Changed.into()),
        Err(Fail::Internal(_)) => Err(WorkflowError::Unconfirmed.into()),
    }
}
