//! Wire types of `runtime.overview`. No command, environment or unregistered path
//! belongs in them: every client may ask.
use crate::{DefinitionSource, Run, RunOwner, ScheduleOutcome, ScheduleUse};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum OverviewScope {
    All,
    /// Definitions and runs that belong to no project.
    Unlinked,
    Project {
        id: String,
    },
}

/// The declaration order is the order of the rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum OverviewGroup {
    Service,
    Task,
    Schedule,
    NoDefinition,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum OverviewState {
    Live,
    Failed,
    Other,
}

/// Sent back unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct OverviewCursor {
    pub snapshot: String,
    pub offset: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OverviewQuery {
    pub scope: OverviewScope,
    /// Part of a definition ID, in either case.
    #[serde(default)]
    pub text: Option<String>,
    /// Empty selects every group.
    #[serde(default)]
    pub kinds: Vec<OverviewGroup>,
    /// Empty selects every state.
    #[serde(default)]
    pub states: Vec<OverviewState>,
    #[serde(default)]
    pub cursor: Option<OverviewCursor>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    /// The revision and the time at which reading began.
    pub rev: String,
    pub read_ms: i64,
    pub rows: Vec<OverviewRow>,
    /// The same on every page.
    pub unavailable: Vec<UnavailableOwner>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub next_cursor: Option<OverviewCursor>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OverviewRow {
    pub owner: RunOwner,
    pub group: OverviewGroup,
    /// The definition ID; without a definition, the one the run recorded.
    pub id: String,
    pub definition: DefinitionState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub run: Option<OverviewRun>,
    /// The other live runs, newest first, up to 20.
    pub others: Vec<OverviewRun>,
    pub other_count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub schedule: Option<OverviewSchedule>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct OverviewRun {
    pub run: Run,
    /// Absent when it is not known: Windows runs and old records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub folder: Option<RunFolder>,
}

/// The folder a run started in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RunFolder {
    /// A registered project folder or one inside it.
    Project {
        path: String,
    },
    /// The work folder of an agent task.
    Agent {
        id: String,
    },
    Outside,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum DefinitionState {
    Known {
        source: DefinitionSource,
        needs_approval: bool,
    },
    Gone,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OverviewSchedule {
    pub task: String,
    pub cron: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub next_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last: Option<OverviewScheduleLast>,
    /// Only a personal schedule has one; without `on` it has no next time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub consent: Option<ScheduleUse>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OverviewScheduleLast {
    pub at_ms: i64,
    pub result: ScheduleOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub run_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct UnavailableOwner {
    pub owner: RunOwner,
    pub reason: UnavailableReason,
    /// When the definitions shown for it were read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_read_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum UnavailableReason {
    Folder,
    Config,
    Failed,
    Definition {
        id: String,
        reason: String,
    },
    /// The read began and did not answer within its two seconds.
    Timeout,
    /// This call ran out of time first; nothing is known about the project.
    NotReached,
}
