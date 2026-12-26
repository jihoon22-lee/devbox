//! What the adapters of Pi and Oh My Pi share of their line protocol. Only they use it.

pub mod asked;
pub mod check;
pub mod dialogs;
pub mod fail;
pub mod folder;
pub mod grown;
pub mod handed;
pub mod items;
pub mod left;
pub mod lists;
pub mod overrides;
pub mod pipe;
pub mod probe;
pub mod settings;
pub mod talk;
pub mod wire;

#[cfg(test)]
pub(in crate::adapter) mod replay;
#[cfg(test)]
mod tests;

use crate::adapter::checkout::{Seen, seen};
use crate::adapter::{ChatContent, Conversation, Event, Kept, Open, OpenFailure, Step};
use crate::model::text::{clean, cut_end, visible};
use pipe::{Pipe, Why};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::PathBuf;
use talk::Talk;

const MAX_MESSAGE: usize = 4 * 1024;
/// How much of its standard error explains why the tool could not open.
const MAX_STDERR: usize = 4 * 1024;
const CUT: &str = "\n(너무 길어 앞부분만 보입니다.)";

/// A tool's text for a message of ours: cleaned, at most 4 KiB.
pub fn message(text: &str) -> String {
    let mut text = clean(text);
    cut_end(&mut text, MAX_MESSAGE);
    text
}

/// The same for a notice, which also says that it was cut.
pub fn notice(text: &str) -> String {
    let mut text = clean(text);
    if text.len() > MAX_MESSAGE {
        cut_end(&mut text, MAX_MESSAGE - CUT.len());
        text += CUT;
    }
    text
}

/// The name, without "/", of an instruction sent as a command.
pub fn command(content: &ChatContent) -> Option<String> {
    match content {
        ChatContent::Command { name, .. } => Some(name.clone()),
        ChatContent::Text { .. } => None,
    }
}

/// How an instruction ends that the tool answered with an error. `busy` is what it says when a
/// run it started by itself crossed the instruction. That is not the user's mistake, so the
/// instruction goes back to the queue instead of being refused.
pub fn turned_down(instruction: String, error: &str, busy: &[&str]) -> Event {
    if busy.iter().any(|busy| error.contains(busy)) {
        Event::Returned { instruction }
    } else {
        Event::Refused {
            instruction,
            message: message(error),
        }
    }
}

/// Asked only between turns, where it is certain to stop nothing: Pi ends a run to compact.
pub fn compact(step: &mut Step, pipe: &mut Pipe, talk: &Talk) {
    if talk.turn.is_some() {
        step.events.push(Event::CompactFailed {
            message: String::new(),
        });
        return;
    }
    pipe.ask(step, Why::Compact, "compact", json!({}));
}

/// What is sent for an instruction: the text as it is, or "/name args" without a trailing blank.
pub fn text(content: &ChatContent) -> String {
    match content {
        ChatContent::Text { text, .. } => text.clone(),
        ChatContent::Command { name, args } => format!("/{name} {args}").trim_end().to_owned(),
    }
}

/// The last 4 KiB of the standard error, kept while the tool is opening.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Complaint(String);

impl Complaint {
    pub fn push(&mut self, line: &[u8]) {
        let kept = &mut self.0;
        kept.push_str(&String::from_utf8_lossy(line));
        kept.push('\n');
        let over = kept.len().saturating_sub(MAX_STDERR);
        kept.drain(..kept.ceil_char_boundary(over));
    }

    pub fn text(&self) -> String {
        message(self.0.trim_end())
    }
}

/// What `Conversation.id` holds, as JSON with the fields in this order. `folder` is the work
/// folder it was made in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub id: String,
    pub file: PathBuf,
    pub folder: PathBuf,
}

impl Record {
    /// The conversation `open` names, `None` for a new one. An error is one that must not be
    /// opened.
    pub fn of(open: &Open) -> Result<Option<Record>, OpenFailure> {
        let Some(conversation) = &open.conversation else {
            return Ok(None);
        };
        let record: Record =
            serde_json::from_str(&conversation.id).map_err(|_| OpenFailure::Gone)?;
        // Both tools work in the folder the record names, which the user did not answer about.
        if record.folder != open.folder {
            let folder = visible(&record.folder.to_string_lossy());
            return Err(OpenFailure::Tool {
                message: format!(
                    "이 대화는 다른 폴더({folder})에서 시작해 여기서 다시 열 수 없습니다. 그 폴더에서 터미널을 열어 이어 가세요."
                ),
            });
        }
        Ok(Some(record))
    }

    /// What [`crate::adapter::Tool::kept`] means.
    pub fn kept(conversation: &Conversation) -> Kept {
        let Ok(record) = serde_json::from_str::<Record>(&conversation.id) else {
            return Kept::Unknown;
        };
        match seen(&record.file) {
            Ok(Seen::There) => Kept::Yes(Some(record.file)),
            Ok(Seen::Absent) => Kept::Gone,
            Ok(Seen::Unsure) | Err(_) => Kept::Unknown,
        }
    }

    /// The terminal program takes the ID in the record.
    pub fn cli_id(conversation: &Conversation) -> Option<String> {
        let record: Record = serde_json::from_str(&conversation.id).ok()?;
        Some(record.id)
    }

    /// Nobody knows the file of another conversation that the terminal went on to.
    pub fn from_cli(session: &str, stored: &Conversation) -> Option<Conversation> {
        (Self::cli_id(stored)? == session).then(|| stored.clone())
    }
}
