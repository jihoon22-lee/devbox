//! What is asked after lines were lost, or after a command of an extension, and what follows
//! from the answers.

use super::turn::{BUSY, Runs, Taken};
use super::{Phase, Session, State};
use crate::adapter::rpc::left::Left;
use crate::adapter::rpc::pipe::{After, Pipe, Why};
use crate::adapter::rpc::settings::ToolState;
use crate::adapter::rpc::talk::Talk;
use crate::adapter::rpc::turned_down;
use crate::adapter::rpc::wire::{Line, odd, said};
use crate::adapter::{Event, Input, Step, TurnBy, TurnEnd};
use crate::model::text::sha256_hex;
use serde::Deserialize;
use serde_json::json;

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

fn asked_for(why: &Why, instruction: &str) -> bool {
    matches!(why, Why::Prompt { instruction: of, .. } if of == instruction)
}

/// A `message_start`.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Messaged {
    #[serde(deserialize_with = "odd")]
    message: Message,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Message {
    #[serde(deserialize_with = "odd")]
    role: String,
    #[serde(deserialize_with = "said")]
    content: String,
}

impl Runs {
    /// What follows the end of a turn: forgets its prompt, asks for the numbers, opens the next
    /// turn when omp runs already.
    pub fn after(&mut self, step: &mut Step, pipe: &mut Pipe, talk: &mut Talk) {
        self.prompt = None;
        self.lossy = false;
        self.settle_doubt(pipe, talk);
        pipe.verify_end(step);
        if self.running {
            self.next(step, talk);
        }
    }

    /// A run whose `agent_start` was lost.
    pub fn missed(&mut self, step: &mut Step, pipe: &mut Pipe, talk: &mut Talk) {
        self.running = true;
        if self.waiting.is_empty() {
            // A prompt written after the question about the lost lines did not start this run.
            let asked = pipe.lost_state();
            let below = asked.unwrap_or_else(|| pipe.heard());
            let prompt = |why: &Why| matches!(why, Why::Prompt { .. });
            let oldest = pipe.oldest(prompt).filter(|(number, _)| *number < below);
            if let Some((number, Why::Prompt { instruction, .. })) = oldest {
                let instruction = instruction.clone();
                return self.hold(
                    step,
                    talk,
                    Taken {
                        number,
                        instruction,
                    },
                );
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

    /// Opens the turn that this instruction seems to have started. Its answer can still come
    /// and turn it down, so until then it only waits.
    pub(super) fn hold(&mut self, step: &mut Step, talk: &mut Talk, taken: Taken) {
        self.prompt = Some(taken.number);
        talk.start(step, TurnBy::User, false, None);
        let instruction = taken.instruction.clone();
        // Its command was written, or this would not be its turn: a skill may be its own.
        self.skills.answered(&instruction, taken.number, true);
        step.events.push(Event::Waiting { instruction });
        self.held = Some(taken);
    }

    /// Nothing from before a loss is left once omp is not running, nothing of ours waits or is
    /// unanswered, and no question about lost lines is open: messages say again what they did.
    fn settle_doubt(&mut self, pipe: &Pipe, talk: &Talk) {
        let steered = talk.handed.any() || talk.handed.doubted();
        let written = |why: &Why| matches!(why, Why::Prompt { .. } | Why::Steer { .. });
        let waits = !self.waiting.is_empty() || steered || pipe.waits(written);
        self.doubt &= self.running || waits || pipe.lost_state().is_some();
    }

    /// A line has shown that omp has this one: nothing more is held or waited for.
    pub fn shown(&mut self, pipe: &mut Pipe, instruction: &str) {
        if let Some(held) = self.held.take_if(|held| held.instruction == instruction) {
            pipe.give_up(|why| asked_for(why, &held.instruction));
        }
    }

    /// The turn of the held instruction ends and nothing has named it.
    pub fn unheld(&mut self, step: &mut Step, pipe: &mut Pipe, talk: &mut Talk) {
        if let Some(held) = self.held.take() {
            pipe.give_up(|why| asked_for(why, &held.instruction));
            talk.unsure(step, vec![held.instruction]);
        }
    }

    /// omp has nothing left: what still waits ended in lines that were lost. Gives what of that
    /// has not been said to be in the conversation.
    pub fn idle(&mut self, step: &mut Step) -> Vec<String> {
        self.prompt = None;
        let mut unheard = Vec::new();
        for taken in std::mem::take(&mut self.waiting) {
            if self.told.remove(&taken.instruction).is_some() {
                let instruction = taken.instruction;
                step.events.push(Event::Finished { instruction });
            } else {
                unheard.push(taken.instruction);
            }
        }
        // One that was said to be in a turn has ended with it.
        for (instruction, between) in std::mem::take(&mut self.told) {
            if between {
                step.events.push(Event::Finished { instruction });
            }
        }
        unheard
    }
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
        self.0.jobs.close(step);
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
        if self.doubt() {
            self.ask_state(step, After::Lost);
        }
    }

    /// A line that could not be read. A program that omp runs may write many of them.
    pub(super) fn unread(&mut self, step: &mut Step, line: &[u8]) {
        self.0.pipe.broken(line);
        if self.doubt() && !self.0.pipe.asks_enough() {
            self.ask_state(step, After::Lost);
        }
    }

    /// Whether what is known of omp is now in doubt.
    fn doubt(&mut self) -> bool {
        // Nothing was given to omp before it was open, and its first state says what runs.
        if self.0.phase != Phase::Opened {
            return false;
        }
        self.0.talk.gap();
        // What was running before the loss says nothing of what runs now.
        self.0.runs.running = false;
        self.0.runs.lossy = true;
        self.0.runs.doubt = true;
        true
    }

    /// `session_settled` while something of ours is still open: lines were lost. It ends
    /// nothing by itself, as it also comes in the middle of a later run.
    pub(super) fn settled(&mut self, step: &mut Step) {
        let open = self.0.talk.turn.as_ref().is_some_and(|turn| !turn.quiet);
        if open || !self.0.runs.waiting.is_empty() || self.0.talk.handed.any() {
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
        if self.0.pipe.heard() <= self.0.runs.recover_after {
            self.ask_state(step, After::Lost);
            return;
        }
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
            None if state.is_settled => self.rested(step, state.session_id.is_empty()),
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

    /// omp rests and no turn is open: what no line has named by now, nothing will.
    fn rested(&mut self, step: &mut Step, needs_check: bool) {
        let before = step.events.len();
        let State {
            talk, pipe, runs, ..
        } = &mut self.0;
        // A stop written after this state was asked is still to be answered.
        pipe.give_up_before(pipe.heard(), |why| matches!(why, Why::Stop { .. }));
        talk.unconfirmed(step, u64::MAX);
        let mut rest = runs.idle(step);
        rest.extend(talk.handed.rest());
        runs.settle_doubt(pipe, talk);
        talk.unsure(step, rest.clone());
        for instruction in rest {
            step.events.push(Event::Finished { instruction });
        }
        for event in step.events.split_off(before) {
            if let Event::Finished { instruction } = &event {
                pipe.give_up_before(pipe.heard(), |why| asked_for(why, instruction));
                if needs_check {
                    pipe.verify_command(step, instruction.clone());
                    continue;
                }
            }
            step.events.push(event);
        }
    }

    /// The answer of the held instruction. A success says only that omp has the text, so it is
    /// held on. True when nothing more is to be done with it.
    pub(super) fn held_is(
        &mut self,
        step: &mut Step,
        number: u64,
        error: Option<&str>,
        invoked: Option<bool>,
    ) -> bool {
        let runs = &mut self.0.runs;
        if runs.held.as_ref().is_none_or(|held| held.number != number) {
            return false;
        }
        if error.is_none() && invoked != Some(false) {
            return true;
        }
        // The turn is of a run of omp's own.
        runs.prompt = None;
        let held = runs.held.take();
        if let (Some(held), Some(error)) = (held, error) {
            step.events
                .push(turned_down(held.instruction, error, &BUSY));
            return true;
        }
        false
    }

    /// After lost lines a message of the user can be of an instruction that nothing else here
    /// knows by its text. True when it was one of ours.
    pub(super) fn own_said(&mut self, step: &mut Step, line: &Line<'_>) -> bool {
        let State {
            talk, pipe, runs, ..
        } = &mut self.0;
        // The turn's own instruction takes the message as it is.
        if !runs.doubt || talk.turn.as_ref().is_some_and(|turn| turn.first.is_some()) {
            return false;
        }
        let message = line.read::<Messaged>().message;
        if message.role != "user" {
            return false;
        }
        runs.skills.said(&message.content);
        if let Some(instruction) = talk.handed.said(&message.content) {
            step.events.push(Event::Accepted { instruction });
            return true;
        }
        // The latest of equal texts: an older one has had its end.
        let hash = sha256_hex(message.content.as_bytes());
        let Some(at) = runs.sent.iter().rposition(|(_, sent)| *sent == hash) else {
            return false;
        };
        let (instruction, _) = runs.sent.remove(at);
        if (runs.held.as_ref()).is_some_and(|held| held.instruction == instruction) {
            runs.shown(pipe, &instruction);
            step.events.push(Event::Accepted { instruction });
        } else if runs.waiting.iter().any(|t| t.instruction == instruction)
            && !runs.told.contains_key(&instruction)
        {
            runs.told.insert(instruction.clone(), false);
            step.events.push(Event::Accepted { instruction });
        }
        true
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
        if talk.turn.is_none() {
            return;
        }
        pipe.give_up_before(pipe.heard(), |why| matches!(why, Why::Stop { .. }));
        runs.unheld(step, pipe, talk);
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
