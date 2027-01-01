//! What the app is sent and sends about the state and settings of a conversation, the questions
//! before it is opened, and what an installed tool can do.

use super::model::{ChatFailure, ChatProcess, ChatQueue};
use crate::model::AgentTask;
use devbox_harness::{
    adapter::{
        ChatCommand, ChatContent, ChatFeatures, ChatWork, FolderSettings, IgnoredOption, Support,
        SupportItem, TokenCount, TurnBy,
    },
    model::{Applies, ChatModel, ChosenSettings, PermissionChoice, ReportedSettings, SettingKey},
};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The user's answer to `agents.folder_trust`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TrustAnswer {
    /// `digest` of that error: the answer holds only for the files that were shown.
    pub digest: String,
    pub answer: TrustChoice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum TrustChoice {
    Use,
    Without,
}

/// Everything a window needs to draw one conversation, except its timeline. When it changes,
/// `TimelineChanged.head` grows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChatConversation {
    pub delegated_by: Option<crate::TaskRef>,
    pub delegates: bool,
    pub id: String,
    pub generation: u32,
    pub head: u64,
    pub process: ChatProcess,
    pub tool: String,
    pub turn: Option<ChatTurn>,
    /// When the instruction that is being sent and has no turn yet was sent.
    pub sending: Option<i64>,
    /// When the stop of the open turn was sent, whether by `agents.interrupt` or with an answer
    /// to a request. Its end is waited for: the screen shows the turn as stopping, and measures
    /// from here how long the tool has not answered.
    pub stopping: Option<i64>,
    /// An `agents.interrupt` of the open turn is out and has not failed: pressing it again does
    /// nothing. False beside `stopping` when only an answer asked for the stop; the tool may then
    /// go on, so the turn can still be interrupted.
    pub interrupting: bool,
    /// When the compaction was asked.
    pub compacting: Option<i64>,
    /// The positions of the open requests, oldest first.
    pub requests: Vec<u64>,
    pub queue: ChatQueue,
    pub failure: Option<ChatFailure>,
    /// Review the target in a new task before starting the tool again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub needs_new_task: bool,
    pub chosen: ChosenSettings,
    /// What the tool says it uses. This, not `chosen`, is the present value on the screen.
    pub reported: ReportedSettings,
    /// `ConfigureChat.version` of the next change.
    pub settings_version: u32,
    /// The changes that have not reached the tool.
    pub pending: Vec<ChatPending>,
    /// The chosen values the last accepted instruction carried, or those a newly opened tool got.
    /// `None` when it was never opened.
    pub carried: Option<ChosenSettings>,
    /// The permissions that can be chosen, narrowest first.
    pub permissions: Vec<PermissionChoice>,
    /// Why there are none to choose from. `None` where there are, or the profile is gone.
    pub permission_locked_by: Option<PermissionLock>,
    /// `None` when the tool has not told yet.
    pub models: Option<Vec<ChatModel>>,
    pub applies: ChatApplies,
    pub features: ChatFeatures,
    /// `None` when the tool has not told yet.
    pub commands: Option<Vec<ChatCommand>>,
    pub context: Option<ContextUse>,
    pub tokens: Option<TokenCount>,
    /// The background work the tool told of. `None` when it cannot be known.
    pub work: Option<Vec<ChatWork>>,
    pub folder_settings: Option<FolderSettings>,
    /// The tool is asked again and again to open: another program has the conversation.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub waits_tool: bool,
}

/// What decides the permission in the user's place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum PermissionLock {
    /// The profile's command or settings of this PC, whatever is in the folder.
    Command,
    /// The settings files of the folder.
    Folder,
}

/// How a change of each setting reaches the tool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChatApplies {
    pub model: Applies,
    pub effort: Applies,
    /// In the order of `ChatConversation.permissions`.
    pub permission: Vec<Applies>,
    /// For a change to the tool's own setting.
    pub permission_default: Applies,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChatTurn {
    pub id: String,
    pub by: TurnBy,
    pub started_ms: i64,
}

/// How full the tool's context is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
pub struct ContextUse {
    /// `None` until the next answer tells it, as right after a compaction.
    pub used: Option<u64>,
    pub size: Option<u64>,
}

/// A changed setting that has not reached the tool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChatPending {
    pub key: SettingKey,
    /// `None` leaves it to the tool's own settings.
    pub value: Option<String>,
    pub state: PendingState,
    /// The tool's words.
    pub message: Option<String>,
    /// When it came to this state.
    pub at_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum PendingState {
    /// Not sent yet.
    Waiting,
    /// The tool's answer is waited for.
    Asked,
    /// The tool refused it.
    Refused,
    /// Work would end with it, and the user has to say yes.
    Confirm,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConfigureChat {
    pub id: String,
    pub generation: u32,
    /// `ChatConversation.settings_version` the change was made from.
    pub version: u32,
    pub change: SettingChange,
    /// The user confirmed that the permission gets wider.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub widen: bool,
    /// The user confirmed ending what still runs (`agents.work_running`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub stop_running: bool,
    /// `state` of the `agents.work_running` the user confirmed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub confirmed: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub trust: Option<TrustAnswer>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum SettingChange {
    Set {
        key: SettingKey,
        /// `None` leaves it to the tool's own settings.
        value: Option<String>,
    },
    /// Takes back a change that has not reached the tool.
    Cancel { key: SettingKey },
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CompactChat {
    pub id: String,
    pub generation: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetCapabilities {
    pub profile: String,
    /// Ask the tool again instead of using a remembered answer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub fresh: bool,
}

/// Whether a profile can be started as a conversation, and what it then offers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum ChatSupport {
    /// The tool can only run as a terminal task.
    Unsupported,
    /// The profile cannot be used as a conversation.
    Terminal {
        message: String,
    },
    Missing {
        command: String,
    },
    Old {
        version: String,
        needs: String,
    },
    SignIn,
    Failed {
        message: String,
    },
    Ready {
        /// What a tool the user registered calls itself.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        name: Option<String>,
        version: Option<String>,
        /// The last version with which a real conversation went through on this PC.
        worked: Option<String>,
        /// `None` when the tool did not answer.
        models: Option<Vec<ChatModel>>,
        permissions: Vec<PermissionChoice>,
        steps: Vec<crate::PermissionSteps>,
        features: ChatFeatures,
        support: Vec<(SupportItem, Support)>,
        /// The options of the profile's command that a conversation drops. `None` when the
        /// command cannot be read as words.
        ignored: Option<Vec<IgnoredOption>>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ToTerminal {
    pub id: String,
    /// The one the window shows.
    pub generation: u32,
    /// Only a confirmation that showed what still runs sends true. A turn is not ended for it.
    pub stop_running: bool,
    /// `state` of the `agents.work_running` the user confirmed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub confirmed: Option<String>,
    // The queued instructions copied before the move, in order. Older
    // windows can move only an empty queue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reservations: Option<Vec<(String, u32)>>,
    // The exact terminal plan that the user confirmed.
    pub plan: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MovedToTerminal {
    pub task: AgentTask,
    /// What the reservations said that were taken back, in the order in which they would have
    /// gone out. The window keeps its recovery copy until these reach the draft.
    pub withdrawn: Vec<ChatContent>,
    // What the resume command passes, including a narrower level than the pending choice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub carried_permission: Option<String>,
    // An explicit choice for which no permission could be passed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub uncarried_permission: Option<String>,
}
