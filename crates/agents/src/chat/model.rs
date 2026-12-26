//! The types of a conversation: what the app is sent and what is stored.

use super::{
    settings::{AskedSetting, PendingRow},
    wire::{ContextUse, TrustAnswer},
};
use devbox_harness::{
    adapter::{
        ChatCommand, ChatContent, ChatFeatures, ChatWork, Conversation, FolderSettings, Open,
        OpenFailure, TokenCount, TurnBy,
    },
    model::{ChatAnswer, ChatItemBody, ChatModel, ChosenSettings, ReportedSettings, SettingKey},
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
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
    /// Of an open request only: names what is shown here. An answer gives it back as it is.
    pub shown: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub own: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub by_parent: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RespondRequest {
    pub id: String,
    pub generation: u32,
    pub request: String,
    /// `TimelineItem.shown` of the card that was answered.
    pub shown: String,
    pub answer: ChatAnswer,
}

/// Opens a conversation again whose tool is gone or does not answer.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReopenChat {
    pub id: String,
    pub generation: u32,
    /// The user confirmed ending what still runs (`agents.work_running`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub stop_running: bool,
    /// `state` of the `agents.work_running` the user confirmed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub confirmed: Option<String>,
    /// The answer to `agents.folder_trust`, when this request may open the tool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub trust: Option<TrustAnswer>,
    /// Ask about the folder's settings again, past the stored answer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub ask_again: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InterruptChat {
    pub id: String,
    pub generation: u32,
    pub what: InterruptWhat,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum InterruptWhat {
    Everything {},
    Turn { turn: String },
    Work { work: String },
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

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SubmitInstruction {
    pub id: String,
    /// Chosen by the app: one number stands for one instruction for ever.
    pub request_id: String,
    pub generation: u32,
    pub content: ChatContent,
    pub how: SubmitHow,
    /// The answer to `agents.folder_trust`, when this request may open the tool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub trust: Option<TrustAnswer>,
    /// The user confirmed ending what still runs (`agents.work_running`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub stop_running: bool,
    /// `state` of the `agents.work_running` the user confirmed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub confirmed: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum SubmitHow {
    Send,
    Queue,
    Steer { turn: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct QueuedInstruction {
    pub id: String,
    pub content: ChatContent,
    pub state: InstructionState,
    pub reason: Option<String>,
    pub version: u32,
    pub at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChangeQueue {
    pub id: String,
    pub generation: u32,
    pub change: QueueChange,
    /// The answer to `agents.folder_trust`, when this request may open the tool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub trust: Option<TrustAnswer>,
    /// The user confirmed ending what still runs (`agents.work_running`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub stop_running: bool,
    /// `state` of the `agents.work_running` the user confirmed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub confirmed: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum QueueChange {
    Edit {
        instruction: String,
        version: u32,
        content: ChatContent,
    },
    Remove {
        instruction: String,
        version: u32,
    },
    Pause,
    Resume,
    /// The user decides about an unconfirmed instruction.
    Settle {
        instruction: String,
        delivered: bool,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChatQueue {
    /// Continue retries a blocked opening even when no instruction waits.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub reopening: bool,
    pub paused: Option<PauseReason>,
    /// The instruction that goes out before the reservations, also while they are stopped.
    pub direct: Option<String>,
    /// The unfinished ones only.
    pub items: Vec<QueuedInstruction>,
}

/// Why the reservations do not go out. `Unknown` and `Setting` are not stored, and neither is the
/// `Trust` of a changed setting that asks about the folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum PauseReason {
    User,
    Interrupted,
    Failed,
    Restarted,
    Ended,
    Replaced,
    Returned,
    Unknown,
    Trust,
    Setting,
    Seats,
    Folder,
}

/// The exceptional outcomes of this turn's interrupt. An ordinary write waits for the end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum InterruptDelivery {
    Retried,
    Failed,
}

/// The stored body of a conversation.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ChatRecord {
    #[serde(skip)]
    pub announce: bool,
    /// Child actors to notify after this write commits, before telling this host.
    #[serde(skip)]
    pub(crate) halts: Option<Vec<String>>,
    #[serde(skip)]
    pub(crate) tells: Vec<String>,
    #[serde(skip)]
    pub(crate) dispatch: Vec<super::asker::Action>,
    pub delegate: crate::delegation::settings::DelegateLink,
    pub opened_ms: Option<i64>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) delegate_again: bool,
    #[serde(skip)]
    pub(crate) new_child_news: bool,
    /// The last answer item of the open delegated turn. Kept across process loss.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) child_answer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) child_not_sent: Option<crate::delegation::send::NotSent>,
    /// A delegation content check can invalidate consent even during a user pause.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) child_trust: bool,
    /// Only this turn's final answer can be given to the parent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) last_child_turn: Option<(u32, String)>,
    /// A newer host can advance the generation while recording an earlier loss.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) child_loss_generation: Option<u32>,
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
    /// Identity of the directory at the last trust check for this generation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder_identity: Option<String>,
    /// How this generation was opened with the settings files of its folder. `None` before the
    /// last look at them.
    pub trust: Option<UsedTrust>,
    /// An answer for uncertain settings, scoped to this generation only.
    pub generation_trust: Option<TrustAnswer>,
    /// The files of the folder are others than the open tool was opened with, and the user has
    /// answered for them: it is opened again before anything else goes out. Not whether they also
    /// said yes to the end of what still runs, which holds for the moment it was given alone.
    pub folder_changed: bool,
    /// The open tool was not given something for the files of the folder ([`Self::hold_folder`]).
    pub folder_held: bool,
    /// How the generation before was opened when its tool read settings that nobody could find.
    pub unfound: Option<UsedTrust>,
    /// `failure` was told in place of a `FolderFiles`.
    pub not_found: bool,
    /// This generation's new UUID (`Open.fresh`).
    pub fresh: String,
    /// The host's pid and start time during setup, before the tool exists.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setup_host: Option<(i32, u64)>,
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
    /// A setting cannot reopen yet. The user's reservation pause is independent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked_reopen: Option<PauseReason>,
    /// Reservations that lost capacity wait for Continue, even after a
    /// separate folder question or pending setting has been resolved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capacity_pause: Option<PauseReason>,
    pub paused: Option<PauseReason>,
    /// The user stopped the reservations while the folder question was already showing.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) interrupted_under_trust: bool,
    /// An instruction that goes out ahead of the reservations.
    pub direct: Option<String>,
    /// The commands the tool told of.
    pub commands: Option<Vec<ChatCommand>>,
    /// How many instructions have been sent so far.
    pub sends: u64,
    /// The background work the tool told of. `None` when it cannot be known.
    pub work: Option<Vec<ChatWork>>,
    /// When the stop of the open turn was sent. Its end is waited for.
    pub stopping: Option<i64>,
    /// `sends` when a turn of the user last started: an instruction sent before has had its turn.
    pub turned: u64,
    /// `sends` when the user last stopped a turn: what was sent before may come back unannounced.
    pub stopped: u64,
    /// An interrupt for that turn went to the tool and has not failed.
    pub interrupting: bool,
    /// Scoped to the stored generation and open turn, like `interrupting`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) interrupt_delivery: Option<InterruptDelivery>,
    /// The requests whose answer asked for that stop too and has not failed.
    pub stop_answers: Vec<String>,
    /// What ran in this generation, `(pid, start time)`, right before its first instruction went
    /// out: the tool's own servers. `None` before that; empty when it could not be read.
    pub baseline: Option<Vec<(i32, u64)>>,
    /// Grows with every change of `chosen`.
    pub settings_version: u32,
    /// The changes that have not reached the tool, one for each setting.
    pub pending: Vec<PendingRow>,
    /// The only `Set` that is out.
    pub asked: Option<AskedSetting>,
    /// What the user chose since the last instruction went out or the tool was opened.
    pub picked: Vec<SettingKey>,
    /// `chosen` as the last accepted instruction carried it, or `opening` in a newly opened tool.
    pub carried: Option<ChosenSettings>,
    pub context: Option<ContextUse>,
    /// When the compaction that is not over was sent. Its turn is quiet and counts as the user's.
    pub compacting: Option<i64>,
    /// The turn whose end is told only if the instruction that waits for a changed setting does
    /// not follow, and when it ended.
    pub untold: Option<(String, i64)>,
    /// What the tool told in this generation.
    pub features: Option<ChatFeatures>,
    pub models: Option<Vec<ChatModel>>,
    /// The tool was ended because nobody used it. The next `Opened` clears it.
    pub idle_stopped: bool,
    /// The user was told that it could not be opened again after that. Cleared with it.
    pub idle_stop_told: bool,
    /// The tool's own terminal program had this conversation before the task did, and the tool has
    /// not opened it here yet ([`Open::from_terminal`]).
    pub from_terminal: bool,
    /// The tool that is opening waits until another program lets go of the conversation.
    pub waits_tool: bool,
}

impl ChatRecord {
    /// No stop is out any more.
    pub(crate) fn clear_stop(&mut self) {
        self.stopping = None;
        self.interrupting = false;
        self.interrupt_delivery = None;
        self.stop_answers.clear();
    }

    pub(super) fn lift_trust(&mut self) {
        if self.paused == Some(PauseReason::Trust) {
            self.paused = std::mem::take(&mut self.interrupted_under_trust)
                .then_some(PauseReason::Interrupted);
        }
    }

    /// Other files were there than the open tool was opened with, and it may have taken them. One
    /// that has ended meanwhile says nothing about the next.
    pub(super) fn hold_folder(&mut self) {
        self.folder_held = self.process != ChatProcess::Off;
    }

    /// Takes the stop back once nothing that asked for it is left.
    pub(super) fn settle_stop(&mut self) {
        if !self.interrupting && self.stop_answers.is_empty() {
            self.stopping = None;
        }
    }
}

/// What the tool was told about the settings files of its folder.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UsedTrust {
    pub settings: FolderSettings,
    /// The absolute paths of those that were found, which the user has answered about.
    pub shown: Vec<PathBuf>,
}

impl UsedTrust {
    /// Whether the tool that was opened with `open` finds nothing else. Where the files are left
    /// out, so is what came since: with one that cannot be, `Without` is no answer. Nor does it
    /// matter there that they are gone.
    pub(super) fn is_of(&self, open: &Open) -> bool {
        if open.trust == FolderSettings::Without {
            return self.settings != FolderSettings::Use;
        }
        self.settings == open.trust && self.shown.iter().all(|file| open.shown.contains(file))
    }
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

/// Told in place of the promise that a new opening asks about the files: it found none.
const NOT_FOUND: &str = "도구가 작업 폴더의 설정을 읽었는데 Devbox는 그 파일을 찾지 못했습니다. \
                         보여 드리지 못한 설정으로는 열지 않습니다.";

impl ChatFailure {
    /// The tool read settings of the folder that the user was not shown.
    pub(super) fn unshown(&self) -> bool {
        matches!(
            self,
            Self::Open {
                why: OpenFailure::FolderFiles { .. }
            }
        )
    }

    pub(super) fn not_found() -> Self {
        let message = NOT_FOUND.into();
        Self::Open {
            why: OpenFailure::Tool { message },
        }
    }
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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_parent: bool,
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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_parent: bool,
    pub content: ChatContent,
    #[serde(default)]
    pub reason: Option<String>,
    /// When it came to its present state.
    #[serde(default)]
    pub at_ms: i64,
    /// The tool took it and holds it in its own line.
    #[serde(default)]
    pub in_tool: bool,
    /// The generation an instruction of its own was sent in, and the chosen values it carried.
    #[serde(default)]
    pub sent_with: Option<(u32, ChosenSettings)>,
    /// When it last went out. `at_ms` moves on when the tool takes it.
    #[serde(default)]
    pub sent_ms: Option<i64>,
}

impl StoredInstruction {
    pub(super) fn sent_at(&self) -> i64 {
        self.sent_ms.unwrap_or(self.at_ms)
    }
}
