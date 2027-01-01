//! A grant is separate from the recipe, and can only authorize one sealed
//! run or a single fixed follow-up to an already open chat.
use crate::{StepState, WorkflowError, WorkflowRun};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub const DAY_MS: i64 = 86_400_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all_fields = "camelCase",
    rename_all = "camelCase",
    deny_unknown_fields
)]
pub enum AutomationTrigger {
    AtTime {},
    Check { run_id: String, success: bool },
    Delegation { child: String },
    Prerequisite { task: String },
    UsageReset {},
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all_fields = "camelCase",
    rename_all = "camelCase",
    deny_unknown_fields
)]
pub enum AutomationScope {
    Workflow {
        run: String,
        change: u32,
        steps: Vec<String>,
    },
    Task {
        task: String,
        instruction: String,
        trigger: AutomationTrigger,
    },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AutomationRequest {
    pub id: String,
    pub scope: AutomationScope,
    pub expires_ms: i64,
    pub not_before_ms: Option<i64>,
    pub max_calls: u32,
    pub allow_transfer: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AutomationObservation {
    /// Source identity. The initial cursor is compared separately.
    pub key: String,
    pub point: i64,
    pub detail: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AutomationPreview {
    pub request: AutomationRequest,
    pub run: WorkflowRun,
    pub observation: AutomationObservation,
    pub expect: String,
    pub now_ms: i64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AutomationApproval {
    pub request: AutomationRequest,
    pub expect: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RevokeAutomation {
    pub id: String,
    pub expect: u32,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum AutomationPhase {
    Armed,
    Held,
    Consumed,
    Expired,
    Revoked,
    Unconfirmed,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum AutomationReason {
    TargetChanged,
    NotReady,
    Unknown,
    Paused,
    Stopped,
    Restarted,
    Missed,
    Expired,
    Duplicate,
    Limit,
    Locked,
    User,
    Condition,
    Unconfirmed,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AutomationDelivery {
    pub step: String,
    pub request_id: String,
    pub cause: String,
    pub at_ms: i64,
    pub model_call: bool,
    pub state: StepState,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AutomationGrant {
    pub id: String,
    pub run_id: String,
    pub version: u32,
    pub request: AutomationRequest,
    pub observation: AutomationObservation,
    pub expect: String,
    pub daemon_id: String,
    pub accepted_ms: i64,
    pub updated_ms: i64,
    pub used: u32,
    pub phase: AutomationPhase,
    pub reason: Option<AutomationReason>,
    pub deliveries: Vec<AutomationDelivery>,
}

impl AutomationGrant {
    /// A future delivery already needs its chat. The not-before time and
    /// reset boundary apply separately to the actual claim.
    pub fn active_in(&self, daemon: &str, now: i64) -> Result<(), AutomationReason> {
        if self.phase != AutomationPhase::Armed || self.daemon_id != daemon {
            return Err(AutomationReason::Restarted);
        }
        if now < self.updated_ms || now < self.accepted_ms {
            return Err(AutomationReason::Missed);
        }
        if now >= self.request.expires_ms {
            return Err(AutomationReason::Expired);
        }
        Ok(())
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AutomationQuery {
    pub run_id: Option<String>,
    pub task: Option<String>,
    pub before: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AutomationList {
    pub items: Vec<AutomationGrant>,
    pub next: Option<String>,
    pub rev: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AutomationStatusQuery {}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AutomationStatus {
    pub active: u32,
    pub executing: u32,
    pub uncertain: u32,
    pub rev: String,
}

#[cfg(test)]
mod tests;
mod validation;
