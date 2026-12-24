//! What is asked after lines were lost, or after a command of an extension, and what follows
//! from the answers.

use super::{Phase, Session, State};
use crate::adapter::rpc::left::Left;
use crate::adapter::rpc::pipe::{After, Why};
use crate::adapter::rpc::settings::ToolState;
use crate::adapter::rpc::wire::{Line, odd};
use crate::adapter::{Event, Step, TurnBy, TurnEnd};
use serde::Deserialize;
use serde_json::json;

/// What a response says of the conversation, or of its last answer.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Answered {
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

    /// Leaves when the answer is about another conversation than the one that was opened.
    pub(super) fn moved(&mut self, step: &mut Step, line: &Line<'_>) -> bool {
        let said = line.read::<Answered>().data.session_id;
        if said.is_empty() || said == self.0.session {
            return false;
        }
        let State { talk, dialogs, .. } = &mut self.0;
        self.0.left = Some(Left::leave(step, talk, dialogs));
        self.0.unfinished.clear();
        true
    }

    /// An instruction without a turn. It is finished once the state shows that the conversation
    /// is still ours, so that the next one does not go into another.
    pub(super) fn handled(&mut self, step: &mut Step, instruction: String) {
        self.0.unfinished.push(instruction);
        self.ask_state(step, After::Change);
    }

    /// A state of the open conversation: what waited for one is finished.
    pub(super) fn still_ours(&mut self, step: &mut Step) {
        if self.0.unfinished.is_empty() {
            return;
        }
        for instruction in std::mem::take(&mut self.0.unfinished) {
            step.events.push(Event::Finished { instruction });
        }
        self.0.dialogs.handled(step);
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
    /// started it.
    pub(super) fn begun_unseen(&mut self, step: &mut Step, below: u64) {
        let prompt = |why: &Why| matches!(why, Why::Prompt { .. });
        let asked = self.0.pipe.give_up_before(below, prompt);
        let steered = |why: &Why| matches!(why, Why::Steer { .. });
        let (by, first) = match asked {
            Some(Why::Prompt { instruction, .. }) => (TurnBy::User, Some(instruction)),
            _ if self.0.pipe.waits(steered) || self.0.talk.handed.any() => (TurnBy::User, None),
            _ => (TurnBy::Tool, None),
        };
        self.0.talk.start(step, by, false, first);
        if let Some(turn) = &self.0.talk.turn {
            self.0.dialogs.found(&turn.id);
        }
    }

    /// The response of `get_last_assistant_text`, asked for a turn that had ended unheard.
    pub(super) fn last_said(&mut self, step: &mut Step, line: &Line<'_>, success: bool) {
        let State {
            talk,
            dialogs,
            pipe,
            ..
        } = &mut self.0;
        let Some(turn) = &talk.turn else {
            return;
        };
        // No `Quiet` end over an open request.
        if !turn.stopping && talk.outcome() == TurnEnd::Completed {
            dialogs.close(step, &turn.id);
        }
        let last = success.then(|| line.read::<Answered>().data.text).flatten();
        talk.recover(step, last.as_deref(), false, false);
        pipe.ask(step, Why::Stats, "get_session_stats", json!({}));
        // The line that took a steer out of the queue may be among the lost ones.
        if talk.handed.any() && !pipe.waits(|why| *why == Why::Queue) {
            pipe.ask(step, Why::Queue, "clear_queue", json!({}));
        }
    }
}
