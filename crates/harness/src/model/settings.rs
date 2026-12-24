//! The model, effort and permission of a conversation: chosen, reported and offered.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SettingKey {
    Model,
    Effort,
    Permission,
}

/// `None` leaves it to the tool's own settings.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
pub struct ChosenSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub effort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub permission: Option<String>,
}

/// What the tool says it is using. `None` means it has not said.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
pub struct ReportedSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub effort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub permission: Option<ReportedPermission>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
pub struct ReportedPermission {
    /// Set only when it is the same as one of our choices.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub value: Option<String>,
    /// In the tool's words.
    pub detail: String,
}

impl ReportedSettings {
    /// Whether this says that `key` now has the value asked for. `None` asked for the tool's own
    /// setting, so any value told for `key` is the answer.
    pub fn settles(&self, key: SettingKey, asked: Option<&str>) -> bool {
        let answers = |told: Option<&str>| match asked {
            Some(asked) => told == Some(asked),
            None => told.is_some(),
        };
        match key {
            SettingKey::Model => answers(self.model.as_deref()),
            SettingKey::Effort => answers(self.effort.as_deref()),
            // A permission of the tool's own need not be one of our choices.
            SettingKey::Permission => match (&self.permission, asked) {
                (Some(_), None) => true,
                (told, _) => answers(told.as_ref().and_then(|told| told.value.as_deref())),
            },
        }
    }
}

/// Offered narrowest first: each one allows more than the one before.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
pub struct PermissionChoice {
    pub value: String,
    pub label: String,
    pub note: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
pub struct ChatModel {
    pub value: String,
    pub label: String,
    pub efforts: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub default_effort: Option<String>,
    pub is_default: bool,
}

/// How a changed setting reaches the tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Applies {
    /// Carried by the next instruction.
    WithInstruction,
    /// Changed on its own and confirmed.
    ByItself,
    /// Only by opening the tool again.
    Reopen,
}
