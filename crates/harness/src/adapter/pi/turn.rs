//! Instructions and the turns they run in: the part of them that is Pi's own.

use super::{Session, State, items};
use crate::adapter::rpc::items::ToolLine;
use crate::adapter::rpc::pipe::Why;
use crate::adapter::rpc::wire::{Line, odd, said};
use crate::adapter::rpc::{command, message, text, turned_down};
use crate::adapter::{ChatContent, Event, InstructImage, Step, TurnBy, TurnEnd};
use crate::model::text::sha256_hex;
use serde::Deserialize;
use serde_json::json;

/// How many unanswered prompts are known by their text.
const KEPT: usize = 8;
/// What Pi answers when a run it started by itself crossed our instruction.
const BUSY: [&str; 2] = [
    "Agent is already processing",
    "Cannot submit a prompt while compaction is in progress",
];

#[derive(Default, Deserialize)]
#[serde(default)]
struct Returning {
    #[serde(deserialize_with = "odd")]
    data: GivenBack,
}

/// What `clear_queue` took out of Pi's queue.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct GivenBack {
    #[serde(deserialize_with = "odd")]
    steering: Vec<String>,
    #[serde(deserialize_with = "odd")]
    follow_up: Vec<String>,
}

/// `compaction_start`.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Compacting {
    #[serde(deserialize_with = "odd")]
    reason: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Accepting {
    #[serde(deserialize_with = "odd")]
    data: Disposition,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Disposition {
    #[serde(deserialize_with = "odd")]
    disposition: String,
}

/// A message, as far as the opening and a held instruction need it.
#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct Messaged {
    #[serde(deserialize_with = "odd")]
    pub message: Message,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct Message {
    #[serde(deserialize_with = "odd")]
    pub role: String,
    #[serde(deserialize_with = "said")]
    pub content: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Settled {
    #[serde(deserialize_with = "odd")]
    aborted: bool,
}

impl Session {
    pub(super) fn instruct(
        &mut self,
        step: &mut Step,
        instruction: String,
        content: &ChatContent,
        images: &[InstructImage],
    ) {
        if self.0.closed {
            step.events.push(Event::Returned { instruction });
            return;
        }
        let why = Why::Prompt {
            instruction,
            command: command(content),
        };
        let text = text(content);
        let hash = sha256_hex(text.as_bytes());
        let mut fields = json!({"message": text});
        if !images.is_empty() {
            fields["images"] = images.iter().map(InstructImage::block).collect();
        }
        let number = self.0.pipe.ask(step, why, "prompt", fields);
        self.0.sent.insert(number, hash);
        // Those whose responses were lost stay behind.
        if self.0.sent.len() > KEPT {
            self.0.sent.pop_first();
        }
    }

    /// The response of a `prompt`.
    pub(super) fn prompted(
        &mut self,
        step: &mut Step,
        number: u64,
        instruction: String,
        line: &Line<'_>,
        error: Option<&str>,
    ) {
        self.0.sent.remove(&number);
        let held = self.0.held.take_if(|held| held.number == number);
        if let Some(error) = error {
            // The turn that was opened for it is of a run of Pi's own.
            step.events.push(turned_down(instruction, error, &BUSY));
        } else if line.read::<Accepting>().data.disposition == "started" {
            match self.0.talk.turn.as_mut().filter(|_| held.is_some()) {
                Some(turn) => {
                    turn.first = Some(instruction);
                    turn.first_waiting = true;
                }
                None => self.started(step, instruction),
            }
        } else {
            // An extension has handled it: there is no turn.
            step.events.push(Event::Accepted {
                instruction: instruction.clone(),
            });
            self.handled(step, instruction);
        }
    }

    /// Pi says it started a run for this instruction, before the `agent_start` of that run.
    fn started(&mut self, step: &mut Step, instruction: String) {
        self.unheld(step);
        let talk = &mut self.0.talk;
        talk.start(step, TurnBy::User, false, Some(instruction));
        if let Some(turn) = &mut talk.turn {
            turn.unstarted = true;
        }
    }

    /// The tool may start a new run if it finishes before it reads the prompt.
    pub(super) fn steer(&mut self, step: &mut Step, instruction: String, content: &ChatContent) {
        if self.0.closed {
            step.events.push(Event::Returned { instruction });
            return;
        }
        let text = text(content);
        self.0.talk.handed.sent(&instruction, &text);
        let why = Why::Steer {
            instruction,
            command: command(content),
        };
        let fields = json!({"message": text, "streamingBehavior": "steer"});
        self.0.pipe.ask(step, why, "prompt", fields);
    }

    /// The response of a `prompt` that steers.
    pub(super) fn steered(
        &mut self,
        step: &mut Step,
        instruction: String,
        line: &Line<'_>,
        error: Option<&str>,
    ) {
        let handed = &mut self.0.talk.handed;
        if let Some(error) = error {
            if handed.forget(&instruction) {
                step.events.push(turned_down(instruction, error, &BUSY));
            }
            return;
        }
        match line.read::<Accepting>().data.disposition.as_str() {
            "queued" => {
                handed.confirm(&instruction);
                if handed.stands(&instruction) {
                    step.events.push(Event::Waiting { instruction });
                }
                self.empty_queue(step);
            }
            // The turn ended meanwhile.
            "started" => {
                handed.forget(&instruction);
                self.started(step, instruction);
            }
            _ => {
                if handed.forget(&instruction) {
                    step.events.push(Event::Accepted {
                        instruction: instruction.clone(),
                    });
                    if self.0.talk.turn.is_none() {
                        self.handled(step, instruction);
                    }
                }
            }
        }
    }

    /// Pi keeps a text in its queue after a turn that an extension or the user stopped, until
    /// the next instruction. It is taken back, or its instruction would stay on its way.
    fn empty_queue(&mut self, step: &mut Step) {
        let talk = &self.0.talk;
        let asked = self.0.pipe.waits(|why| *why == Why::Queue);
        let uncertain = step
            .events
            .iter()
            .any(|event| matches!(event, Event::Unconfirmed { .. }));
        if talk.turn.is_none() && (uncertain || talk.handed.any()) && !asked {
            self.0.pipe.ask(step, Why::Queue, "clear_queue", json!({}));
        }
    }

    /// The response of `clear_queue`.
    pub(super) fn given_back(&mut self, step: &mut Step, line: &Line<'_>) {
        self.0.talk.unconfirmed(step, u64::MAX);
        let given = line.read::<Returning>().data;
        for texts in [given.steering, given.follow_up] {
            for instruction in self.0.talk.handed.given_back(&texts) {
                step.events.push(Event::Returned { instruction });
            }
        }
        // What stood in the queue and was not given back cannot be told apart from what ran, so
        // it is not known whether it arrived.
        if self.0.talk.turn.is_none() {
            let rest = self.0.talk.handed.rest();
            self.0.talk.unsure(step, rest.clone());
            for instruction in rest {
                step.events.push(Event::Finished { instruction });
            }
        }
    }

    /// The order is a safety rule: a dialog that is cancelled before the abort can be read by
    /// its extension as "go on" and run a command. So they are cancelled only once the abort is
    /// written.
    pub(super) fn interrupt(&mut self, step: &mut Step, turn: String) {
        let open = self.0.talk.turn.as_mut().filter(|open| open.id == turn);
        let Some(open) = open else {
            step.events.push(Event::InterruptFailed { turn });
            return;
        };
        open.stopping = true;
        let pipe = &mut self.0.pipe;
        // So that no steer left in the queue runs after the stop.
        pipe.ask(step, Why::Queue, "clear_queue", json!({}));
        let why = Why::Stop { turn: turn.clone() };
        pipe.ask(step, why, "abort", json!({}));
    }

    /// The `abort` of `turn` has reached Pi.
    pub(super) fn abort_written(&mut self, step: &mut Step, turn: &str) {
        let State {
            talk,
            dialogs,
            pipe,
            ..
        } = &mut self.0;
        let open = talk.turn.as_mut().filter(|open| open.id == turn);
        if let Some(open) = open.filter(|open| open.stopping) {
            open.abort_written = true;
            dialogs.cancel(step, pipe, turn);
        }
    }

    /// The stop of `turn` did not happen.
    pub(super) fn go_on(&mut self, turn: &str) {
        if let Some(open) = self.0.talk.turn.as_mut().filter(|open| open.id == turn) {
            open.stopping = false;
            open.abort_written = false;
        }
    }

    /// The response of `abort`.
    pub(super) fn stopped(&mut self, step: &mut Step, turn: String, error: Option<&str>) {
        let open = self
            .0
            .talk
            .turn
            .as_ref()
            .is_some_and(|open| open.id == turn);
        if error.is_some() && open {
            self.go_on(&turn);
            step.events.push(Event::InterruptFailed { turn });
        }
    }

    /// The response of `compact`.
    pub(super) fn compacted(&mut self, step: &mut Step, error: Option<&str>) {
        let talk = &mut self.0.talk;
        match &talk.turn {
            // Why it failed is already told by its item and notice.
            Some(turn) if turn.quiet => {
                let how = if turn.stopping {
                    TurnEnd::Interrupted
                } else {
                    TurnEnd::Completed
                };
                talk.end(step, how);
                self.0.pipe.verify_end(step);
            }
            _ => match error {
                None => {
                    talk.compacted(step);
                    if talk.turn.is_none() {
                        self.0.pipe.verify_end(step);
                    }
                }
                Some(error) => step.events.push(Event::CompactFailed {
                    message: message(error),
                }),
            },
        }
    }

    /// A line that is about turns and what is in them.
    pub(super) fn talked(&mut self, step: &mut Step, line: &Line<'_>, opening: bool) {
        if !opening && self.0.talk.headless(line) {
            // A prompt written after the question about the lost lines did not start this run.
            let below = self.0.pipe.lost_state().unwrap_or(u64::MAX);
            self.begun_unseen(step, below);
        }
        if line.kind == "message_start" && self.held_said(step, line) {
            return;
        }
        let talk = &mut self.0.talk;
        if opening {
            // Only what is there to be seen: Pi has no turn of ours yet.
            let shown = match line.kind.as_str() {
                "extension_error" | "queue_update" => true,
                "message_start" => line.read::<Messaged>().message.role == "custom",
                _ => false,
            };
            if shown {
                talk.read(step, line, items::fill);
            }
            return;
        }
        match line.kind.as_str() {
            "agent_start" => self.run_started(step),
            "agent_settled" => self.settled(step, line),
            "tool_execution_start" => talk.begin(step, &ToolLine::of(line), |_, _| None),
            "tool_execution_update" => {
                let call: ToolLine = line.read();
                talk.grow(step, &call.tool_call_id, &call.partial_result.text);
            }
            "tool_execution_end" => {
                let call: ToolLine = line.read();
                let (id, failed) = (&call.tool_call_id, call.is_error);
                talk.done(step, id, &call.result, failed, items::fill);
            }
            "compaction_start" => {
                // A compaction we asked for has a turn of its own.
                if talk.turn.is_none()
                    && line.read::<Compacting>().reason == "manual"
                    && self.0.pipe.waits(|why| *why == Why::Compact)
                {
                    talk.start(step, TurnBy::User, true, None);
                }
                talk.compaction(step, line, true);
            }
            "compaction_end" => talk.compaction(step, line, false),
            _ => {
                talk.read(step, line, items::fill);
            }
        }
    }

    fn run_started(&mut self, step: &mut Step) {
        // The answer must not end the turn of this run.
        self.0.pipe.give_up(|why| *why == Why::LastText);
        if let Some(turn) = &mut self.0.talk.turn {
            turn.unstarted = false;
            return self.0.talk.went_on(step);
        }
        // The response of a prompt that was sent before lines were lost may be among them.
        let prompt = |why: &Why| matches!(why, Why::Prompt { .. });
        let lost = self.0.pipe.lost_state();
        match lost.filter(|below| self.0.pipe.waits_before(*below, prompt)) {
            Some(below) => self.begun_unseen(step, below),
            None => self.0.talk.start(step, TurnBy::Tool, false, None),
        }
    }

    /// Pi has nothing more to do by itself: `agent_end` may be followed by a retry, a compaction
    /// or what is left in its queue.
    fn settled(&mut self, step: &mut Step, line: &Line<'_>) {
        self.unheld(step);
        let talk = &mut self.0.talk;
        // A quiet turn ends with the response of its command.
        if talk.turn.as_ref().is_some_and(|turn| !turn.quiet) {
            let how = if line.read::<Settled>().aborted {
                TurnEnd::Interrupted
            } else {
                talk.outcome()
            };
            talk.end(step, how);
            self.0.pipe.verify_end(step);
        }
        self.empty_queue(step);
    }
}
