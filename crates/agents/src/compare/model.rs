use devbox_git::ChangeStatus;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompareTasks {
    pub ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    pub items: Vec<TaskComparison>,
    pub overlaps: Vec<ChangeOverlap>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TaskComparison {
    pub id: String,
    pub archived: bool,
    /// Opaque equivalence keys. Neither contains an absolute path.
    pub repository: Option<String>,
    pub worktree: Option<String>,
    /// The effective common ancestor, not the tip of the base branch.
    pub base_oid: Option<String>,
    pub head_oid: Option<String>,
    pub expect: Option<String>,
    pub dirty: Option<bool>,
    pub files: Vec<ComparedFile>,
    pub reason: Option<CompareReason>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ComparedFile {
    /// Both names of a move must stay inside the task's part of a monorepo.
    pub in_workdir: bool,
    pub path: String,
    pub old_path: Option<String>,
    pub status: ChangeStatus,
    /// Current file digest, or the blob object ID from an immutable review.
    pub revision: Option<String>,
    pub staged: bool,
    pub unstaged: bool,
    pub untracked: bool,
    pub conflicted: bool,
    pub additions: Option<u32>,
    pub deletions: Option<u32>,
    pub ranges: Vec<ChangeRange>,
    pub reason: Option<CompareReason>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum CompareReason {
    Unavailable,
    Changed,
    TooLarge,
    Unsupported,
    Binary,
    MissingBase,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Contribution {
    Ai,
    Unknown,
}

/// Both coordinates are one-based. A zero-length side points to the gap before that line.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChangeRange {
    pub old_start: u32,
    pub old_count: u32,
    pub new_start: u32,
    pub new_count: u32,
    pub contribution: Contribution,
    pub turn: Option<String>,
    pub generation: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChangeOverlap {
    pub left: String,
    pub right: String,
    pub same_repository: Option<bool>,
    pub shared_worktree: Option<bool>,
    pub same_base: Option<bool>,
    pub paths: Vec<String>,
    pub overlapping_paths: Vec<String>,
    /// Unmerged entries observed by Git in at least one checkout at a shared path.
    pub conflicted_paths: Vec<String>,
}

/// Daemon-internal only. This deliberately implements no serialization or logging traits.
pub struct ComparisonFile {
    pub root: PathBuf,
    pub workdir: PathBuf,
    pub project_id: String,
    pub current: Option<String>,
    pub before: Option<String>,
    pub base_identity: String,
    pub path: String,
    pub from_path: Option<String>,
}
