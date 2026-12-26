//! Numbers what the tool said and holds it until it is confirmed. No input or output here.

use crate::wire::Entry;
use std::collections::VecDeque;

pub const MAX_BODIES: usize = 32 * 1024 * 1024;
/// What an entry counts beside its body, so that empty lines are bounded too.
const EXTRA: usize = 128;

#[derive(Debug)]
pub struct Item {
    /// The number of the entry. For `Lost` the last number it stands for.
    pub seq: u64,
    pub at_ms: i64,
    pub entry: Entry,
    pub body: Vec<u8>,
}

impl Item {
    fn first(&self) -> u64 {
        match self.entry {
            Entry::Lost { from, .. } => from,
            _ => self.seq,
        }
    }

    fn cost(&self) -> usize {
        self.body.len() + EXTRA
    }
}

#[derive(Debug)]
pub struct Buffer {
    /// The older part, which eviction has gone over: `Lost` and what is never dropped.
    kept: VecDeque<Item>,
    rest: VecDeque<Item>,
    limit: usize,
    used: usize,
    next_seq: u64,
    acked: u64,
}

impl Default for Buffer {
    fn default() -> Self {
        Self::with_limit(MAX_BODIES)
    }
}

impl Buffer {
    pub(super) fn with_limit(limit: usize) -> Self {
        Self {
            limit,
            kept: VecDeque::new(),
            rest: VecDeque::new(),
            used: 0,
            next_seq: 1,
            acked: 0,
        }
    }

    pub fn push(&mut self, at_ms: i64, entry: Entry, body: Vec<u8>) -> u64 {
        let seq = self.next_seq;
        self.next_seq += 1;
        let item = Item {
            seq,
            at_ms,
            entry,
            body,
        };
        self.used += item.cost();
        self.rest.push_back(item);
        seq
    }

    /// Whether the tool's output has to wait while somebody is there to confirm.
    pub fn full(&self) -> bool {
        self.used >= self.limit
    }

    /// Drops the oldest lines numbered up to `up_to` until the buffer has room again. Each entry is
    /// gone over once.
    pub fn evict(&mut self, up_to: u64) {
        while self.full() && self.rest.front().is_some_and(|item| item.seq <= up_to) {
            let Some(mut item) = self.rest.pop_front() else {
                break;
            };
            if !matches!(item.entry, Entry::Out | Entry::Err | Entry::Prep) {
                self.kept.push_back(item);
                continue;
            }
            self.used -= item.cost();
            if let Some(last) = self.kept.back_mut()
                && let Entry::Lost { to, .. } = &mut last.entry
            {
                *to = item.seq;
                last.seq = item.seq;
                continue;
            }
            item.entry = Entry::Lost {
                from: item.seq,
                to: item.seq,
            };
            item.body = Vec::new();
            self.used += item.cost();
            self.kept.push_back(item);
        }
    }

    /// Forgets everything up to `seq`. A number that was never given counts as the last one.
    pub fn ack(&mut self, seq: u64) {
        let seq = seq.min(self.next_seq - 1);
        self.acked = self.acked.max(seq);
        for queue in [&mut self.kept, &mut self.rest] {
            while let Some(item) = queue.front_mut() {
                if item.seq <= seq {
                    self.used -= item.cost();
                    queue.pop_front();
                    continue;
                }
                if let Entry::Lost { from, .. } = &mut item.entry {
                    *from = (*from).max(seq + 1);
                }
                break;
            }
        }
    }

    pub fn acked(&self) -> u64 {
        self.acked
    }

    /// The first number the oldest entry stands for.
    pub fn first_seq(&self) -> u64 {
        let oldest = self.kept.front().or_else(|| self.rest.front());
        oldest.map_or(self.next_seq, Item::first)
    }

    pub fn next_seq(&self) -> u64 {
        self.next_seq
    }

    pub fn len(&self) -> usize {
        self.kept.len() + self.rest.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The oldest entry with a number above `seq`.
    pub fn after(&self, seq: u64) -> Option<&Item> {
        [&self.kept, &self.rest]
            .into_iter()
            .find_map(|queue| queue.get(queue.partition_point(|item| item.seq <= seq)))
    }
}
