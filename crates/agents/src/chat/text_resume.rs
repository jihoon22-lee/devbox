//! Boundaries of the most recent consecutive appends, in UTF-8 bytes.
//! Neither the old text nor a second copy of a large answer is needed. A
//! complete body write starts a new series at its own database change.
use super::{
    model::{ResumeText, TimelineItem},
    store::ItemRow,
};
use devbox_harness::model::ChatItemBody;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use uuid::Uuid;

const PIECES: usize = 64;

/// A missing or incompatible optimization must not hide readable history.
pub(super) fn read_tail<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<TextTail>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Stored {
        Known(TextTail),
        Older(serde::de::IgnoredAny),
    }
    Ok(match Stored::deserialize(d)? {
        Stored::Known(tail) => Some(tail),
        Stored::Older(_) => None,
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct TextTail {
    origin: u64,
    through: u32,
    bytes: usize,
    sizes: VecDeque<u32>,
}

fn plain(body: &mut ChatItemBody) -> Option<&mut String> {
    match body {
        ChatItemBody::Answer { text, .. }
        | ChatItemBody::Plan { text, steps: None }
        | ChatItemBody::Thinking { text } => Some(text),
        _ => None,
    }
}

impl TextTail {
    fn new(origin: u64, through: u32, bytes: usize) -> Self {
        Self {
            origin,
            through,
            bytes,
            sizes: VecDeque::new(),
        }
    }

    fn valid(&self, part: u32, bytes: usize) -> bool {
        self.through == part && self.bytes == bytes && self.sizes.len() <= PIECES
    }

    fn suffix<'a>(&self, from: u32, text: &'a str) -> Option<&'a str> {
        let count = self.through.checked_sub(from)? as usize;
        if count > self.sizes.len() {
            return None;
        }
        let start = self
            .sizes
            .iter()
            .rev()
            .take(count)
            .try_fold(text.len(), |at, n| at.checked_sub(*n as usize))?;
        text.get(start..)
    }
}

/// Used for both committed and still live appends. An old or unreadable
/// boundary never makes the new body unreadable, it forces a full snapshot.
pub(super) fn append(row: &mut ItemRow, pieces: Vec<(u32, String)>) -> bool {
    let stored = &mut row.stored;
    let mut part = stored.part;
    let mut tail = plain(&mut stored.item).map(|text| {
        stored
            .tail
            .take()
            .filter(|t| t.valid(part, text.len()))
            .unwrap_or_else(|| TextTail::new(row.change, part, text.len()))
    });
    let mut added = String::new();
    for (number, piece) in pieces {
        if number <= part {
            continue;
        }
        if number != part + 1 {
            tail = None;
        }
        if let Some(t) = &mut tail {
            if t.sizes.len() == PIECES {
                t.sizes.pop_front();
            }
            t.sizes.push_back(piece.len() as u32);
            t.through = number;
            t.bytes += piece.len();
        }
        part = number;
        added.push_str(&piece);
    }
    if part == stored.part {
        stored.tail = tail;
        return false;
    }
    // Each row is read for a single batch. A short suffix needn't double
    // the capacity of a large answer just before it is saved or projected.
    if let Some(text) = plain(&mut stored.item) {
        text.reserve_exact(added.len());
    }
    if !stored.item.append(&added) {
        return false;
    }
    stored.part = part;
    // Removing the middle at the text limit invalidates every old prefix.
    stored.tail =
        tail.filter(|t| plain(&mut stored.item).is_some_and(|text| t.bytes == text.len()));
    true
}

pub(super) struct Stream<'a> {
    pub id: &'a str,
    pub epoch: Uuid,
    pub generation: u32,
}

pub(super) fn origin(row: &ItemRow) -> Option<u64> {
    let text = match &row.stored.item {
        ChatItemBody::Answer { text, .. }
        | ChatItemBody::Plan { text, steps: None }
        | ChatItemBody::Thinking { text } => text,
        _ => return None,
    };
    Some(
        row.stored
            .tail
            .as_ref()
            .filter(|tail| tail.valid(row.stored.part, text.len()))
            .map_or(row.change, |tail| tail.origin),
    )
}

impl Stream<'_> {
    pub fn continuation(&self, position: u64, origin: u64) -> String {
        format!(
            "{}:{}:{}:{position}:{origin}",
            self.epoch, self.id, self.generation
        )
    }

    /// Live notices use the last committed series until the next write.
    /// A gap or a cut can keep that identity, never its prefix proof.
    pub fn project(
        &self,
        item: &mut TimelineItem,
        origin: u64,
        tail: Option<TextTail>,
        joined: bool,
        resume: Option<&ResumeText>,
    ) -> bool {
        if !item.open {
            return false;
        }
        let Some(text) = plain(&mut item.body) else {
            return false;
        };
        let tail = match tail {
            Some(t) if t.valid(item.part, text.len()) => t,
            _ if !joined => TextTail::new(origin, item.part, text.len()),
            _ => {
                item.continuation = Some(self.continuation(item.position, origin));
                return false;
            }
        };
        let cursor = self.continuation(item.position, tail.origin);
        let suffix = resume
            .filter(|r| r.position == item.position && r.continuation == cursor)
            .and_then(|r| {
                tail.suffix(r.part, text)
                    .filter(|suffix| text.len() - suffix.len() == r.bytes as usize)
                    .map(|suffix| (r.part, suffix.to_owned()))
            });
        item.continuation = Some(cursor);
        if let Some((part, suffix)) = suffix {
            item.after_part = Some(part);
            *text = suffix;
            true
        } else {
            false
        }
    }
}
