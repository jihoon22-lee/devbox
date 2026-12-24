//! The types of a conversation: what the app is sent and what is stored.

use devbox_harness::{
    adapter::{ChatContent, Conversation, Open, OpenFailure, TokenCount, TurnBy},
    model::{ChatItemBody, ChosenSettings, ReportedSettings},
};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// What a task list shows of a conversation. It carries no text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChatSummary {
    pub generation: u32,
    pub process: ChatProcess,
    /// Instructions that wait to be sent.
    pub waiting: u32,
    /// Whether the delivery of an instruction is not confirmed.
    pub unknown: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ChatProcess {
    #[default]
    Off,
    Starting,
    On,
    /// A host this version cannot talk to.
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetTimeline {
    pub id: String,
    /// The page of rows before this position. Without it and `after_change`, the last page.
    #[serde(default)]
    #[ts(optional)]
    pub before: Option<u64>,
    /// The rows written after this change.
    #[serde(default)]
    #[ts(optional)]
    pub after_change: Option<u64>,
    #[serde(default)]
    #[ts(optional)]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChatTimeline {
    /// In the order on the screen.
    pub items: Vec<TimelineItem>,
    /// After `after_change` or without `before`: everything up to this change is in the answer;
    /// read on from it. With `before`, the conversation's number at that moment, which says
    /// nothing about rows read earlier and must not be adopted.
    pub change: u64,
    /// After `after_change`, that more rows were written; otherwise, that there are older rows.
    pub more: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TimelineItem {
    /// The order on the screen. It never changes.
    pub position: u64,
    pub at_ms: i64,
    pub turn: Option<String>,
    pub open: bool,
    pub body: ChatItemBody,
    /// The number of the last piece of text in the body.
    pub part: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TimelineChanged {
    pub id: String,
    pub change: u64,
    /// Grows when the state around the items changed.
    pub head: u64,
    /// Only the new pieces of text.
    pub live: Vec<LiveText>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LiveText {
    pub position: u64,
    pub part: u32,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum InstructionState {
    Queued,
    Sending,
    Accepted,
    Refused,
    Unknown,
    Withdrawn,
}

/// The stored body of a conversation.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ChatRecord {
    pub tool: String,
    pub process: ChatProcess,
    pub conversation: Option<Conversation>,
    pub turn: Option<OpenTurn>,
    /// The last write stored as to be sent.
    pub sent_write: u64,
    /// The last write whose outcome, arrived or not, is applied too.
    pub written: u64,
    pub head: u64,
    /// The chosen values, passed on at the next opening.
    pub chosen: ChosenSettings,
    /// The values this generation was opened with; they do not change during it.
    pub opening: ChosenSettings,
    pub reported: ReportedSettings,
    pub tokens: Option<TokenCount>,
    pub version: Option<String>,
    pub failure: Option<ChatFailure>,
    /// Preparation commands that have not finished successfully yet.
    pub prepare: Vec<String>,
    /// The real path this generation opened.
    pub folder: String,
    /// This generation's new UUID (`Open.fresh`).
    pub fresh: String,
    /// The tool's pid and the start time of `/proc/<pid>/stat`.
    pub tool_process: Option<(i32, u64)>,
    /// The host has said this generation's tool is running. Kept apart from `tool_process`,
    /// which is `None` too when the start time could not be read.
    pub started: bool,
    /// An accepted instruction whose turn is not open yet. It counts as being sent.
    pub awaiting_turn: Option<String>,
    /// What this generation is opened with, corrected by `Tool::recall`. The tool's arguments,
    /// variables and `Tool::open` all use this one.
    pub open: Option<Open>,
}

/// Why a conversation cannot go on as it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ChatFailure {
    Start {
        text: String,
    },
    Prepare {
        code: i32,
    },
    Open {
        why: OpenFailure,
    },
    /// The tool ended while it was working.
    Lost,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenTurn {
    #[serde(default)]
    pub id: String,
    #[serde(default = "by_user")]
    pub by: TurnBy,
    #[serde(default)]
    pub quiet: bool,
    #[serde(default)]
    pub started_ms: i64,
}

fn by_user() -> TurnBy {
    TurnBy::User
}

/// The stored body of an item. Without its `item` it cannot be read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredItem {
    #[serde(default)]
    pub at_ms: i64,
    #[serde(default)]
    pub generation: u32,
    #[serde(default)]
    pub turn: Option<String>,
    /// The number of the last piece of text in the body.
    #[serde(default)]
    pub part: u32,
    pub item: ChatItemBody,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredInstruction {
    pub content: ChatContent,
    #[serde(default)]
    pub reason: Option<String>,
    /// When it came to its present state.
    #[serde(default)]
    pub at_ms: i64,
}
