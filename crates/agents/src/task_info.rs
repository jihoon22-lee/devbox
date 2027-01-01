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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ContextSide {
    Old,
    New,
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContextSource {
    pub kind: ContextKind,
    /// A relative path, an existing record id or a log title. Never an executable command.
    pub target: String,
    /// Inclusive one-based range in the selected source revision.
    pub start: u32,
    pub end: u32,
    pub revision: String,
    pub excerpt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub project_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub task: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub view: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub root: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub side: Option<ContextSide>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub prefix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub position: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub turn: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub start_column: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub end_column: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub masked: Option<u32>,
}

pub(crate) fn reference(text: &str, limit: usize) -> bool {
    !text.trim().is_empty() && text.len() <= limit && !text.chars().any(char::is_control)
}

fn relative(path: &str) -> bool {
    !path.contains('\\')
        && path.as_bytes().get(1) != Some(&b':')
        && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

impl ContextSource {
    pub fn valid(&self) -> bool {
        self.valid_shape() && self.matches_revision()
    }

    /// Same UTF-8 bytes as the app's hashOf. A stored digest never proves masked content.
    pub(crate) fn matches_revision(&self) -> bool {
        use sha2::{Digest, Sha256};
        self.revision == "unknown"
            || self.masked.unwrap_or(0) == 0
                && self.revision == format!("{:x}", Sha256::digest(self.excerpt.as_bytes()))
    }

    pub(crate) fn valid_shape(&self) -> bool {
        let columns = match (self.start_column, self.end_column) {
            (None, None) => true,
            // Note columns are zero-based. The end column is excluded.
            (Some(start), Some(end)) => self.start != self.end || start < end,
            _ => false,
        };
        self.start > 0
            && self.end >= self.start
            && self.end - self.start < 10_000
            && columns
            && self
                .position
                .is_none_or(|p| (1..=9_007_199_254_740_991).contains(&p))
            && reference(&self.target, 4096)
            && (!matches!(
                self.kind,
                ContextKind::File | ContextKind::Diff | ContextKind::Note
            ) || relative(&self.target))
            && (self.revision == "unknown"
                || self.revision.len() == 64
                    && self
                        .revision
                        .bytes()
                        .all(|b| matches!(b,b'0'..=b'9' | b'a'..=b'f')))
            && self.project_id.as_ref().is_none_or(|p| reference(p, 256))
            && self.task.as_ref().is_none_or(|t| reference(t, 256))
            && self.turn.as_ref().is_none_or(|turn| reference(turn, 256))
            && self.view.as_ref().is_none_or(|view| reference(view, 4096))
            && self.root.as_ref().is_none_or(|root| reference(root, 4096))
            && self
                .prefix
                .as_ref()
                .is_none_or(|p| reference(p, 4096) && relative(p))
            && !self.excerpt.trim().is_empty()
            && !self.excerpt.contains('\0')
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
    fn bundles_retain_the_selected_vault_and_zero_based_columns() {
        let selected = serde_json::json!({
            "kind":"note","target":"today.md","start":1,"end":1,"revision":"unknown",
            "excerpt":"draft","projectId":"docs","root":"/vault","startColumn":0,"endColumn":5,"masked":2
        });
        let source: ContextSource = serde_json::from_value(selected.clone()).expect("selection");
        assert!(source.valid());
        assert_eq!(serde_json::to_value(&source).expect("source"), selected);
        for invalid in [
            serde_json::json!({"startColumn":5,"endColumn":0}),
            serde_json::json!({"root":"\u{0}"}),
            serde_json::json!({"target":"../today.md"}),
            serde_json::json!({"revision":"not a fingerprint"}),
            serde_json::json!({"projectId":""}),
        ] {
            let mut input = selected.clone();
            input
                .as_object_mut()
                .expect("object")
                .extend(invalid.as_object().expect("patch").clone());
            let source: ContextSource = serde_json::from_value(input).expect("selection");
            assert!(!source.valid());
        }
    }

    #[test]
    fn bundles_reject_extra_grants_and_paths_outside_the_selection() {
        use sha2::{Digest, Sha256};
        let revision = format!("{:x}", Sha256::digest(b"picked"));
        let raw = serde_json::json!({
            "kind":"diff","target":"src/file","start":3,"end":5,"revision":revision,
            "excerpt":"picked","side":"old","task":"a","view":"view","prefix":"src",
            "position":5,"turn":"prior"
        });
        let mut read: ContextSource = serde_json::from_value(raw.clone()).expect("provenance");
        assert!(read.valid());
        assert_eq!(serde_json::to_value(&read).expect("write"), raw);
        read.excerpt = "원본".into();
        assert!(!read.valid());
        read.revision = format!("{:x}", Sha256::digest("원본".as_bytes()));
        assert!(read.valid());
        read.masked = Some(1);
        assert!(!read.valid());
        let mut hidden = raw;
        hidden["trust"] = serde_json::json!(true);
        assert!(serde_json::from_value::<ContextSource>(hidden).is_err());
        for key in [
            "settings",
            "prompt",
            "approval",
            "permissions",
            "command",
            "tools",
            "delegate",
            "secret",
        ] {
            let mut recipe = serde_json::json!({"instruction":"test","criteria":[]});
            recipe[key] = serde_json::json!(true);
            assert!(
                serde_json::from_value::<TaskRecipe>(recipe).is_err(),
                "{key}"
            );
        }
    }

    #[test]
    fn source_ranges_are_positive_and_bounded_and_use_the_selected_revision() {
        let mut source: ContextSource = serde_json::from_value(serde_json::json!({
            "kind":"file","target":"src/main.rs","start":0,"end":2,"revision":"unknown","excerpt":"main"
        })).expect("legacy source");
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
