use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ExternalProtocol {
    A2a,
    AgUi,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum AgentBinding {
    JsonRpc,
    HttpJson,
    Sse,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConnectionInfo {
    pub name: String,
    pub description: String,
    pub skills: Vec<String>,
    pub binding: AgentBinding,
    pub can_send: bool,
    pub can_cancel: bool,
    pub streaming: bool,
}

#[derive(Debug, Clone, Copy, Default, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ExternalState {
    #[default]
    Unknown,
    Submitted,
    Working,
    Completed,
    Failed,
    Canceled,
    InputRequired,
    AuthRequired,
    Rejected,
    Disconnected,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ExternalEventKind {
    User,
    Answer,
    Reasoning,
    Tool,
    ToolResult,
    Plan,
    State,
    Progress,
    Error,
    System,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExternalEvent {
    pub kind: ExternalEventKind,
    pub id: Option<String>,
    pub name: Option<String>,
    pub text: String,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExternalArtifact {
    pub name: String,
    pub mime: String,
    pub text: String,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExternalInterrupt {
    pub id: String,
    pub reason: String,
    pub detail: String,
    pub expires_at: Option<String>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExternalAnswer {
    pub id: String,
    pub cancelled: bool,
    pub payload: Option<String>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExternalInput {
    pub message: String,
    pub answers: Vec<ExternalAnswer>,
}

#[derive(Debug, Clone, Default, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExternalSnapshot {
    pub status_id: Option<String>,
    pub remote_id: Option<String>,
    pub context_id: Option<String>,
    pub thread_id: Option<String>,
    pub run_id: Option<String>,
    pub state: ExternalState,
    pub events: Vec<ExternalEvent>,
    pub artifacts: Vec<ExternalArtifact>,
    pub interrupts: Vec<ExternalInterrupt>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RemoteTask {
    pub id: String,
    pub context_id: Option<String>,
    pub state: ExternalState,
    pub label: String,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RemotePage {
    pub tasks: Vec<RemoteTask>,
    pub next: Option<String>,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ExternalFault {
    Invalid,
    Unsupported,
    ReadOnly,
    Changed,
    Unavailable,
    Auth,
    Protocol,
    TooLarge,
    Rejected,
    Disconnected,
    Canceled,
    Busy,
    NotFound,
    Secrets,
    Expired,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConnectionConfig {
    pub name: String,
    pub protocol: ExternalProtocol,
    pub endpoint: String,
    pub card_url: Option<String>,
    pub secret_ref: Option<String>,
    pub write: bool,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentConnection {
    pub id: String,
    pub version: u32,
    pub config: ConnectionConfig,
    pub info: Option<ConnectionInfo>,
    pub checked_ms: Option<i64>,
    pub archived: bool,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConnectionList {
    pub next: Option<String>,
    pub rev: String,
    pub items: Vec<AgentConnection>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SaveConnection {
    pub id: String,
    pub expect: u32,
    pub config: ConnectionConfig,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConnectionKey {
    pub id: String,
    pub version: u32,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConnectionRead {
    pub id: String,
    pub version: u32,
    pub page: Option<String>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExternalFetch {
    pub id: String,
    pub version: u32,
    pub remote_id: String,
    pub previous: Option<String>,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ExternalDelivery {
    Pending,
    Observed,
    Unconfirmed,
    Stopped,
    Rejected,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ExternalOperation {
    Send,
    Resume,
    Cancel,
    Lookup,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExternalHeader {
    pub id: String,
    pub connection: String,
    pub version: u32,
    pub origin: Option<String>,
    pub previous: Option<String>,
    pub operation: ExternalOperation,
    pub delivery: ExternalDelivery,
    pub state: ExternalState,
    pub remote_id: Option<String>,
    pub started_ms: i64,
    pub updated_ms: i64,
    pub update: u32,
    pub fault: Option<ExternalFault>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExternalTask {
    pub header: ExternalHeader,
    pub snapshot: ExternalSnapshot,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExternalKey {
    pub connection: String,
    pub task: String,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConnectionHistory {
    pub id: String,
    pub before: Option<String>,
    pub origin: Option<String>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExternalHistory {
    pub items: Vec<ExternalHeader>,
    pub more: bool,
    pub rev: String,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConnectionIntent {
    pub previous_update: Option<u32>,
    pub connection: String,
    pub version: u32,
    pub nonce: String,
    pub origin: Option<String>,
    pub previous: Option<String>,
    pub input: Option<ExternalInput>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConnectionPreview {
    pub intent: ConnectionIntent,
    pub expect: String,
    pub operation: ExternalOperation,
    pub endpoint: String,
    pub protocol: ExternalProtocol,
    pub remote_id: Option<String>,
    pub thread_id: Option<String>,
    pub masked: u32,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConnectionCommit {
    pub intent: ConnectionIntent,
    pub expect: String,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConnectionChange {
    pub connection: String,
    pub task: Option<String>,
    pub rev: String,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReplayTurn {
    pub id: String,
    pub generation: u32,
    pub turn: String,
    pub position: u64,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgUiReplay {
    pub thread_id: String,
    pub run_id: String,
    pub events: Vec<String>,
}
devbox_protocol::domain_error! {
    pub enum ConnectionError {
        Refused { reason:ExternalFault } = "connections.refused",
    }
}
impl From<ExternalFault> for ConnectionError {
    fn from(reason: ExternalFault) -> Self {
        Self::Refused { reason }
    }
}
impl From<ExternalFault> for devbox_protocol::Fail<ConnectionError> {
    fn from(reason: ExternalFault) -> Self {
        ConnectionError::from(reason).into()
    }
}
