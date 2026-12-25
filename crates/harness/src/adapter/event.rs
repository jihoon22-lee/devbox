//! What an adapter tells of its tool.

use crate::model::*;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemUpdate {
    /// One within a conversation.
    pub key: String,
    /// `None` only for work that belongs to no turn, such as that of a subagent: it does not
    /// count as the answer to an instruction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<String>,
    pub open: bool,
    pub body: ChatItemBody,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum TurnBy {
    User,
    Tool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum TurnEnd {
    Completed,
    Interrupted,
    Failed {
        reason: FailReason,
        message: String,
    },
    /// Closed after going silent without an end sign.
    Quiet,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FailReason {
    ContextFull,
    UsageLimit,
    SignIn,
    Network,
    Server,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum OpenFailure {
    SignIn,
    Gone,
    /// The tool does not say that it can open a conversation again.
    NotReopened,
    InUse,
    OtherConversation,
    OtherSettings,
    FolderFiles {
        files: Vec<PathBuf>,
    },
    TooOld {
        version: String,
    },
    Tool {
        message: String,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
pub struct TokenCount {
    /// All input, including what was read from and written to a cache.
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChatCommand {
    pub name: String,
    pub description: String,
}
