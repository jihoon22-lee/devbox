use devbox_documents::{EntryKind, ReadOnlyReason};
use devbox_protocol::domain_error;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Whose folder to open. Never a path: the screen does not choose what is read.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum FolderTarget {
    Task(String),
    Session(String),
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FolderView {
    pub id: String,
    pub path: String,
    pub git: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FolderCursor {
    pub after: String,
    pub rev: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FolderTreeQuery {
    pub view: String,
    pub dir: String,
    pub show_hidden: bool,
    pub cursor: Option<FolderCursor>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FolderEntry {
    pub name: String,
    pub kind: EntryKind,
}
#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FolderTree {
    pub entries: Vec<FolderEntry>,
    pub next_cursor: Option<FolderCursor>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FolderFileQuery {
    pub view: String,
    pub path: String,
}
#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FolderFile {
    pub text: Option<String>,
    pub size: u64,
    pub unreadable: Option<ReadOnlyReason>,
}

/// Files and folders below the view whose names match.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FolderFind {
    pub view: String,
    pub query: String,
    /// 1 to 200.
    pub limit: u32,
}
#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FolderHit {
    pub path: String,
    pub kind: EntryKind,
}
#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FolderHits {
    pub items: Vec<FolderHit>,
    /// The folder holds more files than are searched.
    pub truncated: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FolderViewRef {
    pub view: String,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum FolderChangeStatus {
    Added,
    Modified,
    Deleted,
    Conflicted,
    Untracked,
}
#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FolderChange {
    pub path: String,
    pub status: FolderChangeStatus,
    /// A configured filter applies, which did not run.
    pub filtered: bool,
    /// Another Git repository inside the folder.
    pub repository: bool,
    /// A symbolic link or a submodule on disk now: neither has a content to read.
    pub link: bool,
    pub submodule: bool,
}
#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FolderChanges {
    pub items: Vec<FolderChange>,
    pub truncated: bool,
}
#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FolderPatch {
    pub patch: String,
    pub truncated: bool,
    /// The partial clone has not downloaded what the patch needs.
    pub missing: bool,
}

domain_error! { pub enum FoldersError {
    SourceNotFound = "folders.source_not_found",
    Gone { path: String } = "folders.gone",
    Private { path: String } = "folders.private",
    NotFound = "folders.not_found",
    EntryNotFound = "folders.entry_not_found",
    StateChanged = "folders.state_changed",
    LimitExceeded = "folders.limit_exceeded",
    InvalidInput = "folders.invalid_input",
    NoPermission = "folders.no_permission",
    NotRepo = "folders.not_repo",
    GitUnsupported = "folders.git_unsupported",
    GitFailed = "folders.git_failed",
    DiffTooLarge = "folders.diff_too_large",
    DiffNotText = "folders.diff_not_text",
} }
