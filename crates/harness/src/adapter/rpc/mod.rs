//! What the adapters of Pi and Oh My Pi share of their line protocol. Only they use it.

pub mod asked;
pub mod dialogs;
pub mod fail;
pub mod folder;
pub mod grown;
pub mod handed;
pub mod items;
pub mod left;
pub mod lists;
pub mod pipe;
pub mod probe;
pub mod settings;
pub mod talk;
pub mod wire;

#[cfg(test)]
pub(in crate::adapter) mod replay;
#[cfg(test)]
mod tests;

use crate::adapter::{ChatContent, Open, OpenFailure};
use crate::model::text::{clean, cut_end, visible};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const MAX_MESSAGE: usize = 4 * 1024;
/// How much of its standard error explains why the tool could not open.
const MAX_STDERR: usize = 4 * 1024;

/// A tool's text for a message of ours: cleaned, at most 4 KiB.
pub fn message(text: &str) -> String {
    let mut text = clean(text);
    cut_end(&mut text, MAX_MESSAGE);
    text
}

/// What is sent for an instruction: the text as it is, or "/name args" without a trailing blank.
pub fn text(content: &ChatContent) -> String {
    match content {
        ChatContent::Text { text } => text.clone(),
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
}
