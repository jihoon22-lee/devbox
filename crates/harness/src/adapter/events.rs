//! Messages between the daemon and one generation of an adapter.

use super::{
    ChatCommand, ChatContent, ChatFeatures, ChatWork, Conversation, FolderSettings, InstructImage,
    ItemUpdate, OpenFailure, TokenCount, TurnBy, TurnEnd,
};
use crate::model::*;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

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
    /// [`super::Tool::recall`] left here.
    pub unsettled: Vec<String>,
    /// The options of the profile's command that [`super::Tool::ignored`] named: they must not hold.
    pub ignored: Vec<String>,
    /// Devbox's version.
    pub client: String,
    /// The command's program, for a text that says what to type. Only from [`super::Tool::recall`].
    pub program: String,
    /// The command holds words that may change the mode. Only from [`super::Tool::recall`].
    pub unsure: bool,
    /// The tool's own terminal program had this conversation last and may not have let go of it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub from_terminal: bool,
    /// Real home only for Pi's default storage when the work folder contains it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pi_home: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delegate: Option<crate::delegate::Delegate>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Command {
    Tell {
        call: String,
        error: bool,
        text: String,
    },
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

/// The actor applies these in order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    content = "value",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Event {
    Asked(crate::delegate::Asked),
    AskOver {
        call: String,
    },
    Told {
        call: String,
    },
    Delegates(bool),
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
    /// In the conversation, by the tool's own sign.
    Accepted {
        instruction: String,
    },
    /// Several unrelated queue entries might be this steer. Only the user
    /// can decide whether to send it again.
    Unconfirmed {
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
    /// The user's answer to a request changed this setting. `None` is the tool's own value. The
    /// value now in use is told with `Reported` as well; `Chose` ends no waiting `Set`. What the
    /// tool changed by itself is only `Reported`.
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
