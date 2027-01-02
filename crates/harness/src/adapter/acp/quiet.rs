//! What the tool does without being asked: turns it starts, ends it does not tell and a process
//! that has to be ended.

use super::wire::{self, ErrorReply, SessionReply};
use super::{Phase, Session};
use crate::adapter::{Command, Event, Input, ProcessStep, Step, TurnBy, TurnEnd, WriteKind};
use crate::model::{ChatItemBody, ItemStatus, NoticeCode, NoticeLevel};
use serde::{Deserialize, Serialize};
use serde_json::json;
use serde_json::value::RawValue;
use std::time::Duration;

/// How long the tool has to end after it was asked to.
const STOP_AFTER: Duration = Duration::from_secs(10);
/// How long nothing has to come before one of our turns with missing lines is over.
const LOST_END: Duration = Duration::from_secs(60);
/// How long nothing has to come after a turn of the tool was cancelled or refused.
const CANCELLED: Duration = Duration::from_secs(2);
const STOPPED_TOO: &str = "이 답을 멈추면서 하위 작업도 끝냈습니다.";
const CANNOT: &str = "이 답만 따로 멈출 수 없어 도구를 끝냈습니다. 도구가 띄운 작업도 함께 끝났습니다. \
     따로 띄운 프로그램은 남을 수 있습니다.";

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Ending {
    #[default]
    No,
    /// We asked for the process to end.
    Asked,
    /// It did not, and is to be killed.
    Forced,
}

/// A turn of the tool that is stopped by closing the conversation and opening it again.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Reopen {
    request: u64,
    /// Of `session/close`.
    write: u64,
    resuming: bool,
    turn: String,
    /// Subagents were closed with it.
    subagents: bool,
    /// A line was lost since: the reply may never come.
    lost: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Quiet {
    /// The tool started the open turn.
    by_tool: bool,
    /// Its end sign came, and nothing since.
    signed: bool,
    /// Lines of the open turn are missing.
    pub lost: bool,
    /// The open turn began with what came after a turn that was closed over missing lines.
    after_loss: bool,
    /// The steering requests that were without a sign when such a turn was closed.
    left_steers: Vec<u64>,
    reopen: Option<Reopen>,
    /// A command went on in the background: opening the conversation again would lose it.
    pub hid: bool,
    ending: Ending,
    /// The process is gone.
    pub over: bool,
}

impl Session {
    /// The open turn is one the tool started.
    pub(super) fn tool_turn(&self) -> bool {
        self.state.turns.turn.is_some() && self.state.quiet.by_tool
    }

    /// We ended the process: nothing is read or written any more.
    pub(super) fn ended_itself(&self) -> bool {
        self.state.quiet.ending != Ending::No
    }

    /// What is kept of the turn that begins now.
    pub(super) fn begun(&mut self, by: TurnBy) {
        let quiet = &mut self.state.quiet;
        quiet.by_tool = by == TurnBy::Tool;
        quiet.signed = false;
        quiet.lost = false;
        quiet.after_loss = false;
    }

    /// Content that no instruction waits for. `false`: it belongs to no turn and is left out.
    pub(super) fn unasked(&mut self, step: &mut Step) -> bool {
        if self.state.turns.turn.is_none() {
            if self.state.phase != Phase::Opened || self.state.turns.closing {
                return false;
            }
            let sent = &self.state.turns.sent;
            let left = &self.state.quiet.left_steers;
            // What goes on may be a steering instruction that has no sign yet.
            let steer = sent
                .iter()
                .any(|sent| left.contains(&sent.request) && !sent.accepted)
                || self.steering_left(left);
            // A leftover opens one turn: what comes after that one is the tool's.
            self.state.quiet.left_steers.clear();
            let after_loss = !sent.is_empty() || steer;
            if steer {
                self.begin_as(step, TurnBy::User, false);
                self.state.quiet.lost = true;
            } else {
                self.begin_as(step, TurnBy::Tool, false);
            }
            self.state.quiet.after_loss = after_loss;
        }
        // The only instruction that waits.
        if !self.state.quiet.by_tool
            && let [only] = self.state.turns.sent.as_mut_slice()
            && only.steer
            && !only.accepted
        {
            only.accepted = true;
            let instruction = only.instruction.clone();
            step.events.push(Event::Accepted { instruction });
            self.taken();
        }
        self.state.quiet.signed = false;
        true
    }

    /// Something was said for the open turn: an end sign before it was not the end.
    pub(super) fn unsigned(&mut self) {
        self.state.quiet.signed = false;
    }

    /// The `_meta` of a `usage_update`.
    pub(super) fn sign(&mut self, meta: Option<&RawValue>) {
        if self.tool_turn() {
            self.state.quiet.signed = self.part.end_sign(meta);
        }
    }

    /// Ends the turn of the tool: an instruction of ours takes its place.
    pub(super) fn yield_turn(&mut self, step: &mut Step) {
        if self.tool_turn() {
            self.cancel_requests(step);
            self.end_turn(step, TurnEnd::Completed);
        }
    }

    /// Lines are missing here, and a reply may be among them.
    pub(super) fn missed(&mut self, step: &mut Step) {
        self.distrust();
        self.change_again(step);
        if self.state.turns.turn.is_none() {
            // A reply that may be among them belongs to a turn that is over.
            self.lose_steering();
            // So may the start of a prompt be, or all of it: its turn ends like any that lost its
            // end.
            if self.waiting() {
                self.begin(step);
            } else if self.compacting() {
                self.begin_compaction(step);
            }
        }
        if self.state.turns.turn.is_some() {
            self.state.quiet.lost = true;
        }
        if let Some(reopen) = &mut self.state.quiet.reopen {
            reopen.lost = true;
        }
    }

    /// Our turn with missing lines ends: the replies to its steering requests are not waited for.
    pub(super) fn leave_steering(&mut self) {
        if self.state.quiet.lost && !self.tool_turn() {
            self.lose_steering();
        }
    }

    /// Our turn is closed over missing lines: what still waits is not of a later turn.
    fn orphan(&mut self) {
        let steering = self.lose_steering();
        let left = &mut self.state.quiet.left_steers;
        left.extend(steering);
        for sent in &mut self.state.turns.sent {
            if sent.steer && !sent.accepted && !sent.orphan {
                left.push(sent.request);
            }
            sent.orphan = true;
        }
    }

    /// The reply to an instruction of a turn that was closed over missing lines.
    pub(super) fn late(
        &mut self,
        step: &mut Step,
        at: usize,
        reply: &Result<Box<RawValue>, ErrorReply>,
    ) {
        let sent = self.state.turns.sent.remove(at);
        let end = self.reply_end(step, reply);
        // Nothing is said of an instruction after an error: it must not go twice.
        if reply.is_ok() && !sent.accepted {
            let instruction = sent.instruction;
            step.events.push(Event::Accepted {
                instruction: instruction.clone(),
            });
            // The original prompt already had a turn. Only a late steer still owes one.
            if sent.steer && self.state.turns.turn.is_none() {
                step.events.push(Event::Finished { instruction });
            }
        }
        if let Err(error) = reply
            && self.part.dead(error)
        {
            self.end_process(step, end);
        } else if self.state.turns.sent.is_empty()
            && self.state.quiet.after_loss
            && self.state.turns.turn.is_some()
            && !self.compacting()
        {
            let closing = self.state.turns.closing;
            let end = if closing { TurnEnd::Interrupted } else { end };
            self.end_turn(step, end);
        }
    }

    pub(super) fn wake_after(&self) -> Option<Duration> {
        let quiet = &self.state.quiet;
        // Nothing is left to wait for or to stop.
        if quiet.over {
            return None;
        }
        if quiet.ending != Ending::No {
            let waits = quiet.ending == Ending::Asked && !self.state.turns.closing;
            return waits.then_some(STOP_AFTER);
        }
        if self.state.phase != Phase::Opened {
            return None;
        }
        let turn = self.state.turns.turn.as_deref()?;
        // The reply to closing or opening again ends the turn, whatever is open in it.
        let reopen = quiet.reopen.as_ref();
        if let Some(reopen) = reopen.filter(|reopen| quiet.by_tool && reopen.turn == turn) {
            return reopen.lost.then_some(LOST_END);
        }
        // In a turn of the tool an open compaction or retry notice is work like an open call.
        // Ours may have lost its end: `/compact` holds one from its start.
        let turns = &self.state.turns;
        let noticed = quiet.by_tool && (turns.compaction.is_some() || turns.retrying);
        let refused = self.turn_refused();
        // The model went on past a command that still runs then: it outlives the turn. After a
        // refusal no end sign comes.
        let past_commands = quiet.by_tool && (quiet.signed || refused);
        if self.asks_in(turn) || self.calls_in(turn, past_commands) || noticed {
            return None;
        }
        let stopped = self.stopping() || refused;
        if !quiet.by_tool {
            return quiet.lost.then_some(LOST_END);
        }
        Some(if stopped {
            CANCELLED
        } else {
            self.part.quiet(quiet.signed)
        })
    }

    /// Nothing came for as long as `wake_after` said.
    pub(super) fn woke(&mut self, step: &mut Step) {
        if self.wake_after().is_none() {
            return;
        }
        if self.ended_itself() {
            self.state.quiet.ending = Ending::Forced;
            step.process = Some(ProcessStep::Kill);
            return;
        }
        let reopen = self.state.quiet.reopen.as_ref();
        if self.tool_turn()
            && reopen.is_some_and(|reopen| Some(&reopen.turn) == self.state.turns.turn.as_ref())
        {
            // Nobody knows whether the conversation is open: the next instruction opens the tool.
            self.end_process(step, TurnEnd::Interrupted);
            return;
        }
        // A stopped or refused turn is told as interrupted by its end.
        let signed = self.state.quiet.by_tool && self.state.quiet.signed;
        let end = if signed {
            TurnEnd::Completed
        } else {
            TurnEnd::Quiet
        };
        if !self.state.quiet.by_tool {
            self.orphan();
        }
        self.end_turn(step, end);
    }

    /// Stops a turn of the tool that `session/cancel` does not reach.
    pub(super) fn close_to_stop(&mut self, step: &mut Step, turn: String) {
        if let Some(reopen) = &self.state.quiet.reopen {
            if reopen.turn == turn {
                return;
            }
            // It was for a run that our instruction took the place of. Its reply is waited for, or
            // may never come: then nobody knows whether the conversation is open.
            if reopen.lost {
                self.cannot_stop(step);
            } else {
                step.events.push(Event::InterruptFailed { turn });
            }
            return;
        }
        if self.state.quiet.hid {
            self.cannot_stop(step);
            return;
        }
        // Closing the conversation alone would leave them running unseen.
        let subagents = self.close_subagents(step);
        self.state.last_request += 1;
        let request = self.state.last_request;
        let params = json!({"sessionId": self.state.conversation});
        let line = wire::request(request, "session/close", &params);
        let kind = WriteKind::Interrupt(turn.clone());
        self.state.writes.push(step, kind, line);
        let write = step.writes.last().map_or(0, |write| write.id);
        self.stop_written(write);
        self.state.quiet.reopen = Some(Reopen {
            request,
            write,
            resuming: false,
            turn,
            subagents,
            lost: false,
        });
        self.cancel_all_requests(step);
    }

    /// The conversation is being closed to stop the tool's turn.
    pub(super) fn reopening(&self) -> bool {
        self.state.quiet.reopen.is_some()
    }

    pub(super) fn resuming_parent(&self) -> bool {
        self.state
            .quiet
            .reopen
            .as_ref()
            .is_some_and(|reopen| reopen.resuming)
    }

    /// The `session/close` written as `write` did not arrive.
    pub(super) fn close_lost(&mut self, write: u64) {
        let reopen = &mut self.state.quiet.reopen;
        if reopen.as_ref().is_some_and(|reopen| reopen.write == write) {
            *reopen = None;
        }
    }

    /// The reply to closing or to opening again. `false` when `request` is neither.
    pub(super) fn reopened(
        &mut self,
        step: &mut Step,
        request: u64,
        reply: &Result<Box<RawValue>, ErrorReply>,
    ) -> bool {
        let Some(mut reopen) = self.state.quiet.reopen.clone() else {
            return false;
        };
        if reopen.request != request {
            return false;
        }
        self.state.quiet.reopen = None;
        // A confirmed close removes the old tree. A failed resume discards the new one.
        if reply.is_ok() && !reopen.resuming || reply.is_err() && reopen.resuming {
            self.closed_subagents(step);
        }
        match reply {
            Err(_) => self.cannot_stop(step),
            // After `Close` it is not opened again: the turn only ends.
            Ok(_) if !reopen.resuming && !self.state.turns.closing => {
                self.state.last_request += 1;
                reopen.request = self.state.last_request;
                reopen.resuming = true;
                let params = json!({
                    "sessionId": self.state.conversation,
                    "cwd": self.state.open.folder.to_str(),
                    "mcpServers": self.servers(),
                });
                self.tell(
                    step,
                    wire::request(reopen.request, "session/resume", &params),
                );
                self.state.quiet.reopen = Some(reopen);
            }
            Ok(result) => {
                if !self.state.work.sessions.is_empty() {
                    self.tell_work(step);
                }
                if let Some(options) = SessionReply::read(result).config_options {
                    self.options_changed(step, options);
                }
                let same = self.state.turns.turn.as_ref() == Some(&reopen.turn);
                if self.children_remain() {
                    self.tell_work(step);
                    self.notice(step, NoticeCode::Tool, super::work::NOT_ENDED.into());
                } else if reopen.subagents && same {
                    self.tool_notice(step, STOPPED_TOO);
                } else if reopen.subagents {
                    self.notice(step, NoticeCode::Tool, STOPPED_TOO.into());
                }
                if same {
                    self.end_turn(step, TurnEnd::Interrupted);
                }
            }
        }
        true
    }

    fn cannot_stop(&mut self, step: &mut Step) {
        self.close_text(step);
        if self.state.turns.turn.is_some() {
            self.tool_notice(step, CANNOT);
        } else {
            self.notice(step, NoticeCode::Tool, CANNOT.into());
        }
        self.end_process(step, TurnEnd::Interrupted);
    }

    /// A notice of the open turn.
    fn tool_notice(&mut self, step: &mut Step, text: &str) {
        let body = ChatItemBody::Notice {
            level: NoticeLevel::Info,
            code: NoticeCode::Tool,
            text: text.into(),
        };
        self.item(step, false, body);
    }

    /// Asks for the process to end and closes all that is open, in this step. An instruction
    /// that has no sign is not spoken of: given back, it might run twice.
    pub(super) fn end_process(&mut self, step: &mut Step, end: TurnEnd) {
        self.state.quiet.ending = Ending::Asked;
        self.state.quiet.reopen = None;
        let closing = self.state.turns.closing;
        self.stop_calls(step);
        if self.state.turns.turn.is_some() {
            let end = if closing { TurnEnd::Interrupted } else { end };
            self.end_turn(step, end);
        }
        self.end_all_requests(step);
        self.drop_work(step);
        self.abandon_change(step);
        if self.compacting() {
            self.end_compaction();
            step.events.push(Event::CompactFailed {
                message: String::new(),
            });
        }
        // After `Close` the actor ends it.
        if !closing {
            step.process = Some(ProcessStep::CloseInput);
        }
    }

    /// An input after we ended the process. Commands are answered without writing.
    pub(super) fn after_end(&mut self, step: &mut Step, input: &Input<'_>) {
        match input {
            Input::Close => {
                self.state.turns.closing = true;
                step.process = Some(ProcessStep::CloseInput);
            }
            Input::Ended { .. } => self.state.quiet.over = true,
            Input::Wake => self.woke(step),
            Input::NotWritten(id) => {
                let mut lost = Step::default();
                self.state.writes.not_written(*id, &mut lost);
                // Only for what has no sign yet: the rest has ended or may have run.
                let mut sent = self.state.turns.sent.iter();
                let waits = sent.any(|sent| sent.write == *id && !sent.accepted)
                    || self.steering_written(*id);
                let returned = |event: &Event| waits && matches!(event, Event::Returned { .. });
                step.events.extend(lost.events.into_iter().filter(returned));
            }
            Input::Do(command) => step.events.extend(refusal(command)),
            _ => {}
        }
    }

    /// A call that is closed for good, also a command that would go on.
    fn stop_calls(&mut self, step: &mut Step) {
        for key in self.drain_calls() {
            step.events.push(Event::Closed {
                key,
                status: ItemStatus::Stopped,
            });
        }
    }
}

fn refusal(command: &Command) -> Option<Event> {
    Some(match command {
        Command::Instruct { id, .. } | Command::Steer { id, .. } => Event::Returned {
            instruction: id.clone(),
        },
        Command::Compact => Event::CompactFailed {
            message: String::new(),
        },
        Command::Interrupt { turn } => Event::InterruptFailed { turn: turn.clone() },
        // Its card is closed: a late answer.
        Command::Answer { .. } | Command::Tell { .. } => return None,
        Command::Set { key, .. } => Event::SettingRefused {
            key: *key,
            message: String::new(),
        },
        // All of it went with the process.
        Command::EndWork { .. } => Event::Work(Some(Vec::new())),
    })
}
