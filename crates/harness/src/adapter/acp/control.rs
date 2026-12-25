//! The instructions that go to the tool, what steers a running turn and what stops it.

use super::part::Steering;
use super::turn::Sent;
use super::wire::{self, ErrorReply};
use super::{Phase, Session, message};
use crate::adapter::{ChatContent, Event, InstructImage, Step, TurnEnd, WriteKind};
use crate::model::{ChatItemBody, NoticeCode, NoticeLevel};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{Value, json};

const UNREAD: &str = "개입한 지시를 모델이 읽기 전에 답이 끝났습니다. 다음 지시를 보내면 함께 \
                      전해집니다. 같은 지시를 다시 보내지 마세요.";

/// A steering request of the tool's own that has no reply yet. Its text is not kept.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Steered {
    request: u64,
    write: u64,
    instruction: String,
    /// The turn it was given into.
    turn: String,
    /// Its turn has missing lines: the reply may never come.
    lost: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Control {
    /// They do not hold the turn open: the tool may answer one after it.
    steered: Vec<Steered>,
    /// The write that stops the open turn.
    stop: Option<u64>,
    /// The end an earlier reply of the open turn named while another instruction waited.
    pub earlier: Option<TurnEnd>,
    /// How many items the open turn had when the tool last took a steering instruction.
    taken_at: Option<u64>,
}

impl Session {
    pub(super) fn instruct(
        &mut self,
        step: &mut Step,
        id: String,
        content: &ChatContent,
        images: &[InstructImage],
    ) {
        if self.state.phase != Phase::Opened {
            return;
        }
        if self.state.turns.closing {
            step.events.push(Event::Returned { instruction: id });
            return;
        }
        let mut params = self.prompt_params(content);
        if let Some(prompt) = params["prompt"].as_array_mut() {
            prompt.extend(images.iter().map(InstructImage::block));
        }
        self.prompt(step, id, &params, false);
    }

    /// An instruction into the running turn. What cannot go there is given back unwritten.
    pub(super) fn steer(&mut self, step: &mut Step, id: String, turn: &str, content: &ChatContent) {
        if self.state.phase != Phase::Opened {
            return;
        }
        let known = self.state.features;
        let steers = known.unwrap_or_else(|| self.part.features()).steer;
        if self.state.turns.turn.as_deref() != Some(turn)
            || !steers
            || self.state.turns.closing
            || self.stopping()
            || self.turn_refused()
        {
            step.events.push(Event::Returned { instruction: id });
            return;
        }
        let params = self.prompt_params(content);
        match self.part.steering() {
            Steering::Prompt => self.prompt(step, id, &params, true),
            Steering::Request(method) => {
                let (request, write) = self.send_instruction(step, &id, method, &params);
                self.state.control.steered.push(Steered {
                    request,
                    write,
                    instruction: id,
                    turn: turn.to_owned(),
                    lost: false,
                });
            }
        }
    }

    fn prompt(&mut self, step: &mut Step, id: String, params: &Value, steer: bool) {
        let (request, write) = self.send_instruction(step, &id, "session/prompt", params);
        self.state.turns.sent.push(Sent {
            request,
            write,
            instruction: id,
            accepted: false,
            steer,
            orphan: false,
        });
    }

    fn prompt_params(&self, content: &ChatContent) -> Value {
        let text = match content {
            ChatContent::Text { text, .. } => text.clone(),
            ChatContent::Command { name, args } if args.is_empty() => format!("/{name}"),
            ChatContent::Command { name, args } => format!("/{name} {args}"),
        };
        json!({
            "sessionId": self.state.conversation,
            "prompt": [{"type": "text", "text": text}],
        })
    }

    /// Returns the numbers of the request and of its write.
    fn send_instruction(
        &mut self,
        step: &mut Step,
        id: &str,
        method: &str,
        params: &Value,
    ) -> (u64, u64) {
        self.state.last_request += 1;
        let request = self.state.last_request;
        let line = wire::request(request, method, params);
        let kind = WriteKind::Instruction(id.to_owned());
        self.state.writes.push(step, kind, line);
        (request, step.writes.last().map_or(0, |write| write.id))
    }

    /// The reply to a steering request. `false` when `request` is not one. Only what the tool
    /// says for sure is told: an instruction given back that did arrive would go twice.
    pub(super) fn steered(
        &mut self,
        step: &mut Step,
        request: u64,
        reply: &Result<Box<RawValue>, ErrorReply>,
    ) -> bool {
        let steered = &self.state.control.steered;
        let Some(at) = steered.iter().position(|sent| sent.request == request) else {
            return false;
        };
        let Steered {
            instruction,
            turn,
            lost,
            ..
        } = self.state.control.steered.remove(at);
        match reply {
            Ok(result) => match wire::outcome(result).as_deref() {
                Some("injected") => {
                    step.events.push(Event::Accepted {
                        instruction: instruction.clone(),
                    });
                    // Between turns, Accepted alone would make the actor wait for a new turn.
                    if self.state.turns.turn.is_none() {
                        step.events.push(Event::Finished { instruction });
                    }
                    // A reply that comes after its turn says nothing of a later one.
                    if self.state.turns.turn.as_ref() == Some(&turn) {
                        self.taken();
                    } else if !lost {
                        self.notice(step, NoticeCode::Tool, UNREAD.into());
                    }
                }
                Some("promptRequired") => step.events.push(Event::Returned { instruction }),
                _ => {}
            },
            Err(error) => {
                if self.part.not_taken(error).is_some() {
                    let message = message(&error.message);
                    step.events.push(Event::Refused {
                        instruction,
                        message,
                    });
                }
            }
        }
        true
    }

    /// One still waits whose reply can be expected.
    pub(super) fn steering_waits(&self) -> bool {
        self.state.control.steered.iter().any(|sent| !sent.lost)
    }

    /// The steering request written as `write` still waits.
    pub(super) fn steering_written(&self, write: u64) -> bool {
        let mut steered = self.state.control.steered.iter();
        steered.any(|steered| steered.write == write)
    }

    /// A steering request that did not arrive. `false` when `write` is not one.
    pub(super) fn steer_lost(&mut self, step: &mut Step, write: u64) -> bool {
        let steered = &self.state.control.steered;
        let Some(at) = steered.iter().position(|sent| sent.write == write) else {
            return false;
        };
        self.state.control.steered.remove(at);
        self.state.writes.not_written(write, step);
        true
    }

    /// Stops the open turn. It is over only when the tool answers.
    pub(super) fn interrupt(&mut self, step: &mut Step, turn: String) {
        if self.state.turns.turn.as_ref() != Some(&turn) {
            step.events.push(Event::InterruptFailed { turn });
            return;
        }
        if self.tool_turn() && self.part.reopens_to_stop() {
            self.close_to_stop(step, turn);
            return;
        }
        let params = json!({"sessionId": self.state.conversation});
        let line = wire::notification("session/cancel", &params);
        self.state
            .writes
            .push(step, WriteKind::Interrupt(turn), line);
        let write = step.writes.last().map_or(0, |write| write.id);
        self.stop_written(write);
        // Neither tool can be waited for to say that its requests are over.
        self.cancel_requests(step);
    }

    /// `write` stops the open turn.
    pub(super) fn stop_written(&mut self, write: u64) {
        self.state.control.stop = self.state.control.stop.or(Some(write));
    }

    pub(super) fn stopping(&self) -> bool {
        self.state.control.stop.is_some()
    }

    /// The stop written as `write` did not arrive.
    pub(super) fn stop_lost(&mut self, write: u64) {
        if self.state.control.stop == Some(write) {
            self.state.control.stop = None;
        }
        self.close_lost(write);
    }

    /// Marks the steering requests of a turn with missing lines. Returns the numbers of those
    /// that were not marked before.
    pub(super) fn lose_steering(&mut self) -> Vec<u64> {
        let steered = self.state.control.steered.iter_mut();
        steered
            .filter_map(|sent| (!std::mem::replace(&mut sent.lost, true)).then_some(sent.request))
            .collect()
    }

    /// One of these steering requests still waits.
    pub(super) fn steering_left(&self, requests: &[u64]) -> bool {
        let mut steered = self.state.control.steered.iter();
        steered.any(|steered| requests.contains(&steered.request))
    }

    /// The tool took a steering instruction into the open turn.
    pub(super) fn taken(&mut self) {
        if self.state.turns.turn.is_some() {
            self.state.control.taken_at = Some(self.state.turns.last_item);
        }
    }

    /// The turn goes on, and `end` is how one of its instructions was answered.
    pub(super) fn ended_earlier(&mut self, step: &mut Step, end: TurnEnd) {
        // An error that follows a stop comes of it.
        if self.stopping() && matches!(end, TurnEnd::Failed { .. }) {
            return;
        }
        let before = self.state.control.earlier.replace(end);
        if let Some(TurnEnd::Failed { message, .. }) = before {
            self.warn(step, &message);
        }
    }

    /// An error an earlier reply named is not lost when the turn ends otherwise.
    pub(super) fn tell_earlier(&mut self, step: &mut Step, end: &TurnEnd) {
        let Some(TurnEnd::Failed { message, .. }) = self.state.control.earlier.take() else {
            return;
        };
        if !matches!(end, TurnEnd::Failed { message: now, .. } if *now == message) {
            self.warn(step, &message);
        }
    }

    /// Nothing new has come since a steering instruction was taken, so it was not read. A tool
    /// with a request of its own also takes one right before an answer ends.
    pub(super) fn unread(&self, end: &TurnEnd) -> bool {
        let tells = match end {
            TurnEnd::Interrupted => true,
            TurnEnd::Completed | TurnEnd::Quiet => {
                matches!(self.part.steering(), Steering::Request(_))
            }
            TurnEnd::Failed { .. } => false,
        };
        tells && self.state.control.taken_at == Some(self.state.turns.last_item)
    }

    pub(super) fn tell_unread(&mut self, step: &mut Step) {
        let body = ChatItemBody::Notice {
            level: NoticeLevel::Info,
            code: NoticeCode::Tool,
            text: UNREAD.into(),
        };
        self.item(step, false, body);
    }

    /// What was kept for the open turn alone.
    pub(super) fn end_control(&mut self) {
        self.state.control.stop = None;
        self.state.control.taken_at = None;
    }
}
