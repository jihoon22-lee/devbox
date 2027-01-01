//! The items a conversation is made of, and how large each may be.

use super::plan::{self, ChatPlanStep};
use super::request::{ChatField, ChatRequest, bound_fields};
use super::text::{MARK, cut_end, middle, middle_counted};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

const MAX_TEXT: usize = 1024 * 1024;
/// Also for a command line, and for the subject and question of a request.
pub(crate) const MAX_OUTPUT: usize = 64 * 1024;
/// Names, paths and the text of a notice, refusal or failure.
pub(super) const MAX_NAME: usize = 4 * 1024;
const MAX_DIFF: usize = 256 * 1024;
const MAX_DIFFS: usize = 1024 * 1024;
const MAX_FILES: usize = 200;
const MAX_HIDDEN_NAME: usize = 64;

/// An image that came for an instruction and is whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChatImage {
    pub id: String,
    pub name: String,
    /// What its first bytes say: PNG, JPEG, GIF or WebP.
    pub mime: String,
    pub size: u64,
}

/// What is stored of an item and what the app is shown.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ChatItemBody {
    User {
        #[serde(default)]
        text: String,
        /// The id of the instruction Devbox sent, written by the actor. An adapter only reports
        /// what somebody else said, so it is always `None` there.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        instruction: Option<String>,
        /// The images of that instruction. Written by the actor too.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[ts(as = "Option<Vec<ChatImage>>", optional)]
        images: Vec<ChatImage>,
    },
    Answer {
        #[serde(default)]
        text: String,
        /// Questions whose answer goes back as the next instruction.
        #[serde(default)]
        questions: Vec<ChatField>,
    },
    /// Only the summary the tool gives.
    Thinking {
        #[serde(default)]
        text: String,
    },
    Command {
        #[serde(default)]
        command: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        folder: Option<String>,
        #[serde(default)]
        output: ChatOutput,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        exit_code: Option<i32>,
        #[serde(default)]
        status: ItemStatus,
    },
    Files {
        #[serde(default)]
        files: Vec<ChatFile>,
        /// Files left out because there were more than an item holds.
        #[serde(default)]
        more: u32,
        #[serde(default)]
        status: ItemStatus,
    },
    Tool {
        #[serde(default)]
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        server: Option<String>,
        #[serde(default)]
        input: String,
        #[serde(default)]
        output: ChatOutput,
        #[serde(default)]
        status: ItemStatus,
    },
    Plan {
        #[serde(default)]
        text: String,
        /// Only an explicitly empty plan resets progress. Missing steps leave it untouched.
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            deserialize_with = "plan::read_steps"
        )]
        #[ts(optional)]
        steps: Option<Vec<ChatPlanStep>>,
    },
    Request(Box<ChatRequest>),
    Compaction {
        #[serde(default)]
        status: ItemStatus,
    },
    Notice {
        #[serde(default)]
        level: NoticeLevel,
        #[serde(default)]
        code: NoticeCode,
        /// What the tool said, if anything. The app words our own notices from `code`.
        #[serde(default)]
        text: String,
    },
    /// Made by the actor, not by an adapter.
    Preparation {
        #[serde(default)]
        output: ChatOutput,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        exit_code: Option<i32>,
        #[serde(default)]
        status: ItemStatus,
    },
    /// An item this version does not know. Only its name.
    Hidden {
        #[serde(default)]
        name: String,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ItemStatus {
    Running,
    Done,
    Failed,
    Refused,
    #[default]
    Stopped,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
pub struct ChatOutput {
    pub text: String,
    /// Bytes taken out of the middle. 0 means the text is whole.
    pub left_out: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
pub struct ChatFile {
    pub path: String,
    pub change: ChatFileChange,
    pub diff: String,
    pub left_out: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ChatFileChange {
    Add,
    #[default]
    Edit,
    Delete,
    Move {
        #[serde(default)]
        to: String,
    },
    /// This is the whole file now. Whether there was one before is not known. `diff` is the
    /// content as added lines.
    Write,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum NoticeLevel {
    #[default]
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum NoticeCode {
    #[default]
    Tool,
    NewConversation,
    StartedByTool,
    ToolEnded,
    OutputLost,
    LineTooLong,
    UnknownRequest,
    TurnFailed,
    Retrying,
    EndedQuietly,
    RequestLost,
    InterruptFailed,
    /// The answer was stopped. The text is empty.
    TurnStopped,
    /// The compaction did not happen. The text is the tool's words or empty.
    CompactFailed,
    /// Idle conversations of this tool are no longer ended, because one could not be opened
    /// again.
    IdleStopOff,
    /// Only the end of a conversation that was made outside Devbox was taken over.
    ImportCut,
    /// The text holds the number of unreadable entries in the imported history.
    ImportUnreadable,
    DelegationOff,
    DelegationVersion,
    AskerRefused,
}

impl ChatItemBody {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::User { .. } => "user",
            Self::Answer { .. } => "answer",
            Self::Thinking { .. } => "thinking",
            Self::Command { .. } => "command",
            Self::Files { .. } => "files",
            Self::Tool { .. } => "tool",
            Self::Plan { .. } => "plan",
            Self::Request(_) => "request",
            Self::Compaction { .. } => "compaction",
            Self::Notice { .. } => "notice",
            Self::Preparation { .. } => "preparation",
            Self::Hidden { .. } => "hidden",
        }
    }

    /// Brings the item within its limits. A request that loses anything can only be refused.
    pub fn bound(&mut self) {
        match self {
            Self::User { text, .. } | Self::Thinking { text } => {
                bound_middle(text, MAX_TEXT);
            }
            Self::Plan { text, steps } => {
                bound_middle(text, MAX_TEXT);
                if steps
                    .as_ref()
                    .is_some_and(|steps| !plan::matches(text, steps))
                {
                    *steps = None;
                }
            }
            Self::Answer { text, questions } => {
                bound_middle(text, MAX_TEXT);
                // A shortened value would be sent back as the next instruction.
                if bound_fields(questions) {
                    questions.clear();
                }
            }
            Self::Command {
                command,
                folder,
                output,
                ..
            } => {
                bound_middle(command, MAX_OUTPUT);
                if let Some(folder) = folder {
                    cut_end(folder, MAX_NAME);
                }
                middle_counted(&mut output.text, &mut output.left_out, MAX_OUTPUT);
            }
            Self::Files { files, more, .. } => {
                let dropped = bound_files(files).dropped;
                *more = more.saturating_add(dropped);
            }
            Self::Tool {
                name,
                server,
                input,
                output,
                ..
            } => {
                cut_end(name, MAX_NAME);
                if let Some(server) = server {
                    cut_end(server, MAX_NAME);
                }
                bound_middle(input, MAX_OUTPUT);
                middle_counted(&mut output.text, &mut output.left_out, MAX_OUTPUT);
            }
            Self::Request(request) => request.bound(),
            Self::Compaction { .. } => {}
            Self::Notice { text, .. } => {
                cut_end(text, MAX_NAME);
            }
            Self::Preparation { output, .. } => {
                middle_counted(&mut output.text, &mut output.left_out, MAX_OUTPUT);
            }
            Self::Hidden { name } => {
                name.retain(|c| c.is_ascii_alphanumeric() || "_./-".contains(c));
                name.truncate(MAX_HIDDEN_NAME);
            }
        }
    }

    /// Adds streamed text and stays within the limit: the start stays, the end moves. `false`
    /// for a kind that has no text to add to.
    pub fn append(&mut self, more: &str) -> bool {
        match self {
            Self::Answer { text, .. } | Self::Thinking { text } | Self::Plan { text, .. } => {
                text.push_str(more);
                bound_middle(text, MAX_TEXT);
            }
            Self::Command { output, .. }
            | Self::Tool { output, .. }
            | Self::Preparation { output, .. } => {
                output.text.push_str(more);
                middle_counted(&mut output.text, &mut output.left_out, MAX_OUTPUT);
            }
            _ => return false,
        }
        if !more.is_empty()
            && let Self::Plan { steps, .. } = self
        {
            *steps = None;
        }
        true
    }

    /// Changes the status of a kind that has one. The text stays.
    pub fn end(&mut self, end: ItemStatus) {
        if matches!(
            end,
            ItemStatus::Failed | ItemStatus::Stopped | ItemStatus::Refused
        ) && let Self::Plan { steps, .. } = self
        {
            *steps = None;
        }
        if let Self::Command { status, .. }
        | Self::Files { status, .. }
        | Self::Tool { status, .. }
        | Self::Compaction { status }
        | Self::Preparation { status, .. } = self
        {
            *status = end;
        }
    }
}

fn bound_middle(text: &mut String, limit: usize) {
    *text = middle(std::mem::take(text), limit).0;
}

pub(super) struct BoundFiles {
    pub dropped: u32,
    /// A path or a diff is not all there, now or since before.
    pub cut: bool,
}

pub(super) fn bound_files(files: &mut Vec<ChatFile>) -> BoundFiles {
    let dropped = files.len().saturating_sub(MAX_FILES);
    files.truncate(MAX_FILES);
    let mut cut = false;
    let mut total = 0;
    for file in files {
        cut |= cut_end(&mut file.path, MAX_NAME);
        if let ChatFileChange::Move { to } = &mut file.change {
            cut |= cut_end(to, MAX_NAME);
        }
        middle_counted(&mut file.diff, &mut file.left_out, MAX_DIFF);
        // Once one does not fit, the later ones are emptied too.
        total += file.diff.len();
        if total > MAX_DIFFS {
            // The mark of an earlier cut was not part of the tool's text.
            let mark = if file.left_out > 0 { MARK.len() } else { 0 };
            file.left_out += file.diff.len().saturating_sub(mark) as u64;
            file.diff = String::new();
        }
        cut |= file.left_out > 0;
    }
    BoundFiles {
        dropped: u32::try_from(dropped).unwrap_or(u32::MAX),
        cut,
    }
}
