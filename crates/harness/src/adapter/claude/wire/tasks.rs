//! The `system` lines about what runs beside the turn.

use super::{each, loose};
use serde::Deserialize;

/// `background_tasks_changed`.
#[derive(Deserialize)]
pub(in super::super) struct TasksChanged {
    /// Missing or not a list says nothing, unlike an empty one.
    #[serde(default, deserialize_with = "each")]
    pub tasks: Option<Vec<ListedTask>>,
}

#[derive(Deserialize)]
pub(in super::super) struct ListedTask {
    #[serde(default, deserialize_with = "loose")]
    pub task_id: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub task_type: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub description: Option<String>,
    /// The tool runs it for itself.
    #[serde(default, deserialize_with = "loose")]
    pub ambient: Option<bool>,
}

/// `task_started`.
#[derive(Deserialize)]
pub(in super::super) struct StartedTask {
    #[serde(default, deserialize_with = "loose")]
    pub task_id: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub task_type: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub tool_use_id: Option<String>,
    /// The task of the subagent that runs it.
    #[serde(default, deserialize_with = "loose")]
    pub parent_task_id: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub description: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub ambient: Option<bool>,
}

/// `task_notification`.
#[derive(Deserialize)]
pub(in super::super) struct OverTask {
    #[serde(default, deserialize_with = "loose")]
    pub task_id: Option<String>,

    #[serde(default, deserialize_with = "loose")]
    pub tool_use_id: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub status: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub summary: Option<String>,
}
