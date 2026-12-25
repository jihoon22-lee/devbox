//! What every tool adapter promises.
//!
//! An adapter is a pure state machine: an input goes in, events and writes come out. It does no
//! input or output, has no clock and no log, so a recorded trace is a test of it.
//!
//! `Command::Set` is given one at a time. It ends only with a `Reported` that
//! `ReportedSettings::settles` it or with a `SettingRefused` of its key, and an adapter says
//! `SettingRefused` only while a `Set` waits. After `Close` it may also end with the tool, and what
//! was chosen stays chosen.

mod acp;
pub mod antigravity;
mod checkout;
#[cfg(test)]
mod checkout_tests;
pub mod claude;
pub mod codex;
mod diff;
mod family;
mod features;
mod found;
pub mod omp;
pub mod opencode;
pub mod pi;
mod probe;
pub mod registered;
pub mod rpc;
pub mod synthetic;
#[cfg(test)]
pub(crate) mod tests;
mod writes;

pub use crate::wire::Stream;
pub use family::*;
pub use features::{ChatFeatures, ChatWork};
pub use probe::*;
pub use writes::*;

use crate::model::*;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;
use ts_rs::TS;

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
    /// Corrects `open` by what the tool itself has kept: the conversation (another one, or whether
    /// it was used) and which of the unsettled instructions arrived. One that is found stays in
    /// `unsettled`, and the adapter says `Accepted` for it after `Opened`. One that is not found
    /// stays unconfirmed: a tool that cannot be asked through the pipes takes it out here, also
    /// before it returns an error, because its adapter takes what is left as found. `settings` may
    /// get what the profile's command or the user's settings file decided, or the value the tool
    /// opens with, when the tool does not say so itself; `program` and `unsure` too. Changes
    /// nothing else. Called right before `environment` and `arguments`, for every opening. `open`
    /// can be used even after an error, and the error never quotes the tool's record.
    fn recall(&self, _open: &mut Open, _place: &Place<'_>) -> io::Result<()> {
        Ok(())
    }
    /// Variables for the tool alone. The values go into the start file, never into a command
    /// line, a log or an error. After an error the tool is not started, so that it never opens
    /// without a variable that narrows its rights. `open` is already corrected by
    /// [`Tool::recall`].
    fn environment(
        &self,
        _place: &Place<'_>,
        _open: &Open,
    ) -> io::Result<Vec<(&'static str, String)>> {
        Ok(Vec::new())
    }
    /// The tool would read files of the folder it is started in although it should not. It is
    /// started in an empty folder of Devbox instead, and `arguments` names the work folder.
    fn start_apart(&self, _trust: FolderSettings) -> bool {
        false
    }
    /// While it runs, this tool reads the files of [`Tool::trust_files`] again and does what they
    /// say. The daemon looks at them once more before everything it writes that makes the tool
    /// work.
    fn reads_folder_again(&self, _open: &Open) -> bool {
        false
    }
    /// What it has read there may stay with it when the files are gone again.
    fn keeps_folder(&self) -> bool {
        false
    }
    /// Two processes that open a data folder nobody has opened before can end each other.
    fn opens_alone(&self) -> bool {
        false
    }
    /// Processes the tool keeps for itself: they are not named to the user before a conversation
    /// is ended, and they end with it. Leave out what is not certain, or a server of the user ends
    /// unannounced.
    fn helpers(&self) -> &'static [Helper] {
        &[]
    }
    /// Appended to the profile's command; the caller quotes them for the shell. Gets the same
    /// value as [`Tool::open`], already corrected by [`Tool::recall`].
    fn arguments(&self, open: &Open) -> Vec<String>;
    /// `without` is false too when the profile's command keeps the files from being left out.
    fn trust_files(&self, place: &Place<'_>) -> io::Result<TrustFiles>;
    /// Narrowest first. `shown` are the folder's settings files the user was shown. They count
    /// only with `Use`: with `Without` they are passed too, but the tool does not read them.
    /// `command` is the profile's command as written. Choices either of them would override are
    /// left out. An empty list leaves only the tool's own setting. Before the user has answered
    /// about the folder's settings, it is asked with `NotAsked` and no files.
    fn permissions(
        &self,
        trust: FolderSettings,
        shown: &[PathBuf],
        command: &str,
    ) -> Vec<PermissionChoice>;
    fn applies(&self, key: SettingKey, value: Option<&str>) -> Applies;
    /// The lowest version from which an idle tool may be ended and resumed later without loss.
    /// `None` until that was checked, also when [`Tool::support`] says `Resume`. An adapter whose
    /// `features.work` is false has nothing that says a subagent runs: it may name a version only
    /// when its tool has no such work. Permissions given with `AllowChat` can end with the process.
    fn resume_proven(&self) -> Option<&'static str>;
    fn open(&self, open: Open) -> Box<dyn Adapter>;
    /// `None` when what was saved cannot be read.
    fn load(&self, saved: &Saved) -> Option<Box<dyn Adapter>>;
    /// What was seen to work with this tool: every item once, in the order of `SupportItem`.
    fn support(&self) -> &'static [(SupportItem, Support)];
    /// Asks the tool without making a conversation: the arguments to append to the profile's
    /// command, and what talks to it. `client` is Devbox's version.
    fn probe(&self, client: &str) -> (Vec<String>, Box<dyn Probe>);
    /// The limit of one probe. Raised only for a tool that takes long to come up.
    fn probe_limit(&self) -> Duration {
        Duration::from_secs(10)
    }
    /// Options of the profile's command a conversation does not use, each name once. `words` are
    /// those after the tool's own, or from the first option on when none is. With one about
    /// `rights` the window says that no right of the command holds: only set it when that is so.
    fn ignored(&self, words: &[String]) -> Vec<IgnoredOption>;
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

/// An option of the profile's command that a conversation does not use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct IgnoredOption {
    pub name: String,
    /// It is about approvals or the sandbox, and nothing the command says of these holds: the
    /// start window tells the user so.
    pub rights: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustFiles {
    /// Settings files of the folder the tool may run or take permissions from. Absolute paths.
    pub files: Vec<PathBuf>,
    /// The user is asked also when no file is named: nobody knows which ones the tool reads.
    pub asks: bool,
    /// The tool can be opened without them.
    pub without: bool,
    /// Command words whose paths could not be resolved. They are not files in the work folder.
    pub unresolved: Vec<String>,
    /// Only consent for this opening counts.
    pub ask_each_time: bool,
    /// The tool's own words for the question.
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Helper {
    /// As the kernel names the process (`comm`), so 1 to 15 bytes.
    pub name: &'static str,
    /// Whatever it started is its own too.
    pub children: bool,
    /// Below such a helper, a process of this name carries a command of the user: it and all it
    /// started are work.
    pub work: Option<&'static str>,
}

pub struct Place<'a> {
    pub folder: &'a Path,
    pub home: &'a Path,
    /// The environment the tool will get, without what [`Tool::environment`] adds. `command` may
    /// set variables that win over it.
    pub var: &'a dyn Fn(&str) -> Option<OsString>,
    /// The profile's command as written.
    pub command: &'a str,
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
    /// Has to hold when `Opened` is said: no `Set` follows for it.
    pub settings: ChosenSettings,
    /// What the tool last said, so that it does not go on with another model unnoticed.
    pub reported: ReportedSettings,
    /// The stored total, for a tool that counts from zero in every process.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tokens: Option<TokenCount>,
    pub trust: FolderSettings,
    /// The settings files the user was shown. The tool is not opened if it would read others.
    pub shown: Vec<PathBuf>,
    /// Instructions whose delivery is not confirmed. The adapter says `Accepted` after `Opened`
    /// for each one it finds in the tool's history, or, if it cannot ask the tool, for each one
    /// [`Tool::recall`] left here.
    pub unsettled: Vec<String>,
    /// The options of the profile's command that [`Tool::ignored`] named: they must not hold.
    pub ignored: Vec<String>,
    /// Devbox's version.
    pub client: String,
    /// The command's program, for a text that says what to type. Only from [`Tool::recall`].
    pub program: String,
    /// The command holds words that may change the mode. Only from [`Tool::recall`].
    pub unsure: bool,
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
    /// There are no such files, or the user has not answered yet.
    NotAsked,
}

pub trait Adapter: Send {
    /// One step. The same input in the same state gives the same answer.
    fn step(&mut self, input: Input<'_>) -> Step;
    /// How long without any input before `Wake` is wanted. Asked after every step and after a
    /// load.
    fn wake(&self) -> Option<Duration>;
    /// Everything a later step needs: after `load(save())` the same input gives the same answer.
    /// Never the user's text, the values of an answer or text that is still streaming. A tool may
    /// not repeat a call's command, folder, tool name and input when it says the call ended: then
    /// keep these four until then, shortened to the limits of an item.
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
    /// May be asked for without `Close` too, when the process behind the tool died or only ending
    /// it stops it. The same step then closes every open turn, request and item: one left open the
    /// daemon takes for a sudden end, marks the task failed and alerts the user. An accepted
    /// instruction is never `Returned` then, also not one the tool only had in its queue: it may
    /// still run it, and a returned one is sent again. Only after `Close` does the daemon end a
    /// tool that stays, after 10 seconds, so ask for `Kill` on `Wake` if the tool does not end.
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
    /// Ends the host's own process, and with it the tool's process group. What the tool started
    /// apart is the user's and keeps running.
    Kill,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Command {
    /// A new turn. `settings` is everything that has to hold for this instruction. A value that
    /// applies `ByItself` has already been set and is not sent again.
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
    /// Ends with `RequestClosed` or `AnswerFailed`. One for a closed request, or a second one
    /// while the first is on its way, is dropped: nothing is written or said.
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
