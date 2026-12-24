//! What is asked after lines were lost, or after a command of an extension, and what follows
//! from the answers.

use super::turn::{Runs, Taken};
use super::{Phase, Session, State};
use crate::adapter::rpc::left::Left;
use crate::adapter::rpc::pipe::{After, Pipe, Why};
use crate::adapter::rpc::settings::ToolState;
use crate::adapter::rpc::talk::Talk;
use crate::adapter::rpc::wire::{Line, odd};
use crate::adapter::{Event, Input, Step, TurnBy, TurnEnd};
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

impl Runs {
    /// What follows the end of a turn: forgets its prompt, asks for the numbers, opens the next
    /// turn when omp runs already.
    pub fn after(&mut self, step: &mut Step, pipe: &mut Pipe, talk: &mut Talk) {
        self.prompt = None;
        pipe.ask(step, Why::Stats, "get_session_stats", json!({}));
        if self.running {
            self.next(step, talk);
        }
    }

    /// A run whose `agent_start` was lost.
    pub fn missed(&mut self, step: &mut Step, pipe: &mut Pipe, talk: &mut Talk) {
        self.running = true;
        if self.waiting.is_empty() {
            // A prompt written after the question about the lost lines did not start this run.
            let below = pipe.lost_state().unwrap_or_else(|| pipe.heard());
            let prompt = |why: &Why| matches!(why, Why::Prompt { .. });
            let number = pipe.oldest(prompt).map(|(number, _)| number);
            if let Some(number) = number.filter(|number| *number < below)
                && let Some(Why::Prompt { instruction, .. }) = pipe.give_up(prompt)
            {
                self.waiting.push(Taken {
                    number,
                    instruction,
                });
            }
        }
        // A steer that omp has not answered may be what started it, so it is the user's.
        if self.waiting.is_empty() && pipe.waits(|why| matches!(why, Why::Steer { .. })) {
            self.prompt = None;
            talk.start(step, TurnBy::User, false, None);
        } else {
            self.next(step, talk);
        }
    }

    /// omp has nothing left: what still waits ended in lines that were lost.
    pub fn idle(&mut self, step: &mut Step) {
        self.prompt = None;
        for taken in std::mem::take(&mut self.waiting) {
            if self.told.remove(&taken.instruction).is_some() {
                let instruction = taken.instruction;
                step.events.push(Event::Finished { instruction });
            }
        }
        // One that was said to be in a turn has ended with it.
        for (instruction, between) in std::mem::take(&mut self.told) {
            if between {
                step.events.push(Event::Finished { instruction });
            }
        }
    }
}

impl Session {
    fn ask_state(&mut self, step: &mut Step, after: After) {
        let why = Why::State { after };
        self.0.pipe.ask(step, why, "get_state", json!({}));
    }

    /// Leaves when the answer is about another conversation than the one that was opened.
    pub(super) fn moved(&mut self, step: &mut Step, line: &Line<'_>) -> bool {
        let said = line.read::<Answered>().data.session_id;
        if said.is_empty() || said == self.0.session {
            return false;
        }
        let State {
            talk,
            dialogs,
            jobs,
            ..
        } = &mut self.0;
        jobs.close(step);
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

    pub(super) fn lost(&mut self, step: &mut Step) {
        self.0.talk.handed.lost();
        if self.0.phase == Phase::Opened {
            self.ask_state(step, After::Lost);
        }
    }

    /// `session_settled` while something of ours is still open: lines were lost. It ends
    /// nothing by itself, as it also comes in the middle of a later run.
    pub(super) fn settled(&mut self, step: &mut Step) {
        let open = self.0.talk.turn.as_ref().is_some_and(|turn| !turn.quiet);
        if open || !self.0.runs.waiting.is_empty() {
            self.ask_state(step, After::Lost);
        }
    }

    /// Before a line of an open conversation is read: whether it shows a run whose start was lost.
    pub(super) fn before(&mut self, step: &mut Step, line: &Line<'_>) {
        let started = line.kind == "agent_start";
        if started {
            // The answer must not end the turn of this run.
            self.0.pipe.give_up(|why| *why == Why::LastText);
        }
        let talk = &self.0.talk;
        // The response of a prompt that was sent before lines were lost may be among them.
        let unheard = started && talk.turn.is_none() && self.0.pipe.lost_state().is_some();
        if unheard || talk.headless(line) {
            self.missed(step);
        }
    }

    fn missed(&mut self, step: &mut Step) {
        let State {
            talk,
            dialogs,
            pipe,
            runs,
            ..
        } = &mut self.0;
        runs.missed(step, pipe, talk);
        if let Some(turn) = &talk.turn {
            dialogs.found(&turn.id);
        }
    }

    /// Lines were lost, and this is what omp does now.
    pub(super) fn found(&mut self, step: &mut Step, state: &ToolState) {
        self.0.runs.running = state.is_streaming;
        let runs_on = state.is_streaming || state.is_compacting;
        // Once it has said that it is not settled, `session_settled` is to come.
        let unsettled = !state.is_settled && !state.has_pending_async_work;
        let State {
            talk,
            dialogs,
            pipe,
            runs,
            ..
        } = &mut self.0;
        match &talk.turn {
            None if state.is_streaming => self.missed(step),
            None if state.is_settled => runs.idle(step),
            None => {}
            Some(_) if runs_on || unsettled => {}
            Some(turn) if turn.quiet => {
                dialogs.close(step, &turn.id);
                pipe.give_up(|why| *why == Why::Compact);
                runs.over(step, pipe, talk, TurnEnd::Quiet);
            }
            Some(_) if !pipe.waits(|why| *why == Why::LastText) => {
                let (why, name) = (Why::LastText, "get_last_assistant_text");
                pipe.ask(step, why, name, json!({}));
            }
            Some(_) => {}
        }
    }

    /// The response of `get_last_assistant_text`, asked for a turn that had ended unheard.
    pub(super) fn last_said(&mut self, step: &mut Step, line: &Line<'_>, success: bool) {
        let State {
            talk,
            dialogs,
            pipe,
            runs,
            jobs,
            ..
        } = &mut self.0;
        let Some(turn) = &talk.turn else {
            return;
        };
        // A turn with an item that stays open cannot end as `Quiet`.
        let kept = jobs.holds(&turn.id);
        // No `Quiet` end over an open request.
        if !turn.stopping && !kept && talk.outcome() == TurnEnd::Completed {
            dialogs.close(step, &turn.id);
        }
        let last = success.then(|| line.read::<Answered>().data.text).flatten();
        // Nothing stands in the queue of an omp that rests.
        talk.recover(step, last.as_deref(), true, kept);
        runs.after(step, pipe, talk);
    }

    /// No line is read or written any more.
    pub(super) fn after_leaving(&mut self, step: &mut Step, input: Input<'_>) {
        match input {
            Input::Do(command) => Left::refuse(step, command),
            // What did not arrive is still said, and nothing is written again.
            Input::NotWritten(id) => {
                let mut unsent = Step::default();
                self.0.pipe.not_written(id, &mut unsent);
                self.of_open_requests(&mut unsent.events);
                step.events = unsent.events;
            }
            Input::Wake => {
                if let Some(left) = &mut self.0.left {
                    left.woke(step);
                }
            }
            Input::Ended { .. } => self.0.left = Some(Left::Stopped),
            _ => {}
        }
    }
}
