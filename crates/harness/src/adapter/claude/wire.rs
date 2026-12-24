//! What Claude Code writes, as far as it is read, and the line of a control message of ours.
//! Unknown fields are ignored. The answers hold the user's environment and secrets, so a type
//! here has only the fields that are used.

use crate::model::text::sha256_hex;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::value::RawValue;
use serde_json::{Value, json};
use std::collections::BTreeMap;

mod asks;
pub(super) use asks::{CanUseTool, ControlRequest, HookCallback, HookInput, ToolRequest};

/// An instruction; `uuid` is how the tool names it from then on.
pub(super) fn user_message(uuid: &str, text: &str, priority: &str) -> String {
    json!({
        "type": "user",
        "message": {"role": "user", "content": [{"type": "text", "text": text}]},
        "parent_tool_use_id": null,
        "session_id": "",
        "uuid": uuid,
        "priority": priority,
    })
    .to_string()
}

pub(super) fn request(id: &str, request: &Value) -> String {
    json!({"type": "control_request", "request_id": id, "request": request}).to_string()
}

/// For `#[serde(default, deserialize_with = "loose")]`: a field of another type counts as missing
/// instead of losing the line.
pub(super) fn loose<'de, D: Deserializer<'de>, T: DeserializeOwned>(
    from: D,
) -> Result<Option<T>, D::Error> {
    let raw = Box::<RawValue>::deserialize(from)?;
    Ok(serde_json::from_str(raw.get()).ok())
}

/// [`loose`] for a list: an entry that cannot be read is left out, not the whole list.
fn each<'de, D: Deserializer<'de>, T: DeserializeOwned>(
    from: D,
) -> Result<Option<Vec<T>>, D::Error> {
    let entries: Option<Vec<Box<RawValue>>> = loose(from)?;
    Ok(entries.map(|entries| {
        let read = |entry: Box<RawValue>| serde_json::from_str(entry.get()).ok();
        entries.into_iter().filter_map(read).collect()
    }))
}

/// Levels of a settings file whose keys are put in order; what is deeper is taken as written.
const MAX_DEPTH: u32 = 64;

#[derive(Deserialize)]
struct RawSettings {
    #[serde(default, deserialize_with = "each")]
    sources: Option<Vec<RawSource>>,
}

#[derive(Deserialize)]
struct RawSource {
    #[serde(default, deserialize_with = "loose")]
    source: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    settings: Option<Box<RawValue>>,
}

/// Tells whether the folder's settings in a `get_settings` answer are those of another one,
/// without keeping anything of them: they hold variables and secrets.
pub(super) fn folder_digest(body: &str) -> String {
    let answer: Option<RawSettings> = serde_json::from_str(body).ok();
    let mut text = String::new();
    for source in answer
        .and_then(|answer| answer.sources)
        .into_iter()
        .flatten()
    {
        let Some(name @ ("projectSettings" | "localSettings")) = source.source.as_deref() else {
            continue;
        };
        text.push_str(name);
        match &source.settings {
            Some(settings) => ordered(settings.get(), MAX_DEPTH, &mut text),
            None => text.push_str("null"),
        }
        text.push('\n');
    }
    sha256_hex(text.as_bytes())
}

/// `json` with the keys of its objects in order: the tool may write the same ones differently.
fn ordered(json: &str, depth: u32, out: &mut String) {
    let Some(depth) = depth.checked_sub(1) else {
        return out.push_str(json);
    };
    if let Ok(object) = serde_json::from_str::<BTreeMap<String, Box<RawValue>>>(json) {
        out.push('{');
        for (key, value) in object {
            out.push_str(&Value::from(key).to_string());
            out.push(':');
            ordered(value.get(), depth, out);
            out.push(',');
        }
        out.push('}');
    } else if let Ok(list) = serde_json::from_str::<Vec<Box<RawValue>>>(json) {
        out.push('[');
        for value in list {
            ordered(value.get(), depth, out);
            out.push(',');
        }
        out.push(']');
    } else {
        out.push_str(json);
    }
}

/// One line of the tool.
#[derive(Deserialize)]
pub(super) struct Line<'a> {
    #[serde(rename = "type", default, deserialize_with = "loose")]
    pub kind: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub subtype: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub session_id: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub status: Option<String>,
    /// Set on a line of a subagent.
    #[serde(default, deserialize_with = "loose")]
    pub parent_tool_use_id: Option<String>,
    #[serde(default, deserialize_with = "each")]
    user_message_uuids: Option<Vec<String>>,
    #[serde(skip)]
    bytes: &'a [u8],
}

impl Line<'_> {
    /// The instructions the line says it answers.
    pub fn uuids(&self) -> &[String] {
        self.user_message_uuids.as_deref().unwrap_or_default()
    }

    pub fn read<T: DeserializeOwned>(&self) -> Option<T> {
        serde_json::from_slice(self.bytes).ok()
    }
}

/// `None` for anything that is not one JSON object. `kind`, `subtype` and `session_id` are read
/// first, the rest on demand.
pub(super) fn parse(line: &[u8]) -> Option<Line<'_>> {
    // A struct would also be read from an array, field by field.
    if line.iter().find(|byte| !byte.is_ascii_whitespace()) != Some(&b'{') {
        return None;
    }
    let mut read: Line = serde_json::from_slice(line).ok()?;
    read.bytes = line;
    Some(read)
}

#[derive(Deserialize)]
pub(super) struct ControlResponse {
    #[serde(default, deserialize_with = "loose")]
    pub response: Option<Response>,
}

/// The answer to a control message of ours.
#[derive(Deserialize)]
pub(super) struct Response {
    #[serde(default, deserialize_with = "loose")]
    pub subtype: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub request_id: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub response: Option<Box<RawValue>>,
    #[serde(default, deserialize_with = "loose")]
    pub error: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct TurnResult {
    #[serde(default, deserialize_with = "loose")]
    pub startup_failure_reason: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub terminal_reason: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub is_error: Option<bool>,
    #[serde(default, deserialize_with = "loose")]
    pub result: Option<String>,
    #[serde(default, deserialize_with = "each")]
    pub errors: Option<Vec<String>>,
    #[serde(default, deserialize_with = "loose")]
    pub prompt_ending: Option<Outcome>,
    #[serde(default, deserialize_with = "loose")]
    pub api_error_status: Option<u16>,
    #[serde(default, deserialize_with = "loose")]
    pub api_error: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub model_usage_since_last_result: Option<BTreeMap<String, Usage>>,
}

/// `prompt_ending` of a result and `prompt_submit_outcome` of an `informational` line.
#[derive(Deserialize)]
pub(super) struct Outcome {
    #[serde(default, deserialize_with = "loose")]
    pub kind: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub reason: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Usage {
    #[serde(default, deserialize_with = "loose")]
    pub input_tokens: Option<u64>,
    #[serde(default, deserialize_with = "loose")]
    pub output_tokens: Option<u64>,
    #[serde(default, deserialize_with = "loose")]
    pub cache_read_input_tokens: Option<u64>,
    #[serde(default, deserialize_with = "loose")]
    pub cache_creation_input_tokens: Option<u64>,
}

/// The answer to `get_context_usage`.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ContextUsage {
    #[serde(default, deserialize_with = "loose")]
    pub total_tokens: Option<u64>,
    #[serde(default, deserialize_with = "loose")]
    pub max_tokens: Option<u64>,
}

#[derive(Deserialize)]
pub(super) struct Lifecycle {
    #[serde(default, deserialize_with = "loose")]
    pub command_uuid: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub state: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct StreamEvent {
    #[serde(default, deserialize_with = "loose")]
    pub event: Option<Event>,
    #[serde(default, deserialize_with = "loose")]
    pub abandoned_blocks: Option<Abandoned>,
}

#[derive(Deserialize)]
pub(super) struct Event {
    #[serde(rename = "type", default, deserialize_with = "loose")]
    pub kind: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub index: Option<u32>,
    #[serde(default, deserialize_with = "loose")]
    pub message: Option<Message>,
    #[serde(default, deserialize_with = "loose")]
    pub delta: Option<Delta>,
}

/// The answer the tool gave up and writes again, as `message_stop` says it.
#[derive(Deserialize)]
pub(super) struct Abandoned {
    #[serde(default, deserialize_with = "loose")]
    pub api_message_id: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub from_block_index: Option<u32>,
}

#[derive(Deserialize)]
pub(super) struct Delta {
    #[serde(default, deserialize_with = "loose")]
    pub text: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub thinking: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct Assistant {
    #[serde(default, deserialize_with = "loose")]
    pub message: Option<Message>,
    #[serde(default, deserialize_with = "loose")]
    pub is_api_error_message: Option<bool>,
    #[serde(default, deserialize_with = "loose")]
    pub error: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub local_command_source: Option<String>,
}

#[derive(Default, Deserialize)]
pub(super) struct Message {
    #[serde(default, deserialize_with = "loose")]
    pub id: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub model: Option<String>,
    #[serde(default, deserialize_with = "each")]
    pub content: Option<Vec<Block>>,
}

#[derive(Deserialize)]
pub(super) struct Block {
    #[serde(rename = "type", default, deserialize_with = "loose")]
    pub kind: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub text: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub thinking: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub id: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub name: Option<String>,
    /// Kept as written: it is shown letter for letter.
    #[serde(default, deserialize_with = "loose")]
    pub input: Option<Box<RawValue>>,
}

/// What a tool call's input says of a file or a command. Unknown fields are ignored.
#[derive(Default, Deserialize)]
pub(super) struct Input {
    #[serde(default, deserialize_with = "loose")]
    pub command: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub file_path: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub content: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub old_string: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub new_string: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub notebook_path: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub new_source: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub edit_mode: Option<String>,
}

/// A `user` line of the tool: the results of calls among others.
#[derive(Deserialize)]
pub(super) struct Returned {
    #[serde(default, rename = "isReplay", deserialize_with = "loose")]
    pub is_replay: Option<bool>,
    #[serde(default, rename = "isSynthetic", deserialize_with = "loose")]
    pub is_synthetic: Option<bool>,
    #[serde(default, deserialize_with = "loose")]
    pub message: Option<ReturnedMessage>,
    /// An object, or the text of an error.
    #[serde(default, deserialize_with = "loose")]
    pub tool_use_result: Option<Box<RawValue>>,
    #[serde(default, deserialize_with = "each")]
    pub tool_result_meta: Option<Vec<Meta>>,
}

#[derive(Deserialize)]
pub(super) struct ReturnedMessage {
    /// A text alone is what a subagent was told, and is not read.
    #[serde(default, deserialize_with = "each")]
    pub content: Option<Vec<ToolResult>>,
}

#[derive(Deserialize)]
pub(super) struct ToolResult {
    #[serde(rename = "type", default, deserialize_with = "loose")]
    pub kind: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub tool_use_id: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub is_error: Option<bool>,
    /// A text or a list of blocks.
    #[serde(default, deserialize_with = "loose")]
    pub content: Option<Box<RawValue>>,
}

/// One block of a result's text.
#[derive(Deserialize)]
pub(super) struct Part {
    #[serde(rename = "type", default, deserialize_with = "loose")]
    pub kind: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub text: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct Meta {
    #[serde(default, deserialize_with = "loose")]
    pub id: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub permission_decision: Option<Decision>,
    #[serde(default, deserialize_with = "loose")]
    pub non_execution_kind: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub stop_kind: Option<String>,
    /// A hook ran the call with another input.
    #[serde(default, deserialize_with = "loose")]
    pub input_changed: Option<bool>,
    /// Pieces of the result's text that are said to the model.
    #[serde(default, deserialize_with = "each")]
    pub for_claude: Option<Vec<String>>,
}

#[derive(Deserialize)]
pub(super) struct Decision {
    #[serde(default, deserialize_with = "loose")]
    pub decision: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub source: Option<String>,
}

/// `tool_use_result` when it is an object, as far as it is read. Fields with a whole file
/// (`originalFile`, `updated_file`) are left out on purpose.
#[derive(Default, Deserialize)]
pub(super) struct Done {
    /// The size of the whole output, when the tool kept it in a file.
    #[serde(default, rename = "persistedOutputSize", deserialize_with = "loose")]
    pub persisted_output_size: Option<u64>,
    #[serde(default, deserialize_with = "loose")]
    pub edit_mode: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub stdout: Option<String>,
    #[serde(
        default,
        rename = "returnCodeInterpretation",
        deserialize_with = "loose"
    )]
    pub return_code_interpretation: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub status: Option<String>,
    /// Of `Write`: the new content. Of `Agent`: blocks of text.
    #[serde(default, deserialize_with = "loose")]
    pub content: Option<Box<RawValue>>,
    #[serde(rename = "type", default, deserialize_with = "loose")]
    pub kind: Option<String>,
    #[serde(default, rename = "filePath", deserialize_with = "loose")]
    pub file_path: Option<String>,
    #[serde(default, rename = "structuredPatch", deserialize_with = "each")]
    pub structured_patch: Option<Vec<Hunk>>,
    #[serde(default, deserialize_with = "loose")]
    pub notebook_path: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub old_source: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub new_source: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Hunk {
    #[serde(default, deserialize_with = "loose")]
    pub old_start: Option<u64>,
    #[serde(default, deserialize_with = "loose")]
    pub old_lines: Option<u64>,
    #[serde(default, deserialize_with = "loose")]
    pub new_start: Option<u64>,
    #[serde(default, deserialize_with = "loose")]
    pub new_lines: Option<u64>,
    #[serde(default, deserialize_with = "each")]
    pub lines: Option<Vec<String>>,
}

/// The `system` lines that become notices.
#[derive(Deserialize)]
pub(super) struct Told {
    #[serde(default, deserialize_with = "loose")]
    pub prompt_submit_outcome: Option<Outcome>,
    #[serde(default, deserialize_with = "loose")]
    pub content: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub text: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub level: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub error: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub error_status: Option<u16>,
    #[serde(default, deserialize_with = "loose")]
    pub attempt: Option<u32>,
    #[serde(default, deserialize_with = "loose")]
    pub max_retries: Option<u32>,
}

/// The answer to `initialize`.
#[derive(Default, Deserialize)]
pub(super) struct Initialized {
    #[serde(default, deserialize_with = "loose")]
    pub claude_code_version: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub current_permission_mode: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub account: Option<Account>,
    #[serde(default, deserialize_with = "each")]
    pub models: Option<Vec<Model>>,
    #[serde(default, deserialize_with = "each")]
    pub commands: Option<Vec<Command>>,
    #[serde(default, deserialize_with = "loose")]
    pub work_in_flight: Option<WorkInFlight>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Account {
    #[serde(default, deserialize_with = "loose")]
    pub token_source: Option<String>,
    /// Where an API key came from, never the key.
    #[serde(default, deserialize_with = "loose")]
    pub api_key_source: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub api_provider: Option<String>,
}

/// Also kept in the adapter's state.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Model {
    #[serde(default, deserialize_with = "loose")]
    pub value: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub resolved_model: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub display_name: Option<String>,
    #[serde(default, deserialize_with = "each")]
    pub supported_effort_levels: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Command {
    #[serde(default, deserialize_with = "loose")]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub description: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub menu_description: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct WorkInFlight {
    #[serde(default, deserialize_with = "each")]
    pub session_cron_list: Option<Vec<Cron>>,
}

#[derive(Deserialize)]
pub(super) struct Cron {
    #[serde(default, deserialize_with = "loose")]
    pub id: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub schedule: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub prompt: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub recurring: Option<bool>,
}

/// The answer to `get_settings`. Also kept in the adapter's state while it opens.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct Settings {
    #[serde(default, deserialize_with = "loose")]
    pub applied: Option<Applied>,
    #[serde(default, deserialize_with = "loose")]
    pub effective: Option<Effective>,
    #[serde(default, deserialize_with = "each")]
    pub sources: Option<Vec<Source>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct Applied {
    #[serde(default, deserialize_with = "loose")]
    pub model: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub effort: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct Effective {
    #[serde(default, deserialize_with = "loose")]
    pub model: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct Source {
    #[serde(default, deserialize_with = "loose")]
    pub source: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub settings: Option<SourceSettings>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SourceSettings {
    #[serde(default, deserialize_with = "loose")]
    pub permissions: Option<Permissions>,
    #[serde(default, deserialize_with = "loose")]
    pub use_auto_mode_during_plan: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Permissions {
    #[serde(default, deserialize_with = "loose")]
    pub default_mode: Option<String>,
}

/// The answer to `set_model`.
#[derive(Default, Deserialize)]
pub(super) struct ModelSet {
    #[serde(default, deserialize_with = "loose")]
    pub model: Option<String>,
}

/// The answer to `set_permission_mode`.
#[derive(Default, Deserialize)]
pub(super) struct ModeSet {
    #[serde(default, deserialize_with = "loose")]
    pub mode: Option<String>,
}

/// What `system` `init` and `status` say of the settings.
#[derive(Deserialize)]
pub(super) struct Changed {
    #[serde(default, deserialize_with = "loose")]
    pub model: Option<String>,
    #[serde(default, rename = "permissionMode", deserialize_with = "loose")]
    pub permission_mode: Option<String>,
}

/// `system` `commands_changed`.
#[derive(Deserialize)]
pub(super) struct CommandsChanged {
    #[serde(default, deserialize_with = "each")]
    pub commands: Option<Vec<Command>>,
}
