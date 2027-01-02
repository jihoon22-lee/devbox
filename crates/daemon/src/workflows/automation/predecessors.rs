//! Validate the results that release an automatic step a second time.
//! Relays and joins are transparent. Stop at the last actual effect so an
//! intentional fix does not invalidate the successful fix's own recheck.
use super::*;
use devbox_agents::workflow::WorkStatus;
use devbox_runtime::{RunKind, RunState};
use std::collections::BTreeSet;

fn sources(run: &WorkflowRun, index: usize) -> R<BTreeSet<usize>> {
    let mut todo = vec![index];
    let mut seen = BTreeSet::new();
    let mut sources = BTreeSet::new();
    while let Some(i) = todo.pop() {
        if !seen.insert(i) {
            continue;
        }
        let step = &run.definition.steps[i];
        if i == index
            && let A::Agent { share, .. } | A::FollowUp { share, .. } = &step.action
        {
            for key in share {
                let source = run
                    .steps
                    .iter()
                    .position(|p| &p.step == key)
                    .ok_or(WorkflowError::Changed)?;
                if !matches!(run.steps[source].state, S::Success | S::Failure) {
                    return Err(WorkflowError::NotReady.into());
                }
                todo.push(source);
            }
        }
        if i != index
            && !matches!(
                step.action,
                A::Parallel {} | A::Branch { .. } | A::Record { .. }
            )
        {
            sources.insert(i);
            if !matches!(step.action, A::Confirm { .. }) {
                continue;
            }
        }
        for edge in &step.needs {
            let k = run
                .steps
                .iter()
                .position(|p| p.step == edge.step)
                .ok_or(WorkflowError::Changed)?;
            if !matches!(run.steps[k].state, S::Success | S::Failure) {
                return Err(WorkflowError::NotReady.into());
            }
            todo.push(k);
        }
    }
    Ok(sources)
}

async fn task(
    s: &Services,
    run: &WorkflowRun,
    i: usize,
    row: &WorkflowProgress,
    dest: &str,
) -> R<String> {
    if row.state != S::Success {
        return Err(WorkflowError::NotReady.into());
    }
    let id = row.task.as_ref().ok_or(WorkflowError::Changed)?;
    let (marker, outcome) = s
        .agents
        .workflow_wait(id)
        .await
        .map_err(|_| WorkflowError::Changed)?;
    if outcome != WorkStatus::Success {
        return Err(WorkflowError::Changed.into());
    }
    let same = match &run.definition.steps[i].action {
        A::Wait {
            target: WorkflowWait::Task { id: reviewed },
        } => reviewed == id && preview::same_wait(run, i, &marker)?,
        A::Agent { .. } | A::FollowUp { .. } => {
            let request = row.request_id.as_deref().ok_or(WorkflowError::Changed)?;
            s.agents
                .workflow_latest_is(id, request)
                .await
                .map_err(|_| WorkflowError::NotReady)?
        }
        _ => false,
    };
    if !same {
        return Err(WorkflowError::Changed.into());
    }
    s.agents
        .workflow_automatic(id, None)
        .await
        .map_err(|_| WorkflowError::NotReady)?;
    cause(&(dest, T::Prerequisite { task: id.clone() }, marker, 0))
}

async fn execution(
    s: &Services,
    run: &WorkflowRun,
    i: usize,
    row: &WorkflowProgress,
    dest: &str,
) -> R<String> {
    let id = row.run_id.as_ref().ok_or(WorkflowError::NotReady)?;
    let waiting = matches!(run.definition.steps[i].action, A::Wait { .. });
    let value = if waiting {
        condition::execution(s, id).await?
    } else {
        // Recovery can fill in a missing agent ID. A settled receipt must
        // already identify the same task before it can authorize another step.
        background::original_check(s, run, i)
            .await?
            .filter(|value| value.agent_id == row.task)
            .ok_or(WorkflowError::Changed)?
    };
    let marker = preview::wait_run(&value)?;
    if (waiting && !preview::same_wait(run, i, &marker)?)
        || row.attempt_id.is_none()
        || row.attempt_id != value.attempt_id
    {
        return Err(WorkflowError::Changed.into());
    }
    let success = row.state == S::Success;
    if value.kind == RunKind::Service {
        if !waiting || !success || value.state != RunState::Running || !value.ready {
            return Err(WorkflowError::NotReady.into());
        }
    } else if verified_outcome(s, &value).await? != Some(success) {
        return Err(WorkflowError::NotReady.into());
    }
    cause(&(
        dest,
        T::Check {
            run_id: id.clone(),
            success,
        },
        marker,
        0,
    ))
}

pub(super) async fn workflow_signal(
    s: &Services,
    grant: &AutomationGrant,
    run: &WorkflowRun,
    index: usize,
) -> R<Signal> {
    if identity(run)? != grant.observation.key {
        return Ok(Signal::Hold(Reason::TargetChanged));
    }
    let step = &run.definition.steps[index];
    let dest = match &step.action {
        A::FollowUp { task, .. } => {
            s.agents
                .workflow_automatic(task, None)
                .await
                .map_err(|_| WorkflowError::NotReady)?;
            task.clone()
        }
        A::Check { .. } | A::Agent { .. } => format!("{}:{}", run.id, step.id),
        _ => return Err(WorkflowError::NotReady.into()),
    };
    let mut events = BTreeSet::new();
    for i in sources(run, index)? {
        let row = &run.steps[i];
        let event = match &run.definition.steps[i].action {
            A::Check { .. }
            | A::Wait {
                target: WorkflowWait::Run { .. },
            } => execution(s, run, i, row, &dest).await?,
            A::Agent { .. }
            | A::FollowUp { .. }
            | A::Wait {
                target: WorkflowWait::Task { .. },
            } => task(s, run, i, row, &dest).await?,
            A::Confirm { .. } if row.state == S::Success => {
                cause(&(&dest, &run.id, &row.step, "approved"))?
            }
            _ => return Ok(Signal::Hold(Reason::Condition)),
        };
        events.insert(event);
    }
    // An identical direct task condition and a workflow waiting on that
    // condition refer to a single occurrence, irrespective of grant IDs.
    let event = if events.len() == 1 {
        events.pop_first().ok_or(WorkflowError::NotReady)?
    } else if events.is_empty() {
        cause(&("start", &run.id, &step.id, &dest))?
    } else {
        cause(&("join", &dest, events))?
    };
    Ok(Signal::Due(event))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn chain() -> WorkflowRun {
        let mut d = super::super::super::tests::sample();
        d.steps[0].action = A::Check {
            project_id: "p".into(),
            definition: "check".into(),
            agent_step: None,
        };
        d.steps[1].action = A::Branch {
            source: "review".into(),
        };
        d.steps.push(WorkflowStep {
            id: "fix".into(),
            label: "수정".into(),
            action: A::FollowUp {
                task: "task".into(),
                instruction: "수정".into(),
                share: vec![],
            },
            needs: vec![WorkflowEdge {
                step: "record".into(),
                on: WorkflowWhen::Failure,
            }],
        });
        d.steps.push(WorkflowStep {
            id: "check".into(),
            label: "확인".into(),
            action: d.steps[0].action.clone(),
            needs: vec![WorkflowEdge {
                step: "fix".into(),
                on: WorkflowWhen::Success,
            }],
        });
        let mut run = new_run(Uuid::new_v4().to_string(), d, vec![], 100);
        run.steps[0].state = S::Failure;
        settle(&mut run);
        run
    }
    #[test]
    fn a_relay_binds_to_the_actual_check_but_an_intentional_fix_allows_rechecking() {
        let mut run = chain();
        assert_eq!(sources(&run, 2).expect("relay"), BTreeSet::from([0]));
        run.steps[0].state = S::Unknown;
        assert!(sources(&run, 2).is_err());
        run.steps[2].state = S::Success;
        assert_eq!(sources(&run, 3).expect("fix"), BTreeSet::from([2]));
    }

    #[test]
    fn a_confirmation_or_shared_result_cannot_hide_a_stale_check() {
        let mut run = chain();
        run.steps[0].state = S::Success;
        run.definition.steps[1].action = A::Confirm {
            question: "진행?".into(),
        };
        run.steps[1].state = S::Success;
        run.definition.steps[2].needs[0].on = WorkflowWhen::Success;
        assert_eq!(sources(&run, 2).expect("gate"), BTreeSet::from([0, 1]));
        run.steps[2].state = S::Success;
        run.definition.steps[3].action = A::FollowUp {
            task: "second".into(),
            instruction: "검토".into(),
            share: vec!["review".into()],
        };
        assert_eq!(sources(&run, 3).expect("explicit"), BTreeSet::from([0, 2]));
        run.steps[0].state = S::Unknown;
        assert!(sources(&run, 3).is_err());
    }
}
