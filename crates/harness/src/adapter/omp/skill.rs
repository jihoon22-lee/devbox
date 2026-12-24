//! Skills. omp has no `user` message for one: it says the text of the skill in a message of its
//! own, and the text that was sent is in it.

use super::{Session, State};
use crate::adapter::rpc::wire::{Line, odd, said};
use crate::adapter::{Event, Step};
use crate::model::text::sha256_hex;
use serde::{Deserialize, Serialize};

/// What makes omp look for a skill, anywhere in a text.
const MARK: &str = "/skill:";

/// At most this many are remembered: one that omp never ran stays in the list.
const MAX_SKILLS: usize = 32;

/// And of each, at most this many of the names it says.
const MAX_NAMES: usize = 4;

/// Instructions that may be skills and whose text omp has not said, the oldest first.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Skills(Vec<Skill>);

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Skill {
    instruction: String,
    /// The SHA-256 of the text as it was sent.
    sent: String,
    /// The names after each [`MARK`] of it.
    names: Vec<String>,
    /// The number of the command, 0 until omp answers it: one that was never written has none.
    number: u64,
}

fn names(text: &str) -> Vec<String> {
    let of_a_name = |c: char| c.is_alphanumeric() || "-_".contains(c);
    let after = text.split(MARK).skip(1);
    let named = after.map(|rest| rest.split(|c| !of_a_name(c)).next().unwrap_or_default());
    named.take(MAX_NAMES).map(str::to_owned).collect()
}

impl Skills {
    /// Remembers an instruction by its text, which is all that omp says again of a skill.
    pub fn sent(&mut self, instruction: &str, text: &str) {
        if !text.contains(MARK) {
            return;
        }
        let excess = self.0.len().saturating_sub(MAX_SKILLS - 1);
        self.0.drain(..excess);
        self.0.push(Skill {
            instruction: instruction.to_owned(),
            sent: sha256_hex(text.as_bytes()),
            names: names(text),
            number: 0,
        });
    }

    /// The response of its command. One that omp turned down or did without a run gets no
    /// message and maybe no `prompt_result`.
    pub fn answered(&mut self, instruction: &str, number: u64, runs: bool) {
        if !runs {
            return self.forget(instruction);
        }
        let mut skills = self.0.iter_mut();
        if let Some(skill) = skills.find(|skill| skill.instruction == instruction) {
            skill.number = number;
        }
    }

    /// The run of this command is over: a later skill of the same text is another one.
    pub fn over(&mut self, number: u64) {
        self.0.retain(|skill| skill.number != number);
    }

    fn forget(&mut self, instruction: &str) {
        self.0.retain(|skill| skill.instruction != instruction);
    }

    /// omp said the text as the user's: it was no skill.
    pub(super) fn said(&mut self, text: &str) {
        let sent = sha256_hex(text.as_bytes());
        if let Some(at) = self.0.iter().position(|skill| skill.sent == sent) {
            self.0.remove(at);
        }
    }

    /// The oldest answered one that `fits`, of those `among` names.
    fn oldest(
        &self,
        among: impl Fn(&str) -> bool,
        fits: impl Fn(&Skill) -> bool,
    ) -> Option<String> {
        let mut skills = self.0.iter();
        let found =
            skills.find(|skill| skill.number != 0 && among(&skill.instruction) && fits(skill));
        found.map(|skill| skill.instruction.clone())
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Started {
    #[serde(deserialize_with = "odd")]
    message: Message,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Message {
    #[serde(deserialize_with = "odd")]
    role: String,
    #[serde(deserialize_with = "odd")]
    custom_type: String,
    #[serde(deserialize_with = "said")]
    content: String,
    #[serde(deserialize_with = "odd")]
    details: Invocation,
}

/// `details` of the message of a skill.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Invocation {
    #[serde(deserialize_with = "odd")]
    name: String,
    #[serde(deserialize_with = "odd")]
    prompt: String,
}

impl Session {
    /// A `message_start`: the message of a skill says that omp has the instruction.
    pub(super) fn skilled(&mut self, step: &mut Step, line: &Line<'_>) {
        let message = line.read::<Started>().message;
        if message.role == "user" {
            return self.0.runs.skills.said(&message.content);
        }
        if message.custom_type != "skill-prompt" {
            return;
        }
        let Invocation { name, prompt } = message.details;
        let State {
            talk, runs, pipe, ..
        } = &mut self.0;
        // The one that opened the turn, or is held to have.
        let held = || runs.held.as_ref().map(|held| held.instruction.clone());
        let first = talk.turn.as_ref().and_then(|turn| turn.first.clone());
        let first = first.or_else(held);
        let opened = |instruction: &str| first.as_deref() == Some(instruction);
        let waits = |instruction: &str| {
            runs.waiting.iter().any(|t| t.instruction == instruction)
                && !runs.told.contains_key(instruction)
        };
        let sent = sha256_hex(prompt.as_bytes());
        let same = |skill: &Skill| skill.sent == sent;
        // An extension or a masked secret can have changed the text.
        let named = |skill: &Skill| skill.names.contains(&name);
        let instruction = if let Some(found) = runs.skills.oldest(opened, same) {
            found
        } else if let Some(steer) = talk.handed.said(&prompt) {
            steer
        } else if let Some(found) = runs
            .skills
            .oldest(waits, same)
            .or_else(|| runs.skills.oldest(opened, named))
            .or_else(|| runs.skills.oldest(waits, named))
        {
            found
        } else {
            return;
        };
        if let Some(turn) = talk.turn.as_mut().filter(|_| opened(&instruction)) {
            turn.first = None;
        } else if waits(&instruction) {
            // It went into a run of another: its `prompt_result` says only that it is over.
            runs.told.insert(instruction.clone(), false);
        }
        runs.skills.forget(&instruction);
        runs.shown(pipe, &instruction);
        step.events.push(Event::Accepted { instruction });
    }
}
