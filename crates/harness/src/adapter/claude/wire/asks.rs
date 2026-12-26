//! What the tool asks of us: `control_request` and `control_cancel_request`.

use super::loose;
use serde::Deserialize;
use serde_json::value::RawValue;

#[derive(Deserialize)]
pub(in super::super) struct ControlRequest {
    #[serde(default, deserialize_with = "loose")]
    pub request_id: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub request: Option<Box<RawValue>>,
}

/// `request` of a `control_request`, as far as it is read.
#[derive(Default, Deserialize)]
pub(in super::super) struct CanUseTool {
    #[serde(default, deserialize_with = "loose")]
    pub subtype: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub tool_name: Option<String>,
    /// What would run: a hook may have changed what the call said.
    #[serde(default, deserialize_with = "loose")]
    pub input: Option<Box<RawValue>>,
    /// All or nothing: an entry that cannot be read must not be passed over.
    #[serde(default, deserialize_with = "loose")]
    pub permission_suggestions: Option<Vec<Suggestion>>,
    #[serde(default, deserialize_with = "loose")]
    pub suppress_always_allow_rule: Option<bool>,
    #[serde(default, deserialize_with = "loose")]
    pub requires_user_interaction: Option<bool>,
    #[serde(default, deserialize_with = "loose")]
    pub decision_reason: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub decision_reason_type: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub blocked_path: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub tool_use_id: Option<String>,
    /// Set on a request of a subagent.
    #[serde(default, deserialize_with = "loose")]
    pub agent_id: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub description: Option<String>,
    #[serde(default, deserialize_with = "server")]
    pub mcp_server: Option<McpServer>,
    /// Of a `hook_callback`: which of our hooks.
    #[serde(default, deserialize_with = "loose")]
    pub callback_id: Option<String>,
}

#[derive(Deserialize)]
pub(in super::super) struct Suggestion {
    #[serde(rename = "type", default, deserialize_with = "loose")]
    pub kind: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub behavior: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub rules: Option<Vec<SuggestedRule>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in super::super) struct SuggestedRule {
    #[serde(default, deserialize_with = "loose")]
    pub tool_name: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub rule_content: Option<String>,
}

// A malformed server field must not look like an omitted one.
fn server<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<McpServer>, D::Error> {
    Ok(Some(loose(from)?.unwrap_or_default()))
}

fn other_source<'de, D: serde::Deserializer<'de>>(from: D) -> Result<bool, D::Error> {
    Ok(loose::<_, String>(from)?.as_deref() != Some("dynamic"))
}

#[derive(Default, Deserialize)]
pub(in super::super) struct McpServer {
    #[serde(default, deserialize_with = "loose")]
    pub name: Option<String>,
    #[serde(default, rename = "source", deserialize_with = "other_source")]
    pub other_source: bool,
}

/// A `can_use_tool` under the id the tool gave it.
pub(in super::super) struct ToolRequest<'a> {
    pub request_id: &'a str,
    pub request: &'a CanUseTool,
}

/// Of a hook's `input`, only what changed is read.
#[derive(Default, Deserialize)]
pub(in super::super) struct HookInput {
    #[serde(default, deserialize_with = "loose")]
    pub source: Option<String>,
}

/// A `hook_callback` under the id the tool gave it.
pub(in super::super) struct HookCallback<'a> {
    pub request_id: &'a str,
    pub source: Option<&'a str>,
}
