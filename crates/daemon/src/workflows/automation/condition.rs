//! Per-task conditions. Arrival is established by immutable local identifiers,
//! never by parsing tool output, an idle transition or the renderer's clock.
use super::*;
use devbox_agents::workflow::WorkStatus;
use devbox_runtime::{
    Run, RunId, RunKind, RunState, evidence_model::EvidenceValidity, exit_record::ExitSource,
};

pub(super) async fn execution(s: &Services, id: &str) -> R<Run> {
    Ok(s.runs
        .get(RunId { run_id: id.into() })
        .await
        .map_err(|_| WorkflowError::NotReady)?
        .run)
}

fn check_identity(value: &Run, project: &str) -> R<String> {
    if !matches!(value.kind, RunKind::Task | RunKind::AgentTest)
        || value.windows.is_some()
        || value.attempt_id.as_ref().is_none_or(String::is_empty)
        || value.project_id.as_deref() != Some(project)
    {
        return Err(WorkflowError::NotReady.into());
    }
    preview::wait_run(value)
}

/// A stopped process, an infrastructure fault and a missing result are
/// different from an explicit test exit with a non-zero status.
fn outcome(value: &Run) -> Option<bool> {
    let exit = value.exit.as_ref()?;
    if !matches!(value.state, RunState::Exited | RunState::Failed)
        || exit.signal.is_some()
        || exit.by != ExitSource::Wrapper
        || exit.attempt_id.is_empty()
        || value.attempt_id.as_ref() != Some(&exit.attempt_id)
        || value.ended_ms != Some(exit.ended_ms)
    {
        return None;
    }
    let code = exit.code?;
    if code == 0 {
        return (value.state == RunState::Exited).then_some(true);
    }
    (1..=255).contains(&code).then_some(false)
}

pub(in crate::workflows) async fn verified_outcome(s: &Services, value: &Run) -> R<Option<bool>> {
    let Some(success) = outcome(value) else {
        return Ok(None);
    };
    let result = s
        .runs
        .evidence(RunId {
            run_id: value.id.clone(),
        })
        .await
        .map_err(|_| WorkflowError::NotReady)?;
    Ok((result.run == *value && result.validity == EvidenceValidity::Current).then_some(success))
}

async fn check_owner(s: &Services, id: &str, project: &str) -> R<()> {
    let other = s
        .agents
        .get(id)
        .await
        .map_err(|_| WorkflowError::NotReady)?;
    if other.project_id.as_deref() != Some(project)
        || other.closed_ms.is_some()
        || other.tool_exited
    {
        return Err(WorkflowError::Changed.into());
    }
    Ok(())
}

async fn news(s: &Services, parent: &str, child: &str) -> R<Option<(i64, i64)>> {
    s.agents
        .workflow_news(parent, child)
        .await
        .map_err(|_| WorkflowError::NotReady.into())
}

fn project(run: &WorkflowRun) -> R<&str> {
    run.bindings
        .first()
        .and_then(|b| b.project_id.as_deref())
        .ok_or(WorkflowError::NotReady.into())
}

pub(super) async fn inspect(
    s: &Services,
    p: &AutomationRequest,
    run: &WorkflowRun,
    target: &str,
    trigger: &T,
    now: i64,
) -> R<AutomationObservation> {
    let owner = project(run)?;
    let (key, point, detail) = match trigger {
        T::AtTime {} => {
            let at = p.not_before_ms.ok_or(WorkflowError::InvalidInput)?;
            (
                preview::digest(&(target, at))?,
                at,
                "지정 시각에 한 번 보냅니다.".into(),
            )
        }
        T::UsageReset {} => {
            let reset = s
                .agents
                .workflow_reset(target)
                .await
                .map_err(|_| WorkflowError::NotReady)?
                .filter(|v| now < *v && *v < p.expires_ms)
                .ok_or(WorkflowError::NotReady)?;
            (
                preview::digest(&(target, reset))?,
                reset,
                "도구가 알린 사용량 제한 해제 시각 이후 한 번 보냅니다.".into(),
            )
        }
        T::Check { run_id, success } => {
            let value = execution(s, run_id).await?;
            if !value.state.is_live() {
                return Err(WorkflowError::NotReady.into());
            }
            let key = check_identity(&value, owner)?;
            let outcome = if *success { "성공" } else { "실패" };
            (
                key,
                0,
                format!(
                    "검사 {} · 실행 {} · 시도 {} · 현재 코드의 {outcome} 확인 후",
                    value.def_id,
                    run_id,
                    value.attempt_id.as_deref().unwrap_or_default()
                ),
            )
        }
        T::Delegation { child } => {
            let point = news(s, target, child).await?.map_or(0, |item| item.0);
            (
                preview::digest(&(target, child))?,
                point,
                format!(
                    "직접 위임한 작업 {child}의 새 결과가 도착하면 보냅니다. 답변은 첨부하지 않습니다."
                ),
            )
        }
        T::Prerequisite { task } => {
            check_owner(s, task, owner).await?;
            let (key, status) = s
                .agents
                .workflow_prerequisite(task)
                .await
                .map_err(|_| WorkflowError::NotReady)?;
            if status != WorkStatus::Running {
                return Err(WorkflowError::NotReady.into());
            }
            (
                key,
                0,
                format!("작업 {task}의 현재 지시가 성공하면 보냅니다."),
            )
        }
    };
    let reset = matches!(trigger, T::UsageReset {}).then_some(point);
    s.agents
        .workflow_automatic(target, reset)
        .await
        .map_err(|_| WorkflowError::NotReady)?;
    Ok(AutomationObservation { key, point, detail })
}

pub(super) fn arrival(
    point: i64,
    approved: i64,
    event: Option<(i64, i64)>,
) -> Result<Option<i64>, Reason> {
    match event {
        None if point == 0 => Ok(None),
        Some((id, _)) if id == point => Ok(None),
        Some((id, at)) if id > point && at >= approved => Ok(Some(id)),
        _ => Err(Reason::TargetChanged),
    }
}

pub(super) async fn task_signal(
    s: &Services,
    g: &AutomationGrant,
    run: &WorkflowRun,
    now: i64,
) -> R<Signal> {
    let Scope::Task { task, trigger, .. } = &g.request.scope else {
        return Err(WorkflowError::InvalidInput.into());
    };
    let owner = project(run)?;
    let marker = &g.observation;
    let point = marker.point;
    let event = match trigger {
        T::AtTime {} => {
            if Some(point) != g.request.not_before_ms
                || preview::digest(&(task, point))? != marker.key
            {
                return Ok(Signal::Hold(Reason::TargetChanged));
            }
            if point > now {
                return Ok(Signal::Waiting);
            }
            point
        }
        T::UsageReset {} => {
            if now < point {
                return Ok(Signal::Waiting);
            }
            if s.agents
                .workflow_reset(task)
                .await
                .map_err(|_| WorkflowError::NotReady)?
                != Some(point)
            {
                return Ok(Signal::Hold(Reason::TargetChanged));
            }
            point
        }
        T::Delegation { child } => {
            match arrival(point, g.accepted_ms, news(s, task, child).await?) {
                Ok(Some(id)) => id,
                Ok(None) => return Ok(Signal::Waiting),
                Err(reason) => return Ok(Signal::Hold(reason)),
            }
        }
        T::Prerequisite { task: other } => {
            check_owner(s, other, owner).await?;
            let (identity, status) = s
                .agents
                .workflow_wait(other)
                .await
                .map_err(|_| WorkflowError::NotReady)?;
            if identity != marker.key {
                return Ok(Signal::Hold(Reason::TargetChanged));
            }
            match status {
                WorkStatus::Running => return Ok(Signal::Waiting),
                WorkStatus::Success => {}
                WorkStatus::Failure => return Ok(Signal::Hold(Reason::Condition)),
                WorkStatus::Unknown | WorkStatus::Unconfirmed => {
                    return Ok(Signal::Hold(Reason::Unknown));
                }
            }
            0
        }
        T::Check { run_id, success } => {
            let value = execution(s, run_id).await?;
            if check_identity(&value, owner)? != marker.key {
                return Ok(Signal::Hold(Reason::TargetChanged));
            }
            if value.state.is_live() {
                return Ok(Signal::Waiting);
            }
            if verified_outcome(s, &value).await? != Some(*success) {
                return Ok(Signal::Hold(Reason::Condition));
            }
            0
        }
    };
    let reset = matches!(trigger, T::UsageReset {}).then_some(point);
    s.agents
        .workflow_automatic(task, reset)
        .await
        .map_err(|_| WorkflowError::NotReady)?;
    // Re-authorizing the same event with a different prompt, expiry or
    // request id must not create a second delivery.
    if let T::Delegation { child } = trigger {
        return Ok(Signal::Due(devbox_agents::workflow::news_cause(
            task, child, event,
        )));
    }
    Ok(Signal::Due(cause(&(task, trigger, &marker.key, event))?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use devbox_runtime::exit_record::ExitRecord;

    #[test]
    fn already_known_delegation_or_rebuilt_old_answer_never_becomes_a_new_event() {
        assert_eq!(arrival(0, 100, None), Ok(None));
        assert_eq!(arrival(4, 100, Some((4, 102))), Ok(None));
        assert!(arrival(4, 100, Some((5, 99))).is_err());
        assert!(arrival(4, 100, None).is_err());
        assert_eq!(arrival(4, 100, Some((5, 101))), Ok(Some(5)));
    }

    #[test]
    fn a_cancelled_missing_or_replaced_check_is_not_a_failure_trigger() {
        let mut value = Run {
            id: "a".into(),
            project_id: Some("proj".into()),
            def_id: "check".into(),
            kind: RunKind::Task,
            state: RunState::Exited,
            exit: Some(ExitRecord {
                attempt_id: "one".into(),
                code: Some(1),
                signal: None,
                ended_ms: 100,
                by: ExitSource::Wrapper,
                service_result: None,
            }),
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
        let key = check_identity(&value, "proj").expect("bound");
        assert!(check_identity(&value, "other").is_err());
        assert_eq!(outcome(&value), Some(false));
        value.state = RunState::Failed;
        assert_eq!(outcome(&value), Some(false));
        value.ended_ms = Some(101);
        assert_eq!(outcome(&value), None);
        value.ended_ms = Some(100);
        value.exit.as_mut().expect("exit").by = ExitSource::Systemd;
        assert_eq!(outcome(&value), None);
        value.exit.as_mut().expect("exit").by = ExitSource::Wrapper;
        value.exit.as_mut().expect("exit").signal = Some("TERM".into());
        assert_eq!(outcome(&value), None);
        value.exit.as_mut().expect("exit").signal = None;
        value.state = RunState::Stopped;
        assert_eq!(outcome(&value), None);
        value.state = RunState::Exited;
        value.exit.as_mut().expect("exit").code = Some(0);
        assert_eq!(outcome(&value), Some(true));
        value.attempt_id = Some("two".into());
        assert_ne!(check_identity(&value, "proj").expect("other"), key);
        assert_eq!(outcome(&value), None);
        value.exit = None;
        assert_eq!(outcome(&value), None);
    }
}
