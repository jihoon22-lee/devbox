//! What Claude Code writes, as far as it is read, and the line of a control message of ours.
//! Unknown fields are ignored. The answers hold the user's environment and secrets, so a type
//! here has only the fields that are used.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::value::RawValue;
use serde_json::{Value, json};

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

/// One line of the tool.
#[derive(Deserialize)]
pub(super) struct Line<'a> {
    #[serde(rename = "type", default, deserialize_with = "loose")]
    pub kind: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub subtype: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub session_id: Option<String>,
    #[serde(skip)]
    bytes: &'a [u8],
}

impl Line<'_> {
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
