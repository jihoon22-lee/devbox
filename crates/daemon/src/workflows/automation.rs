//! Conditional follow-ups are app-only, single-use capabilities. A recipe,
//! a tool event, a cache or a renderer draft cannot confer this authority.
mod condition;
mod journal;
mod predecessors;
mod schedule;
#[cfg(test)]
mod tests;

use super::*;
use devbox_workflows::{
    AutomationPhase as Phase, AutomationReason as Reason, AutomationScope as Scope,
    AutomationTrigger as T,
};
use std::time::Duration;

pub(super) use condition::verified_outcome;
pub(super) use schedule::{admit, recover, tick};

pub(super) fn register(r: Router<Services>) -> Router<Services> {
    r.register::<WorkflowsAutomationPreview, _, _>(|s, _, p| async move { inspect(&s, p).await })
        .register::<WorkflowsGrant, _, _>(|s, _, p| async move { approve(&s, p).await })
        .register::<WorkflowsRevoke, _, _>(|s, _, p| async move { revoke(&s, p).await })
        .register::<WorkflowsGrants, _, _>(
            |s, _, p| async move { s.workflows.store.grants(p).await },
        )
        .register::<WorkflowsAutomationStatus, _, _>(|s, _, _| async move {
            s.workflows.store.automation_status().await
        })
}

fn target_definition(id: &str, task: &str, text: &str) -> WorkflowDefinition {
    WorkflowDefinition {
        id: id.into(),
        name: "조건부 후속 지시".into(),
        version: 1,
        steps: vec![WorkflowStep {
            id: "follow".into(),
            label: "허용한 지시 보내기".into(),
            needs: vec![],
            action: A::FollowUp {
                task: task.into(),
                instruction: text.into(),
                share: vec![],
            },
        }],
    }
}

fn selected(scope: &Scope, key: &str) -> bool {
    match scope {
        Scope::Task { .. } => key == "follow",
        Scope::Workflow { steps, .. } => steps.iter().any(|id| id == key),
    }
}

fn identity(run: &WorkflowRun) -> R<String> {
    preview::digest(&(&run.id, &run.definition, &run.bindings))
}

fn authorization(
    s: &Services,
    p: &AutomationRequest,
    run: &WorkflowRun,
    signal: &AutomationObservation,
) -> R<String> {
    // The generated task's local preview timestamps must not affect a second
    // inspection. A real workflow's revision and selected results must match.
    let state = matches!(p.scope, Scope::Workflow { .. }).then_some((&run.steps, run.change));
    preview::digest(&(&s.daemon_id, p, identity(run)?, state, signal))
}

async fn inspect(s: &Services, p: AutomationRequest) -> R<AutomationPreview> {
    s.workflows.admitting()?;
    let now = crate::now_ms();
    p.validate(now)?;
    preview::screen(s, &p).await?;
    let (run, observation) = match &p.scope {
        Scope::Workflow { run: id, steps, .. } => {
            let run = s.workflows.store.get(id).await?;
            p.check_run(&run)?;
            if s.workflows.store.grant_for_run(id).await?.is_some() {
                return Err(WorkflowError::Changed.into());
            }
            for (i, step) in run.definition.steps.iter().enumerate() {
                if !selected(&p.scope, &step.id) {
                    continue;
                }
                // A shared result may not exist yet. Verify its source and
                // scope now, and the completed projection immediately before use.
                preview::verify_target(s, &run, i).await?;
                if let A::FollowUp { task, .. } = &step.action {
                    s.agents
                        .workflow_automatic(task, None)
                        .await
                        .map_err(|_| WorkflowError::NotReady)?;
                }
            }
            let observation = AutomationObservation {
                key: identity(&run)?,
                point: i64::from(run.change),
                detail: format!(
                    "선택한 {}개 단계의 조건이 맞으면 실행합니다. 선행 조건이 없는 단계는 허용 직후 시작할 수 있습니다.",
                    steps.len()
                ),
            };
            (run, observation)
        }
        Scope::Task {
            task,
            instruction,
            trigger,
        } => {
            let d = target_definition(&p.id, task, instruction);
            let view = preview::bind(s, d).await?;
            let run = new_run(p.id.clone(), view.definition, view.bindings, now);
            let observed = condition::inspect(s, &p, &run, task, trigger, now).await?;
            (run, observed)
        }
    };
    p.check_run(&run)?;
    preview::screen(s, &observation.detail).await?;
    let expect = authorization(s, &p, &run, &observation)?;
    Ok(AutomationPreview {
        request: p,
        run,
        observation,
        expect,
        now_ms: now,
    })
}

async fn approve(s: &Services, approval: AutomationApproval) -> R<AutomationGrant> {
    let manager = &s.workflows;
    manager.admitting()?;
    // Reconnection with the SAME id is a read, even when it has since
    // expired or been revoked. An old confirmation is never a new grant.
    match manager.store.grant(&approval.request.id).await {
        Ok(found) if found.request == approval.request && found.expect == approval.expect => {
            return Ok(found);
        }
        Ok(_) => return Err(WorkflowError::Changed.into()),
        Err(Fail::Domain(WorkflowError::NotFound)) => {}
        Err(other) => return Err(other),
    }
    let view = inspect(s, approval.request).await?;
    if view.expect != approval.expect {
        return Err(WorkflowError::Changed.into());
    }
    let _lock = manager.writes.lock().await;
    manager.admitting()?;
    let grant = manager
        .store
        .approve(view, s.daemon_id.clone(), crate::now_ms())
        .await?;
    manager.wake.notify_one();
    Ok(grant)
}

async fn revoke(s: &Services, p: RevokeAutomation) -> R<AutomationGrant> {
    let manager = &s.workflows;
    let _lock = manager.writes.lock().await;
    let grant = manager.store.revoke(p, crate::now_ms()).await?;
    manager.wake.notify_one();
    Ok(grant)
}

enum Signal {
    Waiting,
    Due(String),
    Hold(Reason),
}

fn reason(error: Fail<WorkflowError>) -> Reason {
    match error {
        Fail::Domain(WorkflowError::Changed) => Reason::TargetChanged,
        Fail::Domain(WorkflowError::NotReady) => Reason::NotReady,
        Fail::Domain(WorkflowError::Limit) => Reason::Limit,
        Fail::Domain(WorkflowError::Sensitive) => Reason::Locked,
        Fail::Domain(WorkflowError::Unconfirmed) => Reason::Unconfirmed,
        _ => Reason::Unknown,
    }
}

fn cause(value: &impl serde::Serialize) -> R<String> {
    Ok(format!("auto-{}", preview::digest(&("v1", value))?))
}
