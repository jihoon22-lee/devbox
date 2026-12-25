use super::*;

/// Only the immutable graph that passed authorization is handed to the runner.
pub(super) async fn finish(
    service: &RuntimeService,
    runner: Runner,
    claim: ScheduleClaim,
    prepared: Result<PreparedGraph, graph::GraphFailure>,
) -> Result<(), ScheduleFailure> {
    let mut graph = match prepared {
        Ok(graph) => graph,
        Err(graph::GraphFailure::ApprovalRequired(stamp)) => {
            return service.skip_unapproved_schedule(claim, stamp).await;
        }
        Err(_) => {
            return service
                .finish_schedule(claim, ScheduleOutcome::Failed, None)
                .await;
        }
    };
    graph.schedule = Some(claim.clone());
    let result = runner(graph).await;
    if result.is_err() && service.stopping.is_cancelled() {
        return Ok(());
    }
    let (outcome, run) = match result {
        Ok(run) => (ScheduleOutcome::from_run_state(run.state), Some(run.id)),
        Err(Fail::Domain(RuntimeError::OutcomeUnknown)) => (ScheduleOutcome::Unknown, None),
        Err(_) => (ScheduleOutcome::Failed, None),
    };
    service.finish_schedule(claim, outcome, run).await
}
