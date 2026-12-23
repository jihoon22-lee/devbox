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

domain_error! { pub enum FoldersError {
    SourceNotFound = "folders.source_not_found",
    Gone { path: String } = "folders.gone",
    Private { path: String } = "folders.private",
    NotFound = "folders.not_found",
    EntryNotFound = "folders.entry_not_found",
    StateChanged = "folders.state_changed",
    LimitExceeded = "folders.limit_exceeded",
    InvalidInput = "folders.invalid_input",
} }
