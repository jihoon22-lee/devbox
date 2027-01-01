//! Pure graph transitions. Reaching an effect only asks for approval. Neither
//! a restart nor a newly satisfied dependency can dispatch it here.
#[cfg(test)]
mod tests;
pub(crate) mod validation;

use crate::*;
use crate::{StepState as S, WorkflowAction as Act, WorkflowState as State};
use std::collections::HashSet;
pub use validation::validate;

pub fn new_run(
    id: String,
    definition: WorkflowDefinition,
    bindings: Vec<WorkflowBinding>,
    now: i64,
) -> WorkflowRun {
    let steps = definition
        .steps
        .iter()
        .map(|s| WorkflowProgress::pending(s.id.clone()))
        .collect();
    let mut run = WorkflowRun {
        id,
        change: 1,
        definition,
        bindings,
        state: State::Active,
        steps,
        created_ms: now,
        updated_ms: now,
    };
    settle(&mut run);
    run
}

fn outcome(state: S) -> Option<WorkflowWhen> {
    match state {
        S::Success => Some(WorkflowWhen::Success),
        S::Failure => Some(WorkflowWhen::Failure),
        S::Unknown => Some(WorkflowWhen::Unknown),
        _ => None,
    }
}

/// Instructions, answer bodies, check output, approval details and even
/// earlier drafts are deliberately excluded from this projection.
pub fn shared(run: &WorkflowRun, share: &[String]) -> String {
    if share.len() > 8 {
        return String::new();
    }
    let mut seen = HashSet::new();
    let mut lines = vec![];
    for key in share {
        if !seen.insert(key) {
            continue;
        }
        let Some((step, row)) = run
            .definition
            .steps
            .iter()
            .zip(&run.steps)
            .find(|(s, p)| s.id == *key && p.step == *key)
        else {
            continue;
        };
        if validation::text(&step.label, 200, false).is_err() {
            continue;
        }
        let state = match row.state {
            S::Success => "성공",
            S::Failure => "실패",
            S::Unknown => "확인 불가",
            _ => continue,
        };
        let mut line = format!("- {} · {state}", step.label);
        for (label, id) in [("작업 ID", &row.task), ("실행 ID", &row.run_id)] {
            if let Some(id) = id
                && validation::opaque(id).is_ok()
            {
                line.push_str(&format!(" · {label} {id}"));
            }
        }
        lines.push(line);
    }
    lines.join("\n")
}

/// The only legal first state of a pending row given the current predecessors.
/// Returning None means at least one decision still depends on a live step.
pub(crate) fn first(run: &WorkflowRun, index: usize) -> Option<WorkflowProgress> {
    let step = run.definition.steps.get(index)?;
    let mut next = WorkflowProgress::pending(step.id.clone());
    let mut waiting = false;
    for edge in &step.needs {
        let source = run.steps.iter().find(|p| p.step == edge.step)?;
        let state = outcome(source.state);
        if source.state == S::Skipped
            || state.is_some_and(|s| edge.on != WorkflowWhen::Settled && edge.on != s)
        {
            next.state = S::Skipped;
            return Some(next);
        }
        waiting |= state.is_none();
    }
    if waiting {
        return None;
    }
    next.state = match &step.action {
        Act::Agent { .. } | Act::Check { .. } | Act::FollowUp { .. } | Act::Confirm { .. } => {
            S::Awaiting
        }
        Act::Wait { target } => {
            match target {
                WorkflowWait::Run { id } => next.run_id = Some(id.clone()),
                WorkflowWait::Task { id } => next.task = Some(id.clone()),
            }
            S::Running
        }
        Act::Parallel {} => S::Success,
        Act::Branch { source } => run.steps.iter().find(|p| p.step == *source)?.state,
        Act::Record { share } => {
            next.draft = Some(format!("개발 기록\n\n{}", shared(run, share)));
            S::Success
        }
    };
    Some(next)
}

/// A failure must take an explicit fallback path. A relay, join, waiting
/// for unrelated work, or merely writing a record is not recovery.
fn recovered(run: &WorkflowRun, index: usize) -> bool {
    let Some(trigger) = outcome(run.steps[index].state) else {
        return false;
    };
    let mut queue = vec![(index, false)];
    let mut seen = HashSet::new();
    while let Some((parent, explicit)) = queue.pop() {
        if !seen.insert((parent, explicit)) {
            continue;
        }
        for (i, step) in run.definition.steps.iter().enumerate() {
            let Some(edge) = step.needs.iter().find(|e| e.step == run.steps[parent].step) else {
                continue;
            };
            if !explicit
                && matches!(step.action, Act::Branch { .. })
                && run.steps[i].state == run.steps[index].state
            {
                queue.push((i, false));
                continue;
            }
            if (!explicit && edge.on != trigger) || run.steps[i].state != S::Success {
                continue;
            }
            match step.action {
                Act::Agent { .. }
                | Act::Check { .. }
                | Act::FollowUp { .. }
                | Act::Confirm { .. } => return true,
                Act::Parallel {} | Act::Branch { .. } | Act::Record { .. } => queue.push((i, true)),
                Act::Wait { .. } => {}
            }
        }
    }
    false
}

pub fn settle(run: &mut WorkflowRun) {
    if run.state != State::Active || run.steps.len() != run.definition.steps.len() {
        return;
    }
    if run.steps.iter().any(|p| p.state == S::Unconfirmed) {
        run.state = State::Unconfirmed;
        return;
    }
    // Each pass consumes at least one pending row or stops. Storage order
    // remains the review order, including a successor listed before its source.
    for _ in 0..run.steps.len() {
        let mut advanced = false;
        for i in 0..run.steps.len() {
            if run.steps[i].state == S::Pending
                && let Some(next) = first(run, i)
            {
                run.steps[i] = next;
                advanced = true;
            }
        }
        if !advanced {
            break;
        }
    }
    if run
        .steps
        .iter()
        .any(|p| outcome(p.state).is_none() && p.state != S::Skipped)
    {
        return;
    }
    let failed = run.steps.iter().enumerate().any(|(index, row)| {
        matches!(row.state, S::Failure | S::Unknown)
            && !matches!(run.definition.steps[index].action, Act::Branch { .. })
            && !recovered(run, index)
    });
    run.state = if failed {
        State::Failed
    } else {
        State::Completed
    };
}
