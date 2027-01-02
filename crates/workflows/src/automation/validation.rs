//! The same checks run before preview, on acceptance, and inside the writer.
//! An approval cannot be interpreted as a capability for other graph revisions.
use super::*;
use crate::{
    WorkflowAction as A, WorkflowState,
    engine::validation::{instruction as plain, opaque, uuid},
};
use std::collections::HashSet;

type Check = Result<(), WorkflowError>;
impl AutomationRequest {
    pub fn validate(&self, now: i64) -> Check {
        use AutomationTrigger as T;
        uuid(&self.id, true)?;
        if now < 0
            || self.expires_ms <= now
            || self.expires_ms > now.saturating_add(DAY_MS)
            || self
                .not_before_ms
                .is_some_and(|time| time <= now || time >= self.expires_ms)
            || !(1..=3).contains(&self.max_calls)
        {
            return Err(WorkflowError::InvalidInput);
        }
        match &self.scope {
            AutomationScope::Task {
                task,
                instruction,
                trigger,
            } => {
                if self.max_calls != 1 || self.allow_transfer {
                    return Err(WorkflowError::InvalidInput);
                }
                opaque(task)?;
                plain(instruction)?;
                match trigger {
                    T::AtTime {} if self.not_before_ms.is_some() => Ok(()),
                    T::Check { run_id, .. } => opaque(run_id),
                    T::Prerequisite { task: other } | T::Delegation { child: other }
                        if other != task =>
                    {
                        opaque(other)
                    }
                    T::UsageReset {} => Ok(()),
                    _ => Err(WorkflowError::InvalidInput),
                }
            }
            AutomationScope::Workflow { run, change, steps } => {
                uuid(run, true)?;
                let mut seen = HashSet::new();
                if *change == 0
                    || steps.is_empty()
                    || steps.len() > 32
                    || steps.iter().any(|id| {
                        id.is_empty()
                            || id.len() > 64
                            || !seen.insert(id)
                            || !id
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                    })
                {
                    return Err(WorkflowError::InvalidInput);
                }
                Ok(())
            }
        }
    }
    pub fn check_run(&self, run: &WorkflowRun) -> Check {
        if run.state != WorkflowState::Active || run.steps.len() != run.definition.steps.len() {
            return Err(WorkflowError::NotReady);
        }
        match &self.scope {
            AutomationScope::Task {
                task, instruction, ..
            } => {
                if run.id != self.id
                    || run.definition.id != self.id
                    || run.definition.version != 1
                    || run.change != 1
                    || run.steps.len() != 1
                    || run.steps[0].state != StepState::Awaiting
                    || run.steps[0].step != "follow"
                    || run.steps[0].request_id.is_some()
                {
                    return Err(WorkflowError::Changed);
                }
                let step = &run.definition.steps[0];
                if step.id != "follow"
                    || !step.needs.is_empty()
                    || !matches!(&step.action,A::FollowUp{task:t,instruction:text,share} if t==task && text==instruction && share.is_empty())
                {
                    return Err(WorkflowError::InvalidInput);
                }
            }
            AutomationScope::Workflow {
                run: id,
                change,
                steps,
            } => {
                if &run.id != id || run.change != *change {
                    return Err(WorkflowError::Changed);
                }
                for key in steps {
                    let (step, row) = run
                        .definition
                        .steps
                        .iter()
                        .zip(&run.steps)
                        .find(|(d, r)| &d.id == key && &r.step == key)
                        .ok_or(WorkflowError::Changed)?;
                    if !matches!(row.state, StepState::Pending | StepState::Awaiting)
                        || row.request_id.is_some()
                    {
                        return Err(WorkflowError::NotReady);
                    }
                    match &step.action {
                        A::Agent { share, .. } | A::FollowUp { share, .. }
                            if share.is_empty() || self.allow_transfer => {}
                        A::Check { .. } => {}
                        _ => return Err(WorkflowError::InvalidInput),
                    }
                }
            }
        }
        Ok(())
    }
}
