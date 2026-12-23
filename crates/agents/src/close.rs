//! The plain end of a task that has no work folder of its own to remove: the tool stops, the task
//! closes, and its files stay. The folder is never looked at, so one that vanished does not block it.
use crate::{
    actions::open,
    model::*,
    service::{AgentsService, Result},
    state::CloseHow,
    tool_lifecycle::Phase,
};
use devbox_protocol::Internal;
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
        self.close_task(&task.id, CloseHow::Ended, usage, |_, task| {
            task.terminal_id = None;
            Ok(())
        })
        .await?;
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
}
