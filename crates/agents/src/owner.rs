//! What a task may do with a project. A link alone (`project_id`) gives no rights: only the
//! location says whether the project's rules apply to the task.
use crate::model::{AgentTask, AgentsError, TaskLocation};

impl AgentTask {
    /// The project whose rules apply to this task. A folder task, linked or not, has none.
    pub fn owner_project(&self) -> Result<&str, AgentsError> {
        match self.location {
            TaskLocation::Project | TaskLocation::Worktree => self.project_id.as_deref(),
            TaskLocation::Managed | TaskLocation::Directory => None,
        }
        .ok_or(AgentsError::NotInProject)
    }

    /// The base branch the task's work is compared against.
    pub fn base(&self) -> Result<&str, AgentsError> {
        self.owner_project()?;
        self.base_branch.as_deref().ok_or(AgentsError::NoBaseBranch)
    }
}
