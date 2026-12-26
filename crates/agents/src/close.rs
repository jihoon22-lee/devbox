//! End a task without Git cleanup. A cancelled start keeps whatever preparation created.
use crate::{
    actions::can_end,
    chat::{model::ChatProcess, store as chats},
    model::*,
    service::{AgentsService, Result},
    state::{AgentState, CloseHow},
    tool_lifecycle::Phase,
};
use devbox_protocol::Internal;
use serde::{Deserialize, Serialize};
use std::path::Path;
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CloseAgent {
    pub id: String,
    /// Only a confirmation that showed the tool running sends true.
    pub stop_running: bool,
    /// `state` of the `agents.work_running` the user confirmed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub confirmed: Option<String>,
}

/// A folder task, or a task in its project's folder that has nothing of Git to compare with. Any
/// other is closed by a discard or a merge, which keep a review record.
pub(crate) async fn ends_here(task: &AgentTask) -> bool {
    match task.location {
        TaskLocation::Managed | TaskLocation::Directory => true,
        TaskLocation::Project if task.worktree_path.is_none() && task.branch.is_none() => {
            match &task.base_branch {
                None => true,
                Some(base) => base_gone(Path::new(&task.workdir), base).await,
            }
        }
        TaskLocation::Project | TaskLocation::Worktree => false,
    }
}

/// Whether the repository can be read and `base` names no commit in it any more: a discard has
/// nothing to compare with then. A repository that cannot be read proves nothing.
async fn base_gone(repo: &Path, base: &str) -> bool {
    devbox_git::branches(repo)
        .await
        .is_ok_and(|names| names.iter().all(|name| name != base))
        && matches!(
            devbox_git::run::resolve(repo, base).await,
            Err(devbox_git::GitError::Failed { .. })
        )
}

impl AgentsService {
    /// The actor is held. A launch queued behind the hold will see the closed task.
    /// If the launch won the race, check the actual instruction rows before stopping it.
    pub(crate) async fn can_cancel_start_held(&self, task: &AgentTask) -> Result<bool> {
        if task.mode != AgentMode::Chat
            || task.state != AgentState::Preparing
            || !task.chat.is_some_and(|chat| {
                chat.generation == 0 && chat.process == ChatProcess::Starting && !chat.unknown
            })
        {
            return Ok(false);
        }
        let id = task.id.clone();
        self.db
            .read(move |tx| chats::before_first_send(tx, &id))
            .await
            .internal("check first instruction")
    }

    pub async fn close(&self, p: CloseAgent) -> Result<AgentTask> {
        let _guard = self.actions.lock().await;
        let task = self.get(&p.id).await?;
        let held = self
            .hold_chat(&task, p.stop_running, p.confirmed.as_deref())
            .await?;
        let cancelling = self.can_cancel_start_held(&task).await?;
        if !cancelling {
            can_end(&task)?;
        }
        // Checkout or copying may still be in progress. The held actor will see Closed
        // before it can launch. Only a normal worktree end needs proof of absence.
        let worktree = task.location == TaskLocation::Worktree;
        let available = if worktree {
            cancelling || self.worktree_gone(&task).await
        } else {
            ends_here(&task).await
        };
        if !available {
            return Err(AgentsError::CloseUnavailable.into());
        }
        // A conversation has no terminal, and was asked about.
        if !p.stop_running && self.tool_alive(&task).await? {
            return Err(AgentsError::ToolRunning.into());
        }
        if worktree {
            self.look_again(&held, &task).await?;
        }
        self.quiesce(&task).await?;
        let usage = self.closure_usage(&task.id).await;
        if worktree && !cancelling && !self.worktree_gone(&task).await {
            return Err(AgentsError::CloseUnavailable.into());
        }
        self.close_task(&task.id, CloseHow::Ended, usage, |_, task| {
            task.terminal_id = None;
            // No review was stored. Keep the worktree and branch names for the record.
            task.base_branch = None;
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
