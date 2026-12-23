//! What every tool adapter promises.
//!
//! An adapter is a pure state machine: an input goes in, events and writes come out. It does no
//! input or output, has no clock and no log, so a recorded trace is a test of it.
//!
//! `Command::Set` is given one at a time. It ends only with a `Reported` that
//! `ReportedSettings::settles` it or with a `SettingRefused` of its key, and an adapter says
//! `SettingRefused` only while a `Set` waits.

pub mod codex;
pub mod synthetic;
#[cfg(test)]
pub(crate) mod tests;
mod writes;

pub use crate::wire::Stream;
pub use writes::*;

use crate::model::*;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Family {
    Codex,
    Synthetic,
}

pub fn tool(family: Family) -> &'static dyn Tool {
    match family {
        Family::Codex => &codex::Codex,
        Family::Synthetic => &synthetic::Synthetic,
    }
}

/// Whether `version` is below `needed`, by three numbers. `None` when either cannot be read.
pub fn older(version: &str, needed: &str) -> Option<bool> {
    fn numbers(version: &str) -> Option<[u64; 3]> {
        let mut parts = version.split(['-', '+']).next()?.split('.');
        let mut next = || parts.next()?.parse().ok();
        let numbers = [next()?, next()?, next()?];
        parts.next().is_none().then_some(numbers)
    }
    Some(numbers(version)? < numbers(needed)?)
}

/// What is known about a tool before it runs.
pub trait Tool: Sync {
    /// What is known before the tool is asked. What only an open tool can tell is false here and
    /// `Unknown` in [`Tool::support`], and comes with `Event::Features`.
    fn features(&self) -> ChatFeatures;
    /// Appended to the profile's command; the caller quotes them for the shell. Gets the same
    /// value as [`Tool::open`].
    fn arguments(&self, open: &Open) -> Vec<String>;
    fn trust_files(&self, place: &Place<'_>) -> io::Result<TrustFiles>;
    /// Narrowest first. Choices the folder's own settings would override are left out of `Use`.
    fn permissions(&self, trust: FolderSettings) -> Vec<PermissionChoice>;
    fn applies(&self, key: SettingKey, value: Option<&str>) -> Applies;
    /// The lowest version from which an idle tool may be ended and resumed later without loss.
    /// `None` until that was checked, also when [`Tool::support`] says `Resume`.
    fn resume_proven(&self) -> Option<&'static str>;
    fn open(&self, open: Open) -> Box<dyn Adapter>;
    /// `None` when what was saved cannot be read.
    fn load(&self, saved: &Saved) -> Option<Box<dyn Adapter>>;
    /// What was seen to work with this tool: every item once, in the order of `SupportItem`.
    fn support(&self) -> &'static [(SupportItem, Support)];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SupportItem {
    Approval,
    Question,
    Interrupt,
    Steer,
    Resume,
    History,
    Commands,
    Context,
    Compact,
    Work,
    Delegation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Support {
    Yes,
    No,
    /// Not checked.
    Unknown,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
pub struct ChatFeatures {
    pub steer: bool,
    pub compact: bool,
    /// The tool reads text that starts with "/" as a command.
    pub slash_text: bool,
    /// The tool tells which background work it has.
    pub work: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustFiles {
    /// Settings files of the folder the tool may run or take permissions from. Absolute paths.
    pub files: Vec<PathBuf>,
    /// The tool can be opened without them.
    pub without: bool,
}

pub struct Place<'a> {
    pub folder: &'a Path,
    pub home: &'a Path,
    /// The environment the tool will get.
    pub var: &'a dyn Fn(&str) -> Option<OsString>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Open {
    /// Goes in front of keys and request ids when the tool's own numbers start over each time.
    pub generation: u32,
    /// The real path.
    pub folder: PathBuf,
    /// `None` for a new conversation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conversation: Option<Conversation>,
    /// A UUID the daemon made and stored for this generation, for a tool that lets us name a new
    /// conversation.
    pub fresh: String,
    pub settings: ChosenSettings,
    /// What the tool last said, so that it does not go on with another model unnoticed.
    pub reported: ReportedSettings,
    /// The stored total, for a tool that counts from zero in every process.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tokens: Option<TokenCount>,
    pub trust: FolderSettings,
    /// The settings files the user was shown. The tool is not opened if it would read others.
    pub shown: Vec<PathBuf>,
    /// Instructions whose delivery is not confirmed. One found in the tool's history is accepted.
    pub unsettled: Vec<String>,
    /// Devbox's version.
    pub client: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Conversation {
    /// Whatever the adapter chose, at most 1 KiB.
    pub id: String,
    /// An instruction was accepted in it at least once.
    pub used: bool,
}

/// Whether the folder's own settings are used.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum FolderSettings {
    Use,
    /// Also for a saved state that does not say.
    #[default]
    Without,
    /// There are no such files, so nobody was asked.
    NotAsked,
}

pub trait Adapter: Send {
    /// One step. The same input in the same state gives the same answer.
    fn step(&mut self, input: Input<'_>) -> Step;
    /// How long without any input before `Wake` is wanted. Asked after every step and after a
    /// load.
    fn wake(&self) -> Option<Duration>;
    fn save(&self) -> Saved;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Saved {
    pub version: u32,
    /// JSON of the adapter's own shape.
    pub state: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Input<'a> {
    /// The tool is running. The first input.
    Started,
    Line {
        stream: Stream,
        bytes: &'a [u8],
    },
    TooLong {
        stream: Stream,
    },
    /// Lines are missing here.
    Lost,
    Wrote(u64),
    /// Certainly did not reach the tool.
    NotWritten(u64),
    Do(Command),
    /// The tool is about to be ended.
    Close,
    Ended {
        code: Option<i32>,
        signal: Option<i32>,
    },
    /// Nothing came for as long as `wake()` said.
    Wake,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Step {
    pub events: Vec<Event>,
    pub writes: Vec<Write>,
    pub process: Option<ProcessStep>,
}

/// Ids go up from 1 within a generation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Write {
    pub id: u64,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProcessStep {
    CloseInput,
    Terminate,
    StopScope,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Command {
    /// A new turn. `settings` is everything that has to hold for this instruction.
    Instruct {
        id: String,
        content: ChatContent,
        #[serde(default)]
        settings: ChosenSettings,
    },
    Steer {
        id: String,
        turn: String,
        content: ChatContent,
    },
    Answer {
        request: String,
        answer: ChatAnswer,
    },
    Interrupt {
        turn: String,
    },
    /// Only for a value that applies `ByItself`. One at a time: the next is not given before a
    /// `Reported` settles this one or it is refused. `None` asks for the tool's own setting, so
    /// any told value settles it, for a permission also one without `value`.
    Set {
        key: SettingKey,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
    },
    Compact,
    EndWork {
        work: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ChatContent {
    Text { text: String },
    Command { name: String, args: String },
}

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
    /// Done without a turn.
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
    InterruptFailed {
        turn: String,
    },
    /// No turn was started.
    CompactFailed {
        message: String,
    },
    Context {
        used: u64,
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
    InUse,
    OtherConversation,
    OtherSettings,
    FolderFiles { files: Vec<PathBuf> },
    TooOld { version: String },
    Tool { message: String },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
pub struct TokenCount {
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChatWork {
    pub id: String,
    pub command: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub turn: Option<String>,
}
