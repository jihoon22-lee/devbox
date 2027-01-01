//! What a conversation can do and which background work the tool reports.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
pub struct ChatFeatures {
    pub steer: bool,
    pub compact: bool,
    /// The tool reads text that starts with "/" as a command.
    pub slash_text: bool,
    /// The tool tells which background work it has.
    pub work: bool,
    /// An instruction can carry images.
    pub images: bool,
    /// Interrupting the turn also ends subagents running in the background.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub stops_subagents: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChatWork {
    pub id: String,
    pub command: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub turn: Option<String>,
    /// Only true for work also seen among the tool's processes.
    #[serde(default)]
    pub process: bool,
    /// True only for work known to be a background subagent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub subagent: bool,
    /// ACP child sessions only. They may be cancelled when advertised, never closed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub can_cancel: Option<bool>,
}
