//! What is asked after lines were lost, or after a command of an extension, and what follows
//! from the answers.

use super::turn::Messaged;
use super::{Phase, Session, State};
use crate::adapter::rpc::left::Left;
use crate::adapter::rpc::pipe::{After, Why};
use crate::adapter::rpc::settings::ToolState;
use crate::adapter::rpc::wire::{Line, odd};
use crate::adapter::{Event, Step, TurnBy, TurnEnd};
use crate::model::text::sha256_hex;
use serde::{Deserialize, Serialize};
use serde_json::json;

/// The instruction that seems to have started the turn whose start was lost.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Held {
    /// Of its `prompt`.
    pub number: u64,
    pub instruction: String,
    /// Of its text.
    pub hash: String,
}

/// What a response says of the conversation, or of its last answer.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Answered {
    #[serde(deserialize_with = "odd")]
    command: String,
    #[serde(deserialize_with = "odd")]
    data: Said,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Said {
    #[serde(deserialize_with = "odd")]
    session_id: String,
    #[serde(deserialize_with = "odd")]
    text: Option<String>,
}

impl Session {
    pub(super) fn ask_state(&mut self, step: &mut Step, after: After) {
        let why = Why::State { after };
        self.0.pipe.ask(step, why, "get_state", json!({}));
    }

    /// Only a successful answer to the specific post-command query can release it.
    pub(super) fn moved(
        &mut self,
        step: &mut Step,
        line: &Line<'_>,
        success: bool,
        expected: &str,
    ) -> bool {
        let said = line.read::<Answered>().data.session_id;
        let number = self.0.pipe.heard();
        let pending = self.0.pipe.checks.waits(number);
        if success && !said.is_empty() && said != self.0.session {
            self.leave(step, crate::adapter::rpc::left::MOVED);
            return true;
        }
        if pending {
            if !success || said.is_empty() || line.read::<Answered>().command != expected {
                self.leave(step, crate::adapter::rpc::check::UNKNOWN);
                return true;
            }
            self.0.pipe.checks.confirm(step, number);
            if step
                .events
                .iter()
                .any(|event| matches!(event, Event::Finished { .. }))
            {
                self.0.dialogs.handled(step);
            }
        }
        false
    }

    pub(super) fn leave(&mut self, step: &mut Step, message: &str) {
        let State {
            talk,
            dialogs,
            pipe,
            ..
        } = &mut self.0;
        self.0.left = Some(Left::leave(step, talk, dialogs, &mut pipe.checks, message));
    }

    pub(super) fn handled(&mut self, step: &mut Step, instruction: String) {
        self.0.pipe.verify_command(step, instruction);
    }

    /// Lines are missing here.
    pub(super) fn distrust(&mut self, step: &mut Step) {
        // Nothing was given to Pi before it was open, and its first state says what runs.
        if self.0.phase == Phase::Opened {
            self.0.talk.handed.lost();
            self.ask_state(step, After::Lost);
        }
    }

    /// A line that could not be read. A program that Pi runs may write many of them.
    pub(super) fn unread(&mut self, step: &mut Step, line: &[u8]) {
        self.0.pipe.broken(line);
        if self.0.pipe.asks_enough() {
            self.0.talk.handed.lost();
        } else {
            self.distrust(step);
        }
    }

    /// Lines were lost, and this is what Pi does now.
    pub(super) fn found(&mut self, step: &mut Step, state: &ToolState) {
        let talk = &mut self.0.talk;
        match &mut talk.turn {
            None if state.is_streaming => {
                let below = self.0.pipe.heard();
                self.begun_unseen(step, below);
            }
            None => {}
            Some(_) if state.is_streaming || state.is_compacting => {}
            // Pi has not been recorded between "started" and `agent_start`, so whether it says
            // it streams there is not known: ask once more.
            Some(turn) if turn.unstarted => {
                turn.unstarted = false;
                self.ask_state(step, After::Lost);
            }
            Some(turn) if turn.quiet => {
                let how = if turn.stopping {
                    TurnEnd::Interrupted
                } else {
                    TurnEnd::Quiet
                };
                self.0.dialogs.close(step, &turn.id);
                self.0.pipe.give_up(|why| *why == Why::Compact);
                talk.end(step, how);
                self.0.pipe.verify_end(step);
            }
            Some(_) if !self.0.pipe.waits(|why| *why == Why::LastText) => {
                let (why, name) = (Why::LastText, "get_last_assistant_text");
                self.0.pipe.ask(step, why, name, json!({}));
            }
            Some(_) => {}
        }
        // What is still in the queue of a run that is over stays there until it is taken out.
        let asked = self.0.pipe.waits(|why| *why == Why::Queue);
        if self.0.talk.turn.is_none() && self.0.talk.handed.any() && !asked {
            self.0.pipe.ask(step, Why::Queue, "clear_queue", json!({}));
        }
    }

    /// Opens the turn whose start was lost. Only a prompt with a number below `below` can have
    /// started it. The run may also be one of Pi's own that crossed it: its response can still
    /// come and turn it down, so until a line names it, it only waits.
    pub(super) fn begun_unseen(&mut self, step: &mut Step, below: u64) {
        let State {
            talk,
            dialogs,
            pipe,
            sent,
            held,
            ..
        } = &mut self.0;
        let prompt = |why: &Why| matches!(why, Why::Prompt { .. });
        let oldest = pipe.oldest(prompt).filter(|(number, _)| *number < below);
        if let Some((number, Why::Prompt { instruction, .. })) = oldest {
            let instruction = instruction.clone();
            talk.start(step, TurnBy::User, false, None);
            *held = Some(Held {
                number,
                instruction: instruction.clone(),
                hash: sent.remove(&number).unwrap_or_default(),
            });
            step.events.push(Event::Waiting { instruction });
        } else {
            let steered = |why: &Why| matches!(why, Why::Steer { .. });
            let by = if pipe.waits(steered) || talk.handed.any() {
                TurnBy::User
            } else {
                TurnBy::Tool
            };
            talk.start(step, by, false, None);
        }
        if let Some(turn) = &talk.turn {
            dialogs.found(&turn.id);
        }
    }

    /// A known steer takes its echo before a guess about the start of the run.
    pub(super) fn held_said(&mut self, step: &mut Step, line: &Line<'_>) -> bool {
        let Some(held) = &self.0.held else {
            return false;
        };
        let message = line.read::<Messaged>().message;
        if message.role != "user" {
            return false;
        }
        if let Some(instruction) = self.0.talk.handed.said(&message.content) {
            step.events.push(Event::Accepted { instruction });
            return true;
        }
        if sha256_hex(message.content.as_bytes()) != held.hash {
            return false;
        }
        if let Some(instruction) = self.let_go() {
            step.events.push(Event::Accepted { instruction });
        }
        true
    }

    /// The turn of the held instruction ends and nothing has named it.
    pub(super) fn unheld(&mut self, step: &mut Step) {
        let instruction = self.let_go();
        self.0.talk.unsure(step, instruction.into_iter().collect());
    }

    /// Gives the held instruction. Its response will say nothing any more.
    fn let_go(&mut self) -> Option<String> {
        let held = self.0.held.take()?;
        self.0.pipe.named(held.number);
        Some(held.instruction)
    }

    /// The response of `get_last_assistant_text`, asked for a turn that had ended unheard.
    pub(super) fn last_said(&mut self, step: &mut Step, line: &Line<'_>, success: bool) {
        let held = self.let_go();
        let State {
            talk,
            dialogs,
            pipe,
            ..
        } = &mut self.0;
        // So that one notice tells of all that is unsure here.
        if let Some(turn) = talk.turn.as_mut().filter(|_| held.is_some()) {
            turn.first = held;
        }
        let Some(turn) = &talk.turn else {
            return;
        };
        // No `Quiet` end over an open request.
        if !turn.stopping && talk.outcome() == TurnEnd::Completed {
            dialogs.close(step, &turn.id);
        }
        let last = success.then(|| line.read::<Answered>().data.text).flatten();
        talk.recover(step, last.as_deref(), false, false);
        pipe.verify_end(step);
        // The line that took a steer out of the queue may be among the lost ones.
        if talk.handed.any() && !pipe.waits(|why| *why == Why::Queue) {
            pipe.ask(step, Why::Queue, "clear_queue", json!({}));
        }
    }
}
