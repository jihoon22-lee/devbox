//! Reading criteria and authorizing retry both cross the agents/runtime boundary.
use super::state::Services;
use devbox_agents::{
    self as agents, AgentsError,
    criteria::{CheckEvidence, CheckTarget, CriterionStatus},
};
use devbox_protocol::{Fail, Router};
use devbox_runtime::{
    self as runtime, CriterionScope, Run, RunId, RunState, RuntimeError, RuntimeService,
    evidence_model::{EvidenceValidity, RecheckRun},
};
use std::sync::Arc;

pub(super) fn register(router: Router<Services>) -> Router<Services> {
    router
        .register::<runtime::RuntimeEvidence, _, _>(
            |s, _, p| async move { s.runs.evidence(p).await },
        )
        .register::<runtime::RuntimeLineage, _, _>(|s, _, p| async move { s.runs.lineage(p).await })
        .register::<runtime::RuntimeRecheck, _, _>(|s, _, p| async move { recheck(s, p).await })
        .register::<agents::AgentsCriteria, _, _>(|s, _, p| async move {
            let scope = Arc::new(CriterionScope::default());
            s.agents
                .criteria(p, |target| evaluate(s.runs.clone(), scope.clone(), target))
                .await
        })
        .register::<agents::AgentsSetCriteria, _, _>(|s, _, p| async move {
            s.agents.set_criteria(p).await
        })
}

async fn recheck(s: Arc<Services>, review: RecheckRun) -> Result<Run, Fail<RuntimeError>> {
    let Some(id) = s.runs.recheck_agent(&review).await? else {
        return s.runs.recheck(review).await;
    };
    let result = super::agent_test::reviewed(s.clone(), &id, Some(review))
        .await
        .map_err(|e| match e {
            Fail::Domain(AgentsError::ProjectTrustRequired { id }) => {
                Fail::Domain(RuntimeError::ProjectTrustRequired { id })
            }
            Fail::Domain(_) => Fail::Domain(RuntimeError::StateChanged),
            Fail::Internal(message) => Fail::Internal(message),
        })?;
    Ok(s.runs
        .get(RunId {
            run_id: result.run_id,
        })
        .await?
        .run)
}

pub(super) async fn evaluate(
    runtime: Arc<RuntimeService>,
    scope: Arc<CriterionScope>,
    target: CheckTarget,
) -> CheckEvidence {
    let Some(project) = target.project_id else {
        return CheckEvidence::default();
    };
    let Ok(Some(proof)) = runtime
        .criterion_run(
            &scope,
            &target.task,
            &project,
            &target.workdir,
            &target.definition,
        )
        .await
    else {
        return CheckEvidence::default();
    };
    let run = proof.run;
    let status = match run.state {
        RunState::Starting | RunState::Running | RunState::Restarting => CriterionStatus::Pending,
        RunState::Failed => CriterionStatus::Failed,
        RunState::Stopped => CriterionStatus::Unknown,
        RunState::Exited => match &run.exit {
            Some(exit)
                if Some(&exit.attempt_id) == run.attempt_id.as_ref()
                    && exit.code == Some(0)
                    && exit.signal.is_none() =>
            {
                match proof.validity {
                    EvidenceValidity::Current => CriterionStatus::Passed,
                    EvidenceValidity::ChangedDuring => CriterionStatus::ChangedDuring,
                    EvidenceValidity::ChangedAfter => CriterionStatus::ChangedAfter,
                    EvidenceValidity::Unknown => CriterionStatus::Unknown,
                }
            }
            Some(exit)
                if Some(&exit.attempt_id) == run.attempt_id.as_ref()
                    && (exit.signal.is_some() || exit.code.is_some_and(|n| n != 0)) =>
            {
                CriterionStatus::Failed
            }
            _ => CriterionStatus::Unknown,
        },
    };
    CheckEvidence {
        run_id: Some(run.id),
        status,
    }
}
