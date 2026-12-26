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
mod event;
mod family;
mod features;
mod found;
mod importing;
pub mod omp;
pub mod opencode;
mod opening;
pub mod pi;
mod probe;
pub mod registered;
pub mod rpc;
pub mod synthetic;
#[cfg(test)]
pub(crate) mod tests;
mod writes;

pub use crate::wire::Stream;
pub use event::*;
pub use family::*;
pub use features::{ChatFeatures, ChatWork};
pub use importing::*;
pub use opening::*;
pub use probe::*;
pub use writes::*;

use crate::model::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::fmt;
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
    /// `No` exactly where `features().images` is false, but for a tool the user registered: only
    /// an open one tells whether it takes them, and this is how they go to it then.
    fn images(&self) -> ImageForm {
        ImageForm::No
    }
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
    /// Standalone words that would run an action instead of opening the protocol.
    fn action_words(&self) -> &'static [&'static str] {
        &[]
    }
    /// Options of the profile's command a conversation does not use, each name once. `words` are
    /// those after the tool's own, or from the first option on when none is. With one about
    /// `rights` the window says that no right of the command holds: only set it when that is so.
    fn ignored(&self, words: &[String]) -> Vec<IgnoredOption>;
    /// Whether the tool still has its record of `conversation`. Only looks whether the file is
    /// there and never reads it.
    fn kept(&self, _conversation: &Conversation, _place: &Place<'_>) -> Kept {
        Kept::Unknown
    }
    /// The ID that the tool's terminal program takes for `conversation`. `None` when it cannot be
    /// read from what is stored.
    fn cli_id(&self, _conversation: &Conversation) -> Option<String> {
        None
    }
    /// Arguments for a permission chosen in the chat. Only values the tool knows may reach
    /// its resume command. `None` means the window must say it cannot be carried over.
    fn cli_permission(&self, _permission: &str) -> Option<Vec<String>> {
        None
    }
    /// What to store for the conversation that the terminal program calls `session`. `stored` is
    /// what the task had before it moved there, and stays as it is when its [`Tool::cli_id`] is
    /// `session`.
    #[allow(clippy::wrong_self_convention)] // It makes no tool: the counterpart of `cli_id`.
    fn from_cli(&self, _session: &str, _stored: &Conversation) -> Option<Conversation> {
        None
    }
    /// How a conversation that was made outside Devbox is taken in.
    fn importing(&self) -> Importing {
        Importing::Changes
    }
    /// The arguments to append to the profile's command, and what reads the conversations through
    /// it. `None` unless [`Tool::importing`] is `List`. The tool may run what the settings files of
    /// the folder name, as when it is opened there: it is started with [`Tool::environment`] and
    /// with folder settings suppressed or covered by a stored approval.
    fn read_past(&self, _ask: PastAsk) -> Option<(Vec<String>, Box<dyn PastReader>)> {
        None
    }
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

/// How a tool takes the images of an instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageForm {
    /// Not at all.
    No,
    /// The tool gets the path of the file and reads it itself.
    Path,
    /// The bytes go into the line of the instruction, in base64.
    Bytes,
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

pub trait Adapter: Send {
    /// The actor may still show a turn whose end awaits a session check.
    fn can_steer(&self, _turn: &str) -> bool {
        true
    }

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
        /// Those that `content` names, in their order.
        #[serde(skip)]
        images: Vec<InstructImage>,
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
    Text {
        text: String,
        /// The IDs of images that were attached to the task before.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[ts(as = "Option<Vec<String>>", optional)]
        images: Vec<String>,
    },
    Command {
        name: String,
        args: String,
    },
}

impl ChatContent {
    pub fn images(&self) -> &[String] {
        match self {
            Self::Text { images, .. } => images,
            Self::Command { .. } => &[],
        }
    }
}

/// An image as the adapter gets it: whole, checked and in a folder of Devbox.
#[derive(Clone, PartialEq, Eq)]
pub struct InstructImage {
    /// What the bytes say.
    pub mime: String,
    pub path: PathBuf,
    /// In base64. Empty for a tool that takes the path.
    pub data: String,
}

impl InstructImage {
    /// As the Agent Client Protocol, Pi and omp take it.
    fn block(&self) -> Value {
        json!({"type": "image", "mimeType": self.mime, "data": self.data})
    }
}

/// Neither the image nor its path gets into a message.
impl fmt::Debug for InstructImage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { mime, data, .. } = self;
        write!(f, "InstructImage({mime}, {} in base64)", data.len())
    }
}
