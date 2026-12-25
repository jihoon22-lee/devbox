//! The answer to `initialize`, and the commands it and `commands_changed` list.

use super::{each, loose};
use serde::{Deserialize, Serialize};

/// The answer to `initialize`.
#[derive(Default, Deserialize)]
pub(in super::super) struct Initialized {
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
    /// "idle", "running" or "requires_action".
    #[serde(default, deserialize_with = "loose")]
    pub session_state: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in super::super) struct Account {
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
pub(in super::super) struct Model {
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
pub(in super::super) struct Command {
    #[serde(default, deserialize_with = "loose")]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub description: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub menu_description: Option<String>,
}

#[derive(Deserialize)]
pub(in super::super) struct WorkInFlight {
    #[serde(default, deserialize_with = "loose")]
    pub background_tasks: Option<u64>,
    #[serde(default, deserialize_with = "each")]
    pub session_cron_list: Option<Vec<Cron>>,
}

#[derive(Deserialize)]
pub(in super::super) struct Cron {
    #[serde(default, deserialize_with = "loose")]
    pub id: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub schedule: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub prompt: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub recurring: Option<bool>,
}

/// `system` `commands_changed`.
#[derive(Deserialize)]
pub(in super::super) struct CommandsChanged {
    #[serde(default, deserialize_with = "each")]
    pub commands: Option<Vec<Command>>,
}
