use crate::{RunOwner, exit_record::ExitRecord};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum RunKind {
    Task,
    Service,
    Scheduled,
    AgentTest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum RunState {
    Starting,
    Running,
    Restarting,
    Exited,
    Failed,
    Stopped,
}
impl RunState {
    pub fn is_live(self) -> bool {
        matches!(self, Self::Starting | Self::Running | Self::Restarting)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WindowsRun {
    pub directory: String,
    pub notice: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub id: String,
    pub project_id: Option<String>,
    pub def_id: String,
    pub kind: RunKind,
    pub state: RunState,
    pub exit: Option<ExitRecord>,
    pub started_ms: u64,
    pub ended_ms: Option<u64>,
    pub restarts: u32,
    pub unit: String,
    pub ready: bool,
    pub pid: Option<u32>,
    pub port: Option<u16>,
    pub attempt_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub graph_fingerprint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub agent_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub windows: Option<WindowsRun>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartRun {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub owner: Option<RunOwner>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub project_id: Option<String>,
    pub id: String,
    #[serde(default)]
    pub worktree: Option<String>,
}
#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UndoStop {
    pub run_id: String,
    pub attempt_id: Option<String>,
    pub graph_fingerprint: Option<String>,
}
#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RunId {
    pub run_id: String,
}
#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RunsQuery {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub owner: Option<RunOwner>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub agent_id: Option<String>,
    #[serde(default = "default_limit")]
    pub limit: u32,
    /// Runs of one definition; its ID is unique only within one owner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub def_id: Option<String>,
    /// Without one the call answers a single unpaged list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cursor: Option<RunsCursor>,
}
impl Default for RunsQuery {
    fn default() -> Self {
        Self {
            owner: None,
            project_id: None,
            agent_id: None,
            limit: default_limit(),
            def_id: None,
            cursor: None,
        }
    }
}
fn default_limit() -> u32 {
    100
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "at", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum RunsCursor {
    Newest,
    /// The last row of the page before; callers send it back unchanged.
    After {
        started_ms: i64,
        id: String,
        filter: String,
    },
}
#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RunsResult {
    pub rev: String,
    pub items: Vec<Run>,
    /// Present only when a cursor was sent and older rows remain.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub next_cursor: Option<RunsCursor>,
}

#[derive(Debug, Serialize, Deserialize, TS)]
pub struct RunDetail {
    pub rev: String,
    pub run: Run,
    /// The absolute folder a Linux run started in; absent for Windows runs and old records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cwd: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct RunSummaryQuery {
    // Only the explicit diagnostics action requests the file scan.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub storage: bool,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RunStorage {
    pub rows: u64,
    pub record_bytes: u64,
    pub log_files: u64,
    pub log_bytes: u64,
    pub partial: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RunSummary {
    pub rev: String,
    pub active: u32,
    pub active_services: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub storage: Option<RunStorage>,
}
