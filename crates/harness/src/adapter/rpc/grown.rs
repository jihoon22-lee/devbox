//! An output the tool sends again and again as it grows: all of it, or only its end. Only
//! lengths and hashes of it are kept.

use crate::model::text::sha256_hex;
use serde::{Deserialize, Serialize};

/// How much before the last line feed is looked for when the start has moved.
const ANCHOR: usize = 256;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Grown {
    len: usize,
    hash: String,
    /// The bytes up to and with the last line feed, at most [`ANCHOR`] of them.
    anchor: String,
    anchor_len: usize,
    /// The bytes after that line feed.
    rest: usize,
}

#[derive(Debug, PartialEq)]
pub enum Change<'a> {
    Same,
    More(&'a str),
    /// What is new cannot be told: the text replaces what was shown.
    All,
}

impl Grown {
    pub fn step<'a>(&mut self, text: &'a str) -> Change<'a> {
        if text.is_empty() {
            return Change::Same;
        }
        let change = self.compare(text);
        self.keep(text.as_bytes());
        change
    }

    fn compare<'a>(&self, text: &'a str) -> Change<'a> {
        if self.len == 0 {
            return Change::More(text);
        }
        let bytes = text.as_bytes();
        let start = bytes.get(..self.len);
        if start.is_some_and(|start| sha256_hex(start) == self.hash) {
            return match &text[self.len..] {
                "" => Change::Same,
                more => Change::More(more),
            };
        }
        if self.anchor_len == 0 {
            return Change::All;
        }
        // From the end, so that repeated lines are not shown twice.
        let seen = (self.anchor_len..=bytes.len()).rev().find(|&end| {
            bytes[end - 1] == b'\n' && sha256_hex(&bytes[end - self.anchor_len..end]) == self.anchor
        });
        let Some(seen) = seen else {
            return Change::All;
        };
        let new = seen + self.rest;
        if new >= text.len() {
            Change::Same
        } else if text.is_char_boundary(new) {
            Change::More(&text[new..])
        } else {
            Change::All
        }
    }

    fn keep(&mut self, text: &[u8]) {
        let lines = text
            .iter()
            .rposition(|&byte| byte == b'\n')
            .map_or(0, |at| at + 1);
        self.len = text.len();
        self.hash = sha256_hex(text);
        self.anchor_len = lines.min(ANCHOR);
        self.anchor = sha256_hex(&text[lines - self.anchor_len..lines]);
        self.rest = text.len() - lines;
    }
}
