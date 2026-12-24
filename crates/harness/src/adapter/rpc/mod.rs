//! What the adapters of Pi and Oh My Pi share of their line protocol. Only they use it.

pub mod fail;
pub mod folder;
pub mod grown;
pub mod handed;
pub mod pipe;
pub mod settings;
pub mod wire;

#[cfg(test)]
mod tests;

use crate::model::text::{clean, cut_end};
use serde::{Deserialize, Serialize};

const MAX_MESSAGE: usize = 4 * 1024;
/// How much of its standard error explains why the tool could not open.
const MAX_STDERR: usize = 4 * 1024;

/// A tool's text for a message of ours: cleaned, at most 4 KiB.
pub fn message(text: &str) -> String {
    let mut text = clean(text);
    cut_end(&mut text, MAX_MESSAGE);
    text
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
