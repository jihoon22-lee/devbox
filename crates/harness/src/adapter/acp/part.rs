//! What one tool does differently. The defaults are the protocol as it is written.

use super::wire::{AvailableCommand, ErrorReply, Initialized, SIGN_IN, SessionReply};
use crate::adapter::{FailReason, Open, Tool};
use crate::model::{ChatFileChange, ChatModel, ChatPlanProgress, ReportedPermission, SettingKey};
use serde_json::value::RawValue;
use serde_json::{Map, Value};
use std::time::Duration;

/// What became of an instruction that is not part of the conversation.
pub(in crate::adapter) enum NotTaken {
    /// The tool turned it down.
    Refused,
    /// It never reached the conversation.
    Returned,
}

/// A tool call in the tool's own words: nothing is escaped here, and paths may be relative.
pub(in crate::adapter) enum Call {
    Command {
        line: String,
        folder: Option<String>,
    },
    Files(Vec<Change>),
    Tool {
        name: String,
        server: Option<String>,
        input: Value,
    },
    Plan(Vec<(String, StepState)>),
}

pub(in crate::adapter) struct Change {
    pub path: String,
    pub kind: ChatFileChange,
    pub diff: String,
    /// The texts differ in a way the diff does not show.
    pub hidden: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::adapter) struct StepState(pub(super) Option<ChatPlanProgress>);

impl StepState {
    /// From the word the protocol and both tools use.
    pub(in crate::adapter) fn of(status: Option<&str>) -> Self {
        Self(match status {
            Some("pending") => Some(ChatPlanProgress::Pending),
            Some("in_progress") => Some(ChatPlanProgress::InProgress),
            Some("completed") => Some(ChatPlanProgress::Completed),
            Some("failed") => Some(ChatPlanProgress::Failed),
            Some("skipped") => Some(ChatPlanProgress::Skipped),
            _ => None,
        })
    }
}

/// What the user was asked.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::adapter) enum Asked {
    Permission,
    Question,
}

/// How the card of an approval tells an input field.
pub(in crate::adapter) enum Remark {
    /// The card shows it in its own place.
    Shown,
    /// Its name and value are written out.
    Listed,
    /// These words say what it does, also of a field the card shows.
    Words(&'static str),
}

/// What of a diff an input field stands for.
#[derive(Clone, Copy, PartialEq)]
pub(in crate::adapter) enum Holds {
    Path,
    /// The whole file after.
    Content,
    /// A part of the file before.
    Old,
    /// A part of the file after.
    New,
    /// Whether every part that matches is replaced.
    Every,
}

/// What a line says of another try.
pub(in crate::adapter) enum Retry {
    Same,
    Over,
    /// Waiting for one, with what the tool says.
    Again(String),
}

/// How an instruction gets into a turn that is going on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::adapter) enum Steering {
    /// A second `session/prompt` while the first is open.
    Prompt,
    /// A request of the tool's own with the same fields as `session/prompt`.
    Request(&'static str),
}

/// How an earlier conversation is opened again.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::adapter) enum Reopening {
    /// `session/resume`: nothing of it is told again.
    Resume,
    /// `session/load`: all of it is told again before the reply. None of that is new.
    Load,
    /// The tool did not say that it can.
    Not,
}

/// What a notification of the tool's own says about a subagent.
pub(in crate::adapter) struct Child {
    /// The conversation the subagent belongs to.
    pub of: String,
    pub id: String,
    pub news: News,
}

pub(in crate::adapter) enum News {
    Runs {
        title: String,
    },
    Over,
    /// The same as the `update` of a `session/update`.
    Update(Box<RawValue>),
}

pub(in crate::adapter) trait Part: Tool {
    /// Only the built-in tools take a delegation server and answer its permission requests.
    fn delegation_option(&self) -> Option<&'static str> {
        None
    }
    /// A server and tool written as one name.
    fn split_delegate(
        &self,
        _open: &Open,
        _name: &str,
        _title: Option<&str>,
    ) -> Option<&'static str> {
        None
    }

    /// The lowest version that is opened.
    fn needs(&self) -> Option<&'static str> {
        None
    }
    /// Laid over `clientCapabilities`, field by field.
    fn announce(&self) -> Map<String, Value> {
        Map::new()
    }
    /// What the tool calls itself, of one Devbox has no name for.
    fn named<'a>(&self, _told: &'a Initialized) -> Option<&'a str> {
        None
    }
    /// The arguments of a run that lists the models, for the probe. Empty: there is none.
    fn listing(&self) -> &'static [&'static str] {
        &[]
    }
    /// The models such a run wrote.
    fn models(&self, _list: &str) -> Vec<ChatModel> {
        Vec::new()
    }
    /// Its standard error says that nobody is signed in.
    fn signed_out(&self, _error: &str) -> bool {
        false
    }
    /// The tool said it takes an instruction into a running turn.
    fn steers(&self, _told: &Initialized) -> bool {
        false
    }
    fn steering(&self) -> Steering {
        Steering::Prompt
    }
    /// `session/cancel` does not reach a turn the tool started itself: the conversation is
    /// closed and opened again.
    fn reopens_to_stop(&self) -> bool {
        false
    }
    /// The command of this finished call goes on in the background and its end will not be told.
    fn hides(&self, _output: &Map<String, Value>) -> bool {
        false
    }
    /// How long nothing has to come before a turn the tool started itself is over. `signed`: its
    /// end sign came.
    fn quiet(&self, _signed: bool) -> Duration {
        Duration::from_secs(20)
    }
    /// The `_meta` of a `usage_update` that ends a turn the tool started itself.
    fn end_sign(&self, _meta: Option<&RawValue>) -> bool {
        false
    }
    /// The process behind the conversation is gone, and the one we talk to only answers with
    /// errors.
    fn dead(&self, _error: &ErrorReply) -> bool {
        false
    }
    /// What a notification of the tool's own says about a subagent.
    fn child(&self, _method: &str, _params: &RawValue) -> Option<Child> {
        None
    }
    /// The subagent a request belongs to, by the `_meta` of its `toolCall`.
    fn child_of(&self, _meta: Option<&RawValue>) -> Option<String> {
        None
    }
    /// An open call that goes on after its turn: its line in the list of work. `session/cancel`
    /// at rest ends all of them.
    fn lasting(&self, _name: &str, _input: &Map<String, Value>) -> Option<String> {
        None
    }
    /// The tool tells which background work it has.
    fn works(&self, _told: &Initialized) -> bool {
        false
    }
    /// How this tool opens a conversation again.
    fn reopening(&self, _told: &Initialized) -> Reopening {
        Reopening::Resume
    }
    /// The folder of a conversation is looked up before it is resumed.
    fn lists_first(&self) -> bool {
        false
    }
    /// This error says that there is no such conversation.
    fn gone(&self, _error: &ErrorReply) -> bool {
        false
    }
    /// The values of the opening reply are the tool's own settings.
    fn knows_defaults(&self, resumed: bool) -> bool {
        !resumed
    }
    /// The efforts of a model that is not the one in use. `None` = not told.
    fn efforts(&self, _told: &SessionReply, _model: &str) -> Option<Vec<String>> {
        None
    }
    /// The effort that stands for not choosing one.
    fn no_effort(&self) -> Option<&'static str> {
        None
    }
    /// Why no `Set` changes the setting: it is decided outside the conversation.
    fn fixed(&self, _open: &Open, _key: SettingKey) -> Option<&'static str> {
        None
    }
    /// The mode to set while opening. `now` = the value of the mode in use.
    fn mode_wish<'a>(&self, _open: &'a Open, _now: Option<&str>) -> Option<&'a str> {
        None
    }
    /// `mode` = the value and the name of the mode in use.
    fn permission(&self, _open: &Open, mode: Option<(&str, &str)>) -> ReportedPermission {
        ReportedPermission {
            value: None,
            detail: mode.map_or_else(String::new, |(_, name)| name.into()),
        }
    }
    /// The instruction did not become part of the conversation. `None`: it did, and its answer
    /// failed.
    fn not_taken(&self, _error: &ErrorReply) -> Option<NotTaken> {
        None
    }
    fn reason(&self, error: &ErrorReply) -> FailReason {
        if error.code == SIGN_IN {
            FailReason::SignIn
        } else {
            FailReason::Other
        }
    }
    /// The text of an answer that is an error in truth.
    fn trouble(&self, _text: &str) -> Option<FailReason> {
        None
    }
    /// Which of the commands are shown, in the order they came.
    fn offered<'a>(&self, commands: &'a [AvailableCommand]) -> Vec<&'a AvailableCommand> {
        commands
            .iter()
            .filter(|command| command.name != "compact")
            .collect()
    }
    /// What the `_meta` of a `session_info_update` says about another try.
    fn retry(&self, _meta: Option<&RawValue>) -> Retry {
        Retry::Same
    }
    /// A call of a tool that has a form of its own here. `None`: the general rules.
    fn shape(&self, _name: &str, _input: &Map<String, Value>) -> Option<Call> {
        None
    }
    /// An input field that says nothing about what will happen.
    fn idle(&self, _field: &str) -> bool {
        false
    }
    /// A tool whose card of files needs no name: changing files is all it does.
    fn edits_files(&self, _name: &str) -> bool {
        false
    }
    /// `None`: no diff shows this input field.
    fn holds(&self, _field: &str) -> Option<Holds> {
        None
    }
    /// The diffs of a call that is not over hold the whole file, not only the replaced pieces.
    fn whole_diffs(&self) -> bool {
        true
    }
    /// The exit code in the raw output of a finished call.
    fn exit(&self, _output: &Map<String, Value>) -> Option<i32> {
        None
    }
    /// The output of a finished command.
    fn output(&self, text: String) -> String {
        text
    }
    /// The text of a finished write says that the file is new.
    fn created(&self, _said: &str) -> bool {
        false
    }
    /// The tool ends the turn when the user refuses this.
    fn refusal_ends(&self, _asked: Asked) -> bool {
        false
    }
    /// How the card of an approval tells an input field beside its command, files or tool input.
    fn remark(&self, _name: &str, _field: &str, _value: &Value) -> Remark {
        Remark::Listed
    }
    /// An approval is answered with the options under the names the tool gave them. Otherwise
    /// with ours: once, or not.
    fn own_options(&self) -> bool {
        false
    }
    /// `field` takes the typed answer of the field with this name.
    fn typed<'a>(&self, _field: &'a str) -> Option<&'a str> {
        None
    }
}
