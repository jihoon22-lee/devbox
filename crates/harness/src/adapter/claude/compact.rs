//! Stopping a turn and compacting the context. A compaction is sent as a line like an instruction
//! is, but it is never told as one.

use super::turn::{Given, GivenKind, GivenState};
use super::{Pending, Session, message, wire};
use crate::adapter::{Event, FailReason, ItemUpdate, Step, TurnBy, TurnEnd, WriteKind};
use crate::model::text::short_id;
use crate::model::{ChatItemBody, ItemStatus};

impl Session {
    /// The line names no turn, so it is only written for the one that is open now.
    pub(super) fn stop(&mut self, step: &mut Step, turn: String) {
        if self.turn_id().as_ref() != Some(&turn) {
            step.events.push(Event::InterruptFailed { turn });
            return;
        }
        let kind = WriteKind::Interrupt(turn.clone());
        self.interrupt(step, &turn, kind);
    }

    /// The mark is of the turn: it stays while another stop of it was taken or is on its way.
    pub(super) fn stop_failed(&mut self, turn: &str) {
        let another = self.0.pending.values().any(|pending| match pending {
            Pending::Interrupt { turn: other, .. } => other == turn,
            Pending::Stop => true,
            _ => false,
        });
        if let Some(open) = self.0.turn.as_mut().filter(|open| open.id == turn) {
            open.stopping = another || open.stopped;
        }
    }

    /// The tool took a stop.
    pub(super) fn stop_taken(&mut self, turn: Option<&str>) {
        let open = self.0.turn.as_mut();
        let open = open.filter(|open| turn.map_or(open.stopping, |turn| open.id == turn));
        if let Some(open) = open {
            open.stopped = true;
        }
    }

    /// A stop was sent for the open turn.
    pub(super) fn stopping(&self) -> bool {
        self.0.turn.as_ref().is_some_and(|turn| turn.stopping)
    }

    pub(super) fn compact(&mut self, step: &mut Step) {
        self.0.compacts += 1;
        let (generation, number) = (self.0.open.generation, self.0.compacts);
        let id = format!("{generation:08x}-c0de-4000-8000-{number:012x}");
        let line = wire::user_message(&id, "/compact", &[], "later");
        self.0.writes.push(step, WriteKind::Compact, line);
        self.0.given.push(Given {
            id,
            kind: GivenKind::Compact,
            state: GivenState::Written,
            write: step.writes.last().map_or(0, |write| write.id),
        });
    }

    pub(super) fn is_compaction(&self, id: &str) -> bool {
        let mut given = self.0.given.iter();
        given.any(|given| given.id == id && matches!(given.kind, GivenKind::Compact))
    }

    /// Our compaction is in the conversation and has not started: no other turn starts.
    pub(super) fn compaction_held(&self) -> bool {
        self.0.held.iter().any(|id| self.is_compaction(id))
    }

    /// The model is called for no instruction while our compaction waits to go on. We take it that
    /// a compaction calls it without saying so (no recording was made with the pieces of a text,
    /// `stream_event`): after a gap this is another turn, and the rest of ours is lost.
    pub(super) fn compaction_lost(&mut self, step: &mut Step, ids: &[String]) {
        if !(self.0.gap && ids.is_empty() && self.0.turn.is_none() && self.compaction_held()) {
            return;
        }
        for id in std::mem::take(&mut self.0.held) {
            if self.is_compaction(&id) {
                self.forget(&id);
                step.events.push(Event::CompactFailed {
                    message: String::new(),
                });
            } else {
                self.0.held.push(id);
            }
        }
    }

    /// `status` of the main conversation: a compaction starts or failed. One that worked is told
    /// by `compact_boundary`.
    pub(super) fn compact_status(&mut self, step: &mut Step, line: &wire::Line<'_>) {
        if line.parent_tool_use_id.is_some() {
            return;
        }
        if line.status.as_deref() == Some("compacting") {
            self.compacting(step);
        }
        let said: Option<wire::CompactStatus> = line.read();
        let Some(said) = said else {
            return;
        };
        if let Some(result) = said.compact_result {
            self.start_unseen(step);
            if result == "failed" {
                let error = said.compact_error.unwrap_or_default();
                self.compacted(step, Some(&error));
            }
        }
    }

    /// What became of a compaction is said, and its start is among the missing lines: ours is told
    /// from here on.
    fn start_unseen(&mut self, step: &mut Step) {
        let mut given = self.0.given.iter();
        if self.0.gap
            && self.0.turn.is_none()
            && given.any(|given| matches!(given.kind, GivenKind::Compact))
        {
            self.compacting(step);
        }
    }

    fn compacting(&mut self, step: &mut Step) {
        // The tool says it again while it works.
        if self.0.compaction.is_some() {
            return;
        }
        if self.0.turn.is_none() {
            if self.0.gap {
                // Its `started` may be among the missing lines.
                let mut given = self.0.given.iter();
                let ours = given.find(|given| matches!(given.kind, GivenKind::Compact));
                if let Some(id) = ours.map(|given| given.id.clone()) {
                    self.entered(step, &id);
                }
            }
            if self.compaction_held() {
                self.begin(step, TurnBy::User, true);
            } else {
                // The tool compacts by itself in a turn that runs.
                self.working(step, &[]);
            }
        }
        let Some(turn) = self.turn_id() else {
            return;
        };
        self.0.compactions += 1;
        let key = format!("{turn}/compaction-{}", self.0.compactions);
        self.0.compaction = Some(key.clone());
        step.events.push(Event::Item(ItemUpdate {
            key,
            turn: Some(turn),
            open: true,
            body: ChatItemBody::Compaction {
                status: ItemStatus::Running,
            },
        }));
    }

    /// `None` when it worked, else what the tool said.
    fn compacted(&mut self, step: &mut Step, failed: Option<&str>) {
        let status = match failed {
            None => ItemStatus::Done,
            Some(_) if self.stopping() => ItemStatus::Stopped,
            Some(_) => ItemStatus::Failed,
        };
        if let Some(key) = self.0.compaction.take() {
            step.events.push(Event::Closed { key, status });
        }
        if let Some(said) = failed {
            self.0.compact_error = Some(message(said));
        }
    }

    /// The messages it kept are sent again after this line.
    pub(super) fn compact_boundary(&mut self, step: &mut Step, line: &wire::Line<'_>) {
        if line.parent_tool_use_id.is_some() {
            return;
        }
        let said: Option<wire::Boundary> = line.read();
        let kept = said.and_then(|said| said.compact_metadata?.preserved_messages?.all_uuids);
        let kept = kept.unwrap_or_default();
        self.0.sent_again.extend(kept.iter().map(|id| short_id(id)));
        self.start_unseen(step);
        self.compacted(step, None);
    }

    pub(super) fn sent_again(&self, line: &wire::Line<'_>) -> bool {
        matches!(line.kind.as_deref(), Some("assistant" | "user"))
            && (line.uuid.as_deref())
                .is_some_and(|uuid| self.0.sent_again.contains(&short_id(uuid)))
    }

    /// The tool calls a failed or stopped compaction a success: how a turn then ends.
    pub(super) fn compaction_end(&self) -> Option<TurnEnd> {
        let error = self.0.compact_error.as_ref()?;
        let turn = self.0.turn.as_ref()?;
        if turn.stopping {
            return Some(TurnEnd::Interrupted);
        }
        (!turn.said).then(|| TurnEnd::Failed {
            reason: FailReason::Other,
            message: error.clone(),
        })
    }

    /// Ends what a compaction left in a turn that ends.
    pub(super) fn end_compaction(&mut self, step: &mut Step) {
        if let Some(key) = self.0.compaction.take() {
            let status = ItemStatus::Stopped;
            step.events.push(Event::Closed { key, status });
        }
        self.0.compact_error = None;
        self.0.sent_again.clear();
    }
}
