use crate::{RunDef, RunOwner, ScheduleDef};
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
    /// Only a personal schedule has one; without `on` it has no next time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub consent: Option<ScheduleUse>,
}
/// What the user confirmed of a personal schedule, compared with what is stored now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ScheduleUse {
    /// The confirmed definition still matches but a folder cannot be checked.
    Unavailable,
    /// Never confirmed.
    Off,
    On,
    /// Changed after it was confirmed.
    Changed,
}
/// A personal schedule. A project's schedules follow the project's approval.
#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct PersonalScheduleId {
    pub id: String,
}
#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct UseSchedule {
    pub id: String,
    /// The one of the preview the user confirms.
    pub digest: String,
}
#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SchedulePreviewed {
    /// The same paths now name different directories.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub folder_changed: Option<bool>,
    pub digest: String,
    pub state: ScheduleUse,
    pub schedule: ScheduleDef,
    /// In start order; the last one is the scheduled task.
    pub steps: Vec<RunDef>,
    /// The next three times.
    pub next_ms: Vec<i64>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ScheduleLast {
    /// Used locally to deduplicate the daily note. Preserve the 1.0.5 wire shape.
    #[serde(skip)]
    #[ts(skip)]
    pub run_id: Option<String>,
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

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct ScheduleClaim {
    pub project_id: Option<String>,
    pub schedule_id: String,
    pub task: String,
    pub at: i64,
}
