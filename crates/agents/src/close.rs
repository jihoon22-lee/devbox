//! The plain end of a task that has no work folder of its own to remove: the tool stops, the task
//! closes, and its files stay. The folder is never looked at, so one that vanished does not block it.
use crate::{
    actions::open,
    first_instruction,
    model::*,
    service::{AgentsService, Result, apply_event, changed, now_ms},
    state::{AgentEvent, CloseHow},
    store,
    tool_lifecycle::Phase,
};
use devbox_protocol::{Fail, Internal};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloseAgent {
    pub id: String,
    /// Only a confirmation that showed the tool running sends true.
    pub stop_running: bool,
}

/// A folder task, or a task in its project's folder that has nothing of Git. Any other is closed by
/// a discard or a merge, which keep a review record.
fn ends_here(task: &AgentTask) -> bool {
    match task.location {
        TaskLocation::Managed | TaskLocation::Directory => true,
        TaskLocation::Project => {
            task.worktree_path.is_none() && task.branch.is_none() && task.base_branch.is_none()
        }
        TaskLocation::Worktree => false,
    }
}

impl AgentsService {
    pub async fn close(&self, p: CloseAgent) -> Result<AgentTask> {
        let _guard = self.actions.lock().await;
        let task = self.get(&p.id).await?;
        open(&task)?;
        if !ends_here(&task) {
            return Err(AgentsError::CloseUnavailable.into());
        }
        if !p.stop_running && self.tool_alive(&task).await? {
            return Err(AgentsError::ToolRunning.into());
        }
        self.quiesce(&task).await?;
        let usage = self.closure_usage(&task.id).await;
        self.end_record(&task.id, usage).await?;
        self.get(&task.id).await
    }

    /// The terminal is there and nothing proves that this launch's tool ended.
    async fn tool_alive(&self, task: &AgentTask) -> Result<bool> {
        let Some(terminal) = &task.terminal_id else {
            return Ok(false);
        };
        let sessions = self
            .terminal
            .tmux()
            .list()
            .await
            .internal("close session list")?;
        Ok(sessions.iter().any(|s| &s.name == terminal)
            && !matches!(self.tool_phase(task).await, Ok(Some(Phase::Ended(_)))))
    }

    /// `close_record` without its review.
    async fn end_record(&self, id: &str, usage: AgentUsage) -> Result<()> {
        let id = id.to_owned();
        let hub = self.hub.clone();
        let approvals = self.approvals.clone();
        self.db
            .write_checked_with_commit(
                move |tx| {
                    let Some(mut task) = store::get(tx, &id)? else {
                        return Ok(Err(AgentsError::NotFound { id }));
                    };
                    let previous = task.state;
                    if let Err(Fail::Domain(error)) = open(&task) {
                        return Ok(Err(error));
                    }
                    // A closing read without tokens keeps the total last read while the task was
                    // open, which may miss the tokens since.
                    if usage.tokens.is_some() || task.tokens.is_none() {
                        task.tokens = usage.tokens;
                        task.tokens_truncated = usage.truncated;
                    } else {
                        task.tokens_truncated = true;
                    }
                    let how = CloseHow::Ended;
                    task.closed_how = Some(how);
                    task.closed_ms = Some(now_ms());
                    task.terminal_id = None;
                    let queued = first_instruction::is_queued(&task);
                    apply_event(&mut task, &AgentEvent::Closed { how }, now_ms());
                    approvals.forget(&id);
                    store::put(tx, &task)?;
                    Ok(Ok((task, previous, queued)))
                },
                move |(task, previous, queued), rev| {
                    first_instruction::log_ended(*queued, task);
                    changed(&hub, task, rev, task.state != *previous)
                },
            )
            .await
            .internal("end agent task")?
            .map_err(Fail::Domain)?;
        Ok(())
    }
}
