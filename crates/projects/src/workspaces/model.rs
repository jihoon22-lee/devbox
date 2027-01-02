use devbox_protocol::domain_error;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

domain_error! {
    pub enum WorkspaceError {
        InvalidInput = "workspaces.invalid_input",
        NotFound = "workspaces.not_found",
        Changed = "workspaces.changed",
        Busy = "workspaces.busy",
        Limit = "workspaces.limit",
        NotReady = "workspaces.not_ready",
        UnsafeMember = "workspaces.unsafe_member",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum WorkspaceMode {
    Chat,
    Cli,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum WorkspaceIssue {
    Missing,
    Untrusted,
    Moved,
    Base,
    Profile,
    Disabled,
    Rejected,
    Changed,
    Unconfirmed,
    Mismatch,
    Failed,
    Readying,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkspaceStep {
    pub text: String,
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Workspace {
    pub id: String,
    pub name: String,
    pub version: u32,
    pub updated_ms: i64,
    pub plan: Vec<WorkspaceStep>,
    pub members: Vec<WorkspaceMember>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkspaceMember {
    pub project_id: String,
    pub role: String,
    pub base_branch: String,
    pub profile: String,
    pub mode: WorkspaceMode,
    pub task: Option<String>,
    /// The daemon's request receipt, independent of whether the response reached the app.
    pub request: Option<String>,
    pub issue: Option<WorkspaceIssue>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkspaceDraft {
    pub id: String,
    pub name: String,
    pub plan: Vec<WorkspaceStep>,
    pub members: Vec<WorkspaceAssignment>,
    pub expect: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkspaceAssignment {
    pub project_id: String,
    pub role: String,
    pub base_branch: String,
    pub profile: String,
    pub mode: WorkspaceMode,
    /// An omitted field must not detach an existing task.
    #[serde(deserialize_with = "explicit_task")]
    pub task: Option<String>,
}

fn explicit_task<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Option<String>, D::Error> {
    Option::deserialize(de)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceHeader {
    pub id: String,
    pub name: String,
    pub version: u32,
    pub updated_ms: i64,
    pub count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceList {
    pub rev: String,
    pub items: Vec<WorkspaceHeader>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkspaceKey {
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkspaceDelete {
    pub id: String,
    pub expect: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkspaceAction {
    pub id: String,
    pub expect: String,
    pub projects: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceStatus {
    pub workspace: Workspace,
    pub members: Vec<WorkspaceCheck>,
    pub expect: String,
    pub rev: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceCheck {
    pub project_id: String,
    pub name: Option<String>,
    pub path: Option<String>,
    pub base_oid: Option<String>,
    pub config_digest: Option<String>,
    /// Display name only. No command line or setup content.
    pub command: Option<String>,
    pub setup_count: u32,
    pub copy_count: u32,
    pub task: Option<String>,
    pub workdir: Option<String>,
    pub branch: Option<String>,
    pub state: Option<String>,
    pub issue: Option<WorkspaceIssue>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceChanged {
    pub id: String,
    pub version: u32,
    pub rev: String,
}
