//! Durable task metadata. Screens send revisions and references, never evidence verdicts.
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum AttentionKind {
    Request,
    Estimated,
    Result,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AttentionItem {
    /// The task that owns the request. A parent can display a reference to it.
    pub id: String,
    pub parent_id: Option<String>,
    pub mark: String,
    pub kind: AttentionKind,
    pub at_ms: i64,
    pub seq: Option<u64>,
    pub request: Option<u64>,
    pub requester: Option<String>,
    pub until_ms: Option<i64>,
    pub unread: bool,
    pub news_id: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, TS)]
pub struct AgentsList {
    /// Same transaction as the task page. Missing on older daemons.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub inbox: Option<Vec<AttentionItem>>,
    pub rev: String,
    pub items: Vec<crate::AgentTask>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "nextAfterId"
    )]
    #[ts(optional)]
    pub next_after_id: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TaskInbox {
    pub rev: String,
    pub items: Vec<AttentionItem>,
    pub next_after_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MarkRead {
    pub id: String,
    pub mark: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SnoozeTask {
    pub id: String,
    pub mark: String,
    /// None brings a previously deferred task back now.
    pub until_ms: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum PlanProgress {
    Pending,
    InProgress,
    Completed,
    Failed,
    Skipped,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlanStep {
    pub text: String,
    pub status: PlanProgress,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum PlanSource {
    User,
    Tool,
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TaskPlan {
    pub position: Option<u64>,
    pub generation: Option<u32>,
    pub id: String,
    pub source: PlanSource,
    pub version: u32,
    pub at_ms: i64,
    pub steps: Vec<PlanStep>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum CriterionSource {
    Manual { checked: bool },
    Check { definition: String },
    Review { reviewed: bool },
    Result { task: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompletionCriterion {
    pub label: String,
    pub source: CriterionSource,
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskCriteria {
    pub id: String,
    pub version: u32,
    pub items: Vec<CompletionCriterion>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ContextKind {
    Answer,
    File,
    Diff,
    Log,
    Note,
    Run,
    Definition,
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContextSource {
    pub kind: ContextKind,
    /// A relative path or an existing record id. Never an executable command.
    pub target: String,
    /// Inclusive one-based range in the selected source revision.
    pub start: u32,
    pub end: u32,
    pub revision: String,
    pub excerpt: String,
}

impl ContextSource {
    pub fn valid(&self) -> bool {
        self.start > 0
            && self.end >= self.start
            && self.end - self.start < 10_000
            && !self.target.trim().is_empty()
            && self.target.len() <= 4096
            && !self.target.chars().any(char::is_control)
            && !self.revision.trim().is_empty()
            && self.revision.len() <= 256
            && !self.excerpt.is_empty()
            && self.excerpt.len() <= 64 * 1024
    }
}

/// Recipes select things to inspect again. They do not carry tool settings or permission grants.
#[derive(Clone, Debug, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskRecipe {
    pub instruction: String,
    pub profile: Option<String>,
    pub criteria: Vec<CompletionCriterion>,
    pub workflow_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContextBundle {
    pub id: String,
    pub project_id: Option<String>,
    pub version: u32,
    pub name: String,
    pub sources: Vec<ContextSource>,
    pub recipe: Option<TaskRecipe>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_result_key_is_bound_to_its_task_and_cannot_confer_approval() {
        let request = r#"{"id":"a","mark":"answer:14","approve":true}"#;
        assert!(serde_json::from_str::<MarkRead>(request).is_err());
        assert!(serde_json::from_str::<MarkRead>(r#"{"id":"a"}"#).is_err());
        let scope = r#"{"id":"a","mark":"answer:14","untilMs":3500}"#;
        let snooze: SnoozeTask = serde_json::from_str(scope).expect("mark and date");
        assert_eq!(snooze.until_ms, Some(3500));
    }

    #[test]
    fn check_conditions_do_not_take_an_execution_or_a_verdict_from_the_client() {
        let condition = r#"{"kind":"check","definition":"api","passed":true}"#;
        assert!(serde_json::from_str::<CriterionSource>(condition).is_err());
        let condition = r#"{"kind":"check","definition":"api","command":"run"}"#;
        assert!(serde_json::from_str::<CriterionSource>(condition).is_err());
        let condition = r#"{"kind":"check","definition":"api"}"#;
        assert!(serde_json::from_str::<CriterionSource>(condition).is_ok());
    }

    #[test]
    fn source_ranges_are_positive_and_bounded_and_use_the_selected_revision() {
        let mut source = ContextSource {
            kind: ContextKind::File,
            target: "src/main.rs".into(),
            start: 0,
            end: 2,
            revision: "v1".into(),
            excerpt: "main".into(),
        };
        assert!(!source.valid());
        source.start = 1;
        assert!(source.valid());
        source.end = 0;
        assert!(!source.valid());
        source.end = 2;
        source.revision.clear();
        assert!(!source.valid());
    }
}
