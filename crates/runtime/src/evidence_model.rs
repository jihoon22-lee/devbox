//! A command's exit and the code it tested are independent pieces of evidence.
use crate::Run;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Opaque identities. No raw file contents, command lines or absolute paths leave the daemon.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CodeSnapshot {
    /// The physical checkout, also used by the Git comparison. The scoped worktree
    /// identity below still binds the project and command directory separately.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub checkout: Option<String>,
    pub worktree: String,
    pub head: String,
    pub index: String,
    pub changes: String,
    pub definition: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum EvidenceValidity {
    Current,
    ChangedDuring,
    ChangedAfter,
    Unknown,
}

pub fn validity(
    before: Option<&CodeSnapshot>,
    after: Option<&CodeSnapshot>,
    now: Option<&CodeSnapshot>,
) -> EvidenceValidity {
    match (before, after, now) {
        (Some(a), Some(b), _) if a != b => EvidenceValidity::ChangedDuring,
        (Some(_), Some(b), Some(c)) if b != c => EvidenceValidity::ChangedAfter,
        (Some(_), Some(_), Some(_)) => EvidenceValidity::Current,
        _ => EvidenceValidity::Unknown,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct VerificationEvidence {
    pub run: Run,
    pub before: Option<CodeSnapshot>,
    pub after: Option<CodeSnapshot>,
    pub current: Option<CodeSnapshot>,
    pub validity: EvidenceValidity,
    pub previous: Option<String>,
    pub rechecks: Vec<String>,
    pub unresolved: Vec<FailedCheck>,
    pub history_limited: bool,
    pub recheck: Option<RecheckRun>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum RunOrigin {
    Direct,
    Schedule,
    Launch,
    Agent,
    Workflow,
    Recheck,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RunDependency {
    pub definition: String,
    pub run_id: String,
    pub attempt_id: Option<String>,
    pub reused: bool,
    pub changed_definition: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RunLineage {
    pub started_ms: u64,
    pub blocked: Vec<BlockedStart>,
    pub run_id: String,
    pub origin: RunOrigin,
    pub previous: Option<String>,
    pub dependencies: Vec<RunDependency>,
    pub blocked_by: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecheckRun {
    pub run_id: String,
    pub snapshot: Option<String>,
    pub expect: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FailedCheck {
    pub run_id: String,
    pub definition: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BlockedStart {
    pub requested: String,
    pub origin: RunOrigin,
    pub blocked_by: String,
    pub attempt_id: Option<String>,
    pub at_ms: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> CodeSnapshot {
        CodeSnapshot {
            checkout: Some("physical".into()),
            worktree: "project:a".into(),
            head: "abc".into(),
            index: "stage".into(),
            changes: "files".into(),
            definition: "check".into(),
        }
    }

    #[test]
    fn the_same_head_is_not_proof_of_the_same_input() {
        let original = sample();
        let absent = None;
        assert_eq!(
            validity(Some(&original), None, Some(&original)),
            EvidenceValidity::Unknown
        );
        assert_eq!(
            validity(Some(&original), Some(&original), absent),
            EvidenceValidity::Unknown
        );
        assert_eq!(
            validity(Some(&original), Some(&original), Some(&original)),
            EvidenceValidity::Current
        );
        for edit in [
            CodeSnapshot {
                checkout: Some("another".into()),
                ..sample()
            },
            CodeSnapshot {
                index: "staged".into(),
                ..sample()
            },
            CodeSnapshot {
                changes: "dirty".into(),
                ..sample()
            },
            CodeSnapshot {
                definition: "other".into(),
                ..sample()
            },
            CodeSnapshot {
                worktree: "moved".into(),
                ..sample()
            },
            CodeSnapshot {
                head: "abc2".into(),
                ..sample()
            },
        ] {
            assert_eq!(
                validity(Some(&original), Some(&edit), Some(&original)),
                EvidenceValidity::ChangedDuring
            );
            assert_eq!(
                validity(Some(&original), Some(&original), Some(&edit)),
                EvidenceValidity::ChangedAfter
            );
        }
    }
}
