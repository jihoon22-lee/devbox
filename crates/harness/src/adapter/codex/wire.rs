//! What Codex writes, as far as it is read, and the line of a request. Unknown fields are
//! ignored.

use serde::de::{DeserializeOwned, IgnoredAny};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// A request without the `jsonrpc` field, which Codex leaves out too.
pub(super) fn request(id: u64, method: &str, params: &Value) -> String {
    json!({"id": id, "method": method, "params": params}).to_string()
}

pub(super) fn read<T: DeserializeOwned>(raw: &RawValue) -> Option<T> {
    serde_json::from_str(raw.get()).ok()
}

/// A request of the server has `method` and `id`, a notification `method` only, and a reply to
/// us `id` only.
#[derive(Deserialize)]
pub(super) struct Envelope {
    pub id: Option<Box<RawValue>>,
    pub method: Option<String>,
    pub params: Option<Box<RawValue>>,
    pub result: Option<Box<RawValue>>,
    pub error: Option<ErrorReply>,
}

impl Envelope {
    /// `None` for anything that is not one JSON object.
    pub fn parse(line: &[u8]) -> Option<Self> {
        // A struct would also be read from an array, field by field.
        if line.iter().find(|byte| !byte.is_ascii_whitespace()) != Some(&b'{') {
            return None;
        }
        serde_json::from_slice(line).ok()
    }
}

#[derive(Deserialize)]
pub(super) struct ErrorReply {
    #[serde(default)]
    pub message: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Initialized {
    #[serde(default)]
    pub user_agent: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Account {
    pub account: Option<IgnoredAny>,
    #[serde(default)]
    pub requires_openai_auth: bool,
}

#[derive(Deserialize)]
pub(super) struct Models {
    /// Read twice, entry by entry: as [`Model`], which the opening needs, and as
    /// [`ListedModel`].
    pub data: Vec<Box<RawValue>>,
}

/// What only the app's picker reads of an entry. One that cannot be read is left out there.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct ListedModel {
    pub model: String,
    pub display_name: Option<String>,
    pub hidden: bool,
    pub supported_reasoning_efforts: Vec<ListedEffort>,
    pub default_reasoning_effort: Option<String>,
    pub is_default: bool,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct ListedEffort {
    pub reasoning_effort: String,
}

/// Also kept in the adapter's state.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Model {
    pub model: String,
    pub is_default: bool,
    pub default_reasoning_effort: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct Config {
    /// Highest first. Required: read as none, a reply without them would widen the rights.
    pub layers: Vec<Layer>,
}

#[derive(Deserialize)]
pub(super) struct Layer {
    pub name: LayerName,
    pub config: Box<RawValue>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct LayerName {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub dot_codex_folder: Option<String>,
}

#[derive(Default, Deserialize)]
pub(super) struct LayerConfig {
    pub approval_policy: Option<Approval>,
    pub sandbox_mode: Option<String>,
    pub default_permissions: Option<String>,
    pub approvals_reviewer: Option<String>,
    pub sandbox_workspace_write: Option<LayerWorkspace>,
    pub permissions: Option<BTreeMap<String, IgnoredAny>>,
    pub model: Option<String>,
    pub model_reasoning_effort: Option<String>,
}

#[derive(Default, Deserialize)]
pub(super) struct LayerWorkspace {
    pub writable_roots: Option<Vec<String>>,
    pub network_access: Option<bool>,
    pub exclude_tmpdir_env_var: Option<bool>,
    pub exclude_slash_tmp: Option<bool>,
}

/// An approval policy, sent back as it was read. It is stored in that shape too, so it has no
/// tag.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub(super) enum Approval {
    Name(String),
    Granular { granular: BTreeMap<String, bool> },
}

/// Matches no reply.
impl Default for Approval {
    fn default() -> Self {
        Self::Name(String::new())
    }
}

impl Approval {
    /// A granular switch that is left out is off.
    pub fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Name(a), Self::Name(b)) => a == b,
            (Self::Granular { granular: a }, Self::Granular { granular: b }) => {
                let on = |map: &BTreeMap<String, bool>, key| map.get(key) == Some(&true);
                a.keys().chain(b.keys()).all(|key| on(a, key) == on(b, key))
            }
            _ => false,
        }
    }

    pub fn word(&self) -> &str {
        match self {
            Self::Name(name) => name,
            Self::Granular { .. } => "granular",
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ThreadReply {
    /// Not in `thread/settings/updated`, which otherwise says the same under two other names.
    #[serde(default)]
    pub thread: Option<Opened>,
    pub model: String,
    #[serde(default, alias = "effort")]
    pub reasoning_effort: Option<String>,
    pub approval_policy: Approval,
    pub approvals_reviewer: String,
    #[serde(alias = "sandboxPolicy")]
    pub sandbox: Sandbox,
    #[serde(default)]
    pub active_permission_profile: Option<Id>,
}

#[derive(Deserialize)]
pub(super) struct Id {
    pub id: String,
}

/// The thread of a `thread/start` or `thread/resume` reply.
#[derive(Deserialize)]
pub(super) struct Opened {
    pub id: String,
    /// Left unread here: one that is not understood must not fail the opening.
    #[serde(default)]
    pub turns: Option<Box<RawValue>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Sandbox {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub writable_roots: Vec<String>,
    #[serde(default)]
    network_access: Option<Network>,
}

/// A switch, or a word for a sandbox made outside Codex.
#[derive(Deserialize)]
#[serde(untagged)]
enum Network {
    Switch(bool),
    Word(String),
}

impl Sandbox {
    pub fn network(&self) -> bool {
        match &self.network_access {
            Some(Network::Switch(on)) => *on,
            Some(Network::Word(word)) => word == "enabled",
            None => false,
        }
    }
}

/// Only the thread a notification is about.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Scope {
    #[serde(default)]
    pub thread_id: Option<String>,
}

/// The turn a line is of, wherever it says it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Named {
    #[serde(default)]
    pub turn_id: Option<String>,
    #[serde(default)]
    pub turn: Option<Id>,
}

#[derive(Deserialize)]
pub(super) struct TurnNotice {
    /// `turn.items` is left unread: it repeats the items, raw reasoning included.
    pub turn: Turn,
}

#[derive(Deserialize)]
pub(super) struct Turn {
    pub id: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub error: Option<TurnError>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TurnError {
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub codex_error_info: Option<Box<RawValue>>,
}

/// `codexErrorInfo`: a name, or a name over its details.
#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum ErrorInfo {
    Name(String),
    Detailed(BTreeMap<String, ErrorDetail>),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ErrorDetail {
    #[serde(default)]
    pub http_status_code: Option<u16>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ErrorNotice {
    pub error: TurnError,
    #[serde(default)]
    pub will_retry: bool,
    pub turn_id: String,
}

#[derive(Deserialize)]
pub(super) struct Warning {
    /// `warning`
    pub message: Option<String>,
    /// `configWarning` and `deprecationNotice`
    pub summary: Option<String>,
    pub details: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Usage {
    pub token_usage: TokenUsage,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TokenUsage {
    pub total: Counts,
    pub last: Counts,
    #[serde(default)]
    pub model_context_window: Option<u64>,
}

#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase")]
#[derive(Default)]
pub(super) struct Counts {
    pub total_tokens: u64,
    pub input_tokens: u64,
    pub cached_input_tokens: u64,
    pub cache_write_input_tokens: u64,
    pub output_tokens: u64,
}

#[derive(Deserialize)]
pub(super) struct Skills {
    pub data: Vec<SkillFolder>,
}

#[derive(Deserialize)]
pub(super) struct SkillFolder {
    #[serde(default)]
    pub skills: Vec<Skill>,
}

#[derive(Deserialize)]
pub(super) struct Skill {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub path: String,
    #[serde(default)]
    pub enabled: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ItemNotice {
    pub turn_id: String,
    pub item: Box<RawValue>,
}

/// What every item has; the rest is read by its kind.
#[derive(Deserialize)]
pub(super) struct ItemHead {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
    #[serde(default)]
    pub status: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct UserMessage {
    #[serde(default)]
    pub client_id: Option<String>,
    #[serde(default)]
    pub content: Vec<Content>,
}

/// A part of a message or of a tool's result. Only the ones with text are shown.
#[derive(Deserialize)]
pub(super) struct Content {
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub text: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct AgentMessage {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub questions: Option<Vec<Question>>,
}

#[derive(Deserialize)]
pub(super) struct Question {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub options: Option<Vec<String>>,
}

/// Only the summary. The raw reasoning in `content` has no field, so it is never read.
#[derive(Deserialize)]
pub(super) struct Reasoning {
    #[serde(default)]
    pub summary: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CommandExecution {
    #[serde(default)]
    pub process_id: Option<String>,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub aggregated_output: Option<String>,
    #[serde(default)]
    pub exit_code: Option<i32>,
}

#[derive(Deserialize)]
pub(super) struct FileChange {
    #[serde(default)]
    pub changes: Vec<Change>,
    #[serde(default)]
    pub status: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct Change {
    pub path: String,
    pub kind: ChangeKind,
    #[serde(default)]
    pub diff: String,
}

#[derive(Deserialize)]
pub(super) struct ChangeKind {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub move_path: Option<String>,
}

/// `mcpToolCall`, `dynamicToolCall`, `collabAgentToolCall`, `webSearch`, `imageGeneration`.
/// The result of an image is its bytes and is not read.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ToolCall {
    pub tool: Option<String>,
    pub server: Option<String>,
    pub status: Option<String>,
    pub arguments: Option<Box<RawValue>>,
    pub prompt: Option<String>,
    pub query: Option<String>,
    pub revised_prompt: Option<String>,
    pub result: Option<Box<RawValue>>,
    pub error: Option<ErrorReply>,
    pub content_items: Option<Vec<Content>>,
}

#[derive(Deserialize)]
pub(super) struct McpResult {
    #[serde(default)]
    pub content: Vec<Content>,
}

#[derive(Deserialize)]
pub(super) struct Plan {
    #[serde(default)]
    pub text: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PlanUpdate {
    pub turn_id: String,
    pub plan: Vec<PlanStep>,
}

#[derive(Deserialize)]
pub(super) struct PlanStep {
    pub step: String,
    #[serde(default)]
    pub status: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Delta {
    pub turn_id: String,
    pub item_id: String,
    pub delta: String,
    #[serde(default)]
    pub summary_index: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SettingsNotice {
    pub thread_settings: ThreadReply,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Terminals {
    pub data: Vec<ListedTerminal>,
    #[serde(default)]
    pub next_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ListedTerminal {
    pub item_id: String,
    pub process_id: String,
    #[serde(default)]
    pub command: String,
}

#[derive(Deserialize)]
pub(super) struct Terminated {
    pub terminated: bool,
}

/// A page of `thread/items/list`.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct History {
    pub data: Vec<Entry>,
    pub next_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Entry {
    pub turn_id: String,
    pub item: Box<RawValue>,
    #[serde(default)]
    pub completed_at_ms: Option<IgnoredAny>,
}

/// A page of `thread/turns/list`.
#[derive(Deserialize)]
pub(super) struct LastTurn {
    pub data: Vec<Turn>,
}

#[derive(Deserialize)]
pub(super) struct ThreadStatus {
    pub thread: Statused,
}

#[derive(Deserialize)]
pub(super) struct Statused {
    pub status: Status,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Status {
    /// What it waits for the user for.
    #[serde(default)]
    pub active_flags: Vec<String>,
}
