//! Compacting on request: a turn of its own that has nothing but the compaction.

use super::turn::stopped;
use super::wire::{self, ErrorReply};
use super::{Phase, Session, message};
use crate::adapter::{Event, ItemUpdate, Step, TurnBy, TurnEnd, WriteKind};
use crate::model::{ChatItemBody, ItemStatus};
use serde::{Deserialize, Serialize};
use serde_json::json;
use serde_json::value::RawValue;

const CLOSING: &str = "대화를 끝내는 중입니다.";
const BUSY: &str = "도구가 일하는 중입니다.";
const EMPTY: &str = "아직 압축할 대화가 없습니다.";

/// The `/compact` that has no reply yet.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Running {
    request: u64,
    write: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Compaction {
    running: Option<Running>,
    /// An instruction was accepted in this process.
    pub accepted: bool,
}

impl Session {
    pub(super) fn compact(&mut self, step: &mut Step) {
        let conversation = self.state.open.conversation.as_ref();
        let used = conversation.is_some_and(|conversation| conversation.used);
        let refusal = if self.state.turns.closing {
            Some(CLOSING)
        } else if self.state.phase != Phase::Opened
            || self.state.turns.turn.is_some()
            || self.waiting()
            || self.steering_waits()
            || self.compacting()
        {
            Some(BUSY)
        } else if !used && !self.state.compaction.accepted {
            // One of the tools gives it to the model as an instruction.
            Some(EMPTY)
        } else {
            None
        };
        if let Some(refusal) = refusal {
            step.events.push(Event::CompactFailed {
                message: refusal.into(),
            });
            return;
        }
        let params = json!({
            "sessionId": self.state.conversation,
            "prompt": [{"type": "text", "text": "/compact"}],
        });
        self.state.last_request += 1;
        let request = self.state.last_request;
        let line = wire::request(request, "session/prompt", &params);
        self.state.writes.push(step, WriteKind::Compact, line);
        let write = step.writes.last().map_or(0, |write| write.id);
        self.state.compaction.running = Some(Running { request, write });
    }

    /// The item of a `compaction_update`, in any turn.
    pub(super) fn compaction(
        &mut self,
        step: &mut Step,
        status: Option<&str>,
        error: Option<&str>,
    ) {
        let status = match status {
            Some("in_progress") => ItemStatus::Running,
            Some("completed") => ItemStatus::Done,
            Some("failed") => ItemStatus::Failed,
            _ => ItemStatus::Stopped,
        };
        let body = ChatItemBody::Compaction { status };
        let open = self.state.turns.compaction.take();
        if status == ItemStatus::Running {
            let key = open.unwrap_or_else(|| self.item(step, true, body));
            self.state.turns.compaction = Some(key);
        } else if let Some(key) = open {
            let turn = self.state.turns.turn.clone();
            step.events.push(Event::Item(ItemUpdate {
                key,
                turn,
                open: false,
                body,
            }));
        } else {
            self.item(step, false, body);
        }
        if status == ItemStatus::Done {
            step.events.push(Event::Context {
                used: None,
                size: None,
            });
        }
        if let Some(error) = error {
            self.warn(step, error);
        }
    }

    pub(super) fn compacting(&self) -> bool {
        self.state.compaction.running.is_some()
    }

    /// Opens the turn at the first sign of it, unless it is open.
    pub(super) fn begin_compaction(&mut self, step: &mut Step) {
        if self.state.turns.turn.is_some() {
            return;
        }
        self.begin_as(step, TurnBy::User, true);
        let status = ItemStatus::Running;
        let key = self.item(step, true, ChatItemBody::Compaction { status });
        self.state.turns.compaction = Some(key);
    }

    /// The reply to `/compact`. `false` when `request` is not it.
    pub(super) fn compacted(
        &mut self,
        step: &mut Step,
        request: u64,
        reply: &Result<Box<RawValue>, ErrorReply>,
    ) -> bool {
        let running = self.state.compaction.running;
        if running.is_none_or(|running| running.request != request) {
            return false;
        }
        // What was answered did arrive, whatever is said of the write later.
        self.state
            .writes
            .wrote(running.map_or(0, |running| running.write));
        self.yield_turn(step);
        self.begin_compaction(step);
        let end = match reply {
            Ok(result) => {
                let reply = wire::PromptReply::read(result);
                if let Some(usage) = reply.usage {
                    self.count(step, &usage);
                }
                stopped(reply.stop_reason.as_deref())
            }
            Err(error) => TurnEnd::Failed {
                reason: self.part.reason(error),
                message: message(&error.message),
            },
        };
        let closing = self.state.turns.closing;
        let end = if closing { TurnEnd::Interrupted } else { end };
        if let Err(error) = reply
            && self.part.dead(error)
        {
            self.end_process(step, end);
        } else {
            self.end_turn(step, end);
        }
        true
    }

    /// The `/compact` written as `write` did not arrive. `false` when it is another write.
    pub(super) fn compact_lost(&mut self, step: &mut Step, write: u64) -> bool {
        let running = self.state.compaction.running;
        if running.is_none_or(|running| running.write != write) {
            return false;
        }
        self.state.compaction.running = None;
        self.state.writes.not_written(write, step);
        // What the tool has shown to have started cannot be said not to have.
        if self.state.turns.turn.is_some() && !self.tool_turn() {
            step.events
                .retain(|event| !matches!(event, Event::CompactFailed { .. }));
            self.end_turn(step, super::turn::not_sent());
        }
        true
    }

    /// The compaction is over with its turn.
    pub(super) fn end_compaction(&mut self) {
        self.state.compaction.running = None;
    }
}
