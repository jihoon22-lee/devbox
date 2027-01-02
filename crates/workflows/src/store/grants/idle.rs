//! A future delivery can need a live target or predecessor chat. This read
//! cannot dispatch, resume a run, or reopen a tool.
use super::*;
use std::collections::HashSet;

impl WorkflowStore {
    /// Called on the agent's ordinary idle check, beside the queue read.
    /// Agent-only databases need not have the workflow migration.
    pub fn keeps_chat_open(
        tx: &Transaction<'_>,
        daemon: &str,
        task: &str,
        now: i64,
    ) -> rusqlite::Result<bool> {
        if !tx
            .prepare_cached(
                "SELECT 1 FROM sqlite_master WHERE type='table' AND name='workflow_grants'",
            )?
            .exists([])?
        {
            return Ok(false);
        }
        // Limit the indexed armed set before looking inside any record. A
        // direct prerequisite is in the trigger, not in workflow_steps.
        let mut query = tx.prepare_cached(
            "SELECT run_id FROM (
                SELECT run_id,task,accepted_ms,expires_ms,
                    CASE WHEN length(CAST(body AS BLOB))<=?4 THEN body END AS body
                FROM workflow_grants WHERE phase='armed' ORDER BY run_id LIMIT ?3
             ) g WHERE accepted_ms<=?2 AND expires_ms>?2 AND
               (g.task=?1 OR (g.task IS NULL AND EXISTS (
                   SELECT 1 FROM workflow_steps s WHERE s.task=?1 AND s.run_id=g.run_id))
                OR CASE WHEN g.task IS NOT NULL AND json_valid(g.body)
                   THEN json_extract(g.body,'$.request.scope.trigger.task')=?1 END)",
        )?;
        let ids = query.query_map(params![task, now, MAX_LIVE, ledger::MAX_GRANT], |r| {
            r.get::<_, String>(0)
        })?;
        for id in ids {
            match id.and_then(|id| needed(tx, &id, daemon, task, now)) {
                Ok(true) => return Ok(true),
                Ok(false) => {}
                Err(error) if listing::damaged(&error) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(false)
    }
}

fn needed(
    tx: &Transaction<'_>,
    id: &str,
    daemon: &str,
    task: &str,
    now: i64,
) -> rusqlite::Result<bool> {
    let Some(run) = records::get(tx, id)? else {
        return Ok(false);
    };
    let Some(grant) = ledger::bound(tx, &run)? else {
        return Ok(false);
    };
    if run.state != State::Active || grant.active_in(daemon, now).is_err() {
        return Ok(false);
    }
    for (step, row) in run.definition.steps.iter().zip(&run.steps) {
        if !selected(&grant, &step.id) {
            continue;
        }
        let can_use = match row.state {
            S::Pending | S::Awaiting => {
                row.request_id.is_none()
                    && (!ledger::model_call(&step.action) || grant.used < grant.request.max_calls)
            }
            // The claim has spent its budget but the recipient has not yet
            // acknowledged it. A running or finished delivery needs no hold.
            S::Dispatching => grant.deliveries.iter().any(|d| {
                d.state == S::Dispatching
                    && d.step == step.id
                    && row.request_id.as_ref() == Some(&d.request_id)
            }),
            _ => false,
        };
        if !can_use {
            continue;
        }
        match &grant.request.scope {
            Scope::Task {
                task: owner,
                instruction: approved,
                trigger,
            } => {
                let A::FollowUp {
                    task: target,
                    instruction,
                    share,
                } = &step.action
                else {
                    continue;
                };
                if target == owner
                    && instruction == approved
                    && share.is_empty()
                    && (target == task
                        || matches!(trigger, Trigger::Prerequisite { task: source } if source == task))
                {
                    return Ok(true);
                }
            }
            Scope::Workflow { .. } => {
                let share = match &step.action {
                    A::FollowUp { task: target, .. } if target == task => return Ok(true),
                    A::Agent { share, .. } | A::FollowUp { share, .. } => share.as_slice(),
                    A::Check { .. } => &[],
                    _ => continue,
                };
                if source(&run, step, share, task) {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

/// The coordinator rechecks the last actual effects, including explicitly
/// shared results. A sibling or an unrelated Wait does not keep a chat open.
fn source(run: &WorkflowRun, step: &WorkflowStep, share: &[String], task: &str) -> bool {
    let mut todo = share.to_vec();
    todo.extend(step.needs.iter().map(|e| e.step.clone()));
    let mut seen = HashSet::new();
    while let Some(id) = todo.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        let Some(i) = run.steps.iter().position(|p| p.step == id) else {
            continue;
        };
        let row = &run.steps[i];
        let parent = &run.definition.steps[i];
        match &parent.action {
            A::Parallel {} | A::Branch { .. } | A::Record { .. } | A::Confirm { .. } => {
                todo.extend(parent.needs.iter().map(|e| e.step.clone()))
            }
            A::Wait {
                target: WorkflowWait::Task { id },
            } if id == task && matches!(row.state, S::Pending | S::Running | S::Success) => {
                return true;
            }
            A::Agent { .. } | A::FollowUp { .. }
                if row.task.as_deref() == Some(task)
                    && matches!(row.state, S::Running | S::Success) =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}
