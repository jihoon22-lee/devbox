//! What an adapter tells of its tool.

use super::{ChatFeatures, ChatWork};
use crate::model::*;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use ts_rs::TS;

/// The actor applies these in order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    content = "value",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Event {
    Opened {
        conversation: String,
        /// The version the tool said it is.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version: Option<String>,
        /// A conversation that never got an instruction was made anew.
        replaced: bool,
    },
    /// No instruction was sent. The actor ends the tool.
    OpenFailed(OpenFailure),
    /// The tool has not let go of the conversation yet and is asked again. At most once, before
    /// `Opened` or `OpenFailed`.
    OpenWaits,
    /// A `None` field was not said: the earlier value stays.
    Reported(ReportedSettings),
    /// The waiting `Set` of `key` ends without the value. Only while one waits.
    SettingRefused {
        key: SettingKey,
        message: String,
    },
    TurnStarted {
        turn: String,
        by: TurnBy,
        /// Ends without a notification.
        quiet: bool,
    },
    TurnEnded {
        turn: String,
        end: TurnEnd,
    },
    /// The tool queued it. Not in the conversation yet, and it can be taken back.
    Waiting {
        instruction: String,
    },
    /// Several unrelated queue entries might be this steer. Only the user
    /// can decide whether to send it again.
    Unconfirmed {
        instruction: String,
    },
    /// In the conversation, by the tool's own sign.
    Accepted {
        instruction: String,
    },
    /// The tool turned it down; it did not run.
    Refused {
        instruction: String,
        message: String,
    },
    /// Did not arrive or was given back; it will not run.
    Returned {
        instruction: String,
    },
    /// Done without a turn. It also follows the `Accepted` of one of which it is not known whether
    /// it arrived, when no turn is open to end it.
    Finished {
        instruction: String,
    },
    /// A new item, or all of the one with the same key.
    Item(ItemUpdate),
    /// Added to the text of an answer, thinking or plan, or the output of a command or tool.
    Append {
        key: String,
        text: String,
    },
    /// Closes an open item without sending its text again. An unknown key is ignored.
    Closed {
        key: String,
        status: ItemStatus,
    },
    RequestClosed {
        request: String,
    },
    /// The response did not arrive; the request opens again.
    AnswerFailed {
        request: String,
    },
    CardStopFailed {
        turn: String,
        request: String,
    },
    InterruptFailed {
        turn: String,
    },
    /// No turn was started.
    CompactFailed {
        message: String,
    },
    /// A user answer changed this setting. `None` means the tool's default. Only `Reported`
    /// can settle a pending `Set` or tell what the tool changed by itself.
    Chose {
        key: SettingKey,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
    },
    Context {
        /// `None`: not known until the next answer, as right after a compaction; the earlier
        /// number is dropped.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        used: Option<u64>,
        /// `None`: not said, the earlier one stays.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        size: Option<u64>,
    },
    /// The total of this conversation.
    Tokens(TokenCount),
    Commands(Vec<ChatCommand>),
    /// All background work the tool told of. `None` when it was asked and cannot be known.
    Work(Option<Vec<ChatWork>>),
    /// What the tool said it can do. It replaces all that was known. Told when known, also before
    /// `Opened`, and again in full when it changes.
    Features(ChatFeatures),
    /// Every model that can be chosen; it replaces the earlier list. Told as `Features` is.
    Models(Vec<ChatModel>),
}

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
