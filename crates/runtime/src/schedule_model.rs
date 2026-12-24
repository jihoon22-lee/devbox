use crate::RunOwner;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct PendingScheduleNoticesQuery {}

#[derive(Debug, Serialize, Deserialize, TS)]
pub struct PendingScheduleNotices {
    pub items: Vec<devbox_core::notify::Notification>,
}

#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SchedulesQuery {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub owner: Option<RunOwner>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub project_id: Option<String>,
}
#[derive(Debug, Serialize, Deserialize, TS)]
pub struct SchedulesResult {
    pub items: Vec<ScheduleStatus>,
}
#[derive(Debug, Serialize, Deserialize, TS)]
pub struct ScheduleStatus {
    pub id: String,
    pub cron: String,
    // UTC RFC3339 timestamp, absent when no future occurrence exists.
    pub next: Option<String>,
    pub last: Option<ScheduleLast>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ScheduleLast {
    pub at: String,
    pub result: ScheduleOutcome,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ScheduleOutcome {
    Claimed,
    Running,
    Succeeded,
    Failed,
    Stopped,
    SkippedMissed,
    SkippedTrust,
    /// Claimed, and Devbox stopped before it could learn how it ended. It is not started again.
    Unknown,
}

impl ScheduleOutcome {
    pub(crate) fn from_run_state(state: crate::RunState) -> Self {
        match state {
            crate::RunState::Starting | crate::RunState::Running | crate::RunState::Restarting => {
                Self::Running
            }
            crate::RunState::Exited => Self::Succeeded,
            crate::RunState::Failed => Self::Failed,
            crate::RunState::Stopped => Self::Stopped,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ScheduleClaim {
    pub project_id: Option<String>,
    pub schedule_id: String,
    pub task: String,
    pub at: i64,
}
