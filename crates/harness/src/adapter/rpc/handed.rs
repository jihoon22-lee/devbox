//! Steers the tool has and has not put into the conversation: which text of its own queue is
//! which. An extension may change a text on the way in and may queue texts of its own, and a
//! queued text comes into the conversation as it is. So they are paired when the queue grows.
//! Only the SHA-256 of a text is kept.

use crate::model::text::sha256_hex;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Steer {
    instruction: String,
    sent: String,
    confirmed: bool,
    /// The text of the tool's queue that is taken to be this one.
    queued: Option<String>,
    /// More unfamiliar texts arrived than there were steers to explain them.
    ambiguous: bool,
    /// The number of its command: a stop takes back only what was written before it.
    number: u64,
    /// Lines were lost while it was on its way: only a line that names it says where it went.
    lost: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Handed {
    /// The tool's queue as it last told it.
    queue: Vec<String>,
    steers: Vec<Steer>,
    /// Lines were lost since the queue was told: it may not be the tool's queue any more.
    stale: bool,
    /// Lines were lost since the queue was taken whole: a text that is not ours as it was sent
    /// is not guessed to be the next one.
    blind: bool,
}

fn hash(text: &str) -> String {
    sha256_hex(text.as_bytes())
}

impl Steer {
    fn guessed(&self) -> bool {
        self.queued.as_ref().is_some_and(|text| *text != self.sent)
    }
    fn uncertain(&self) -> bool {
        self.ambiguous || (!self.confirmed && self.guessed())
    }
}

impl Handed {
    pub fn sent(&mut self, instruction: &str, text: &str) {
        self.steers.push(Steer {
            instruction: instruction.to_owned(),
            sent: hash(text),
            confirmed: false,
            queued: None,
            ambiguous: false,
            number: 0,
            lost: false,
        });
    }

    pub fn numbered(&mut self, instruction: &str, number: u64) {
        for steer in &mut self.steers {
            if steer.instruction == instruction {
                steer.number = number;
            }
        }
    }

    /// The `steering` of a `queue_update`.
    pub fn queue(&mut self, texts: &[String]) {
        let queue: Vec<String> = texts.iter().map(|text| hash(text)).collect();
        if queue.starts_with(&self.queue) {
            for added in &queue[self.queue.len()..] {
                self.pair(added);
            }
        }
        self.queue = queue;
        self.stale = false;
    }

    pub fn stale(&self) -> bool {
        self.stale
    }

    pub fn lost(&mut self) {
        self.stale = true;
        self.blind = true;
        for steer in &mut self.steers {
            steer.lost = true;
        }
    }

    /// Lines were lost while something that is still here was on its way.
    pub fn doubted(&self) -> bool {
        self.steers.iter().any(|steer| steer.lost)
    }

    fn pair(&mut self, added: &String) {
        let steers = &self.steers;
        let unpaired_own = |steer: &Steer| steer.queued.is_none() && steer.sent == *added;
        // Then one of our own that was paired with another text before.
        let mispaired =
            |steer: &Steer| steer.sent == *added && steer.queued.as_ref() != Some(added);
        let at = steers
            .iter()
            .position(unpaired_own)
            .or_else(|| steers.iter().position(mispaired))
            .or_else(|| {
                let next = steers.iter().position(|steer| steer.queued.is_none());
                next.filter(|_| !self.blind)
            });
        let displaced = at.is_some_and(|at| self.steers[at].queued.is_some());
        if let Some(at) = at {
            let steer = &mut self.steers[at];
            steer.queued = Some(added.clone());
            steer.ambiguous = false;
        }
        if displaced || at.is_none() || self.steers.iter().filter(|s| s.guessed()).count() > 1 {
            // An extension may have inserted its own text before rewriting ours. Never
            // treat consumption or return of either candidate as evidence of delivery.
            for steer in &mut self.steers {
                if steer.guessed() {
                    steer.ambiguous = true;
                    steer.lost = true;
                }
            }
        }
    }

    /// Until the reply, an unfamiliar text may belong to an extension.
    pub fn confirm(&mut self, instruction: &str) {
        if let Some(s) = self
            .steers
            .iter_mut()
            .find(|s| s.instruction == instruction)
        {
            s.confirmed = true;
        }
    }

    /// The tool has said that it queued this one.
    pub fn stands(&self, instruction: &str) -> bool {
        self.steers
            .iter()
            .any(|steer| steer.instruction == instruction && steer.queued.is_some())
    }

    /// A message of the user. Takes it out when it is one of ours.
    pub fn said(&mut self, text: &str) -> Option<String> {
        let said = hash(text);
        let at = self.steers.iter().position(|steer| {
            !steer.ambiguous && *steer.queued.as_ref().unwrap_or(&steer.sent) == said
        })?;
        let steer = &mut self.steers[at];
        if !steer.confirmed && steer.sent != said {
            steer.ambiguous = true;
            return None;
        }
        Some(self.steers.remove(at).instruction)
    }

    /// False when it was never handed over or was already taken out.
    pub fn forget(&mut self, instruction: &str) -> bool {
        let before = self.steers.len();
        self.steers.retain(|steer| steer.instruction != instruction);
        self.steers.len() < before
    }

    /// The instructions of the texts the tool gave back, in their order.
    pub fn given_back(&mut self, texts: &[String]) -> Vec<String> {
        texts.iter().filter_map(|text| self.said(text)).collect()
    }

    /// The instructions that stood in the queue and left it without a word, no line lost.
    pub fn gone(&mut self) -> Vec<String> {
        self.taken(false)
    }

    /// Those that left it while lines were lost: where they went is not known.
    pub fn gone_unheard(&mut self) -> Vec<String> {
        self.taken(true)
    }

    fn taken(&mut self, lost: bool) -> Vec<String> {
        let queue = &self.queue;
        let mut gone = Vec::new();
        self.steers.retain(|steer| {
            let left = !steer.uncertain()
                && steer.lost == lost
                && (steer.queued.as_ref()).is_some_and(|queued| !queue.contains(queued));
            if left {
                gone.push(steer.instruction.clone());
            }
            !left
        });
        gone
    }

    /// A text of ours stands in the queue now.
    pub fn left(&self) -> bool {
        self.steers.iter().any(|steer| {
            steer
                .queued
                .as_ref()
                .is_some_and(|queued| self.queue.contains(queued))
        })
    }

    /// Neither arrival nor return can be inferred from an ambiguous pairing.
    pub fn ambiguous(&mut self, below: u64) -> Vec<String> {
        let mut ids = Vec::new();
        self.steers.retain(|s| {
            if s.uncertain() && s.number < below {
                ids.push(s.instruction.clone());
                false
            } else {
                true
            }
        });
        ids
    }

    /// Takes everything that stood in the tool's queue: nothing stands there any more.
    pub fn rest(&mut self) -> Vec<String> {
        self.queue.clear();
        self.blind = false;
        self.rest_before(u64::MAX)
    }

    /// What stood there of the commands below `number`: a stop leaves those written after it.
    pub fn rest_before(&mut self, number: u64) -> Vec<String> {
        let mut rest = Vec::new();
        self.steers.retain(|steer| {
            let stood = steer.queued.is_some() && steer.number < number;
            if stood {
                rest.push(steer.instruction.clone());
            }
            !stood
        });
        rest
    }

    /// An instruction was queued and has not been taken out.
    pub fn any(&self) -> bool {
        self.steers.iter().any(|steer| steer.queued.is_some())
    }
}
