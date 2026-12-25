//! Lines that are missing, and closing. After a gap the tool is asked what is so now and only
//! what it says is settled; a tool that still works is stopped before its input is closed.

use super::turn::{GivenKind, GivenState};
use super::{Pending, Session, wire, work};
use crate::adapter::{Event, ProcessStep, Step, TurnBy, TurnEnd, WriteKind};
use crate::model::SettingKey;
use serde_json::json;

impl Session {
    /// Lines are missing: asks the tool what is so now. Settles nothing before the answer.
    /// `too_long`: one line, and it may be the very answer. Asked for again and again it would
    /// never end, so after the second such line in a row only `gap` stays.
    pub(super) fn ask_what_is_so(&mut self, step: &mut Step, too_long: bool) {
        if !self.is_open() || self.0.left.is_some() || self.0.asked_to_end {
            return;
        }
        self.0.gap = true;
        // The lines that told the mode from before a plan may be the missing ones.
        self.0.before_plan = None;
        match self.asked_again().filter(|_| too_long) {
            Some(true) => self.forget_asked(),
            waited => self.question(step, waited.is_some()),
        }
        self.set_again(step);
    }

    /// The tool's list of waiting requests opens a card that was closed while it still waited.
    pub(super) fn ask_about_requests(&mut self, step: &mut Step) {
        if self.is_open() && self.0.left.is_none() && !self.0.asked_to_end {
            self.question(step, self.asked_again() == Some(true));
        }
    }

    /// The `again` of the question that waits for its answer.
    fn asked_again(&self) -> Option<bool> {
        self.0.pending.values().find_map(|pending| match pending {
            Pending::Gap { again, .. } => Some(*again),
            _ => None,
        })
    }

    /// Their answers may have been in the gap, and then they would never be asked again.
    fn forget_asked(&mut self) {
        let asked = |p: &Pending| matches!(p, Pending::Context(_) | Pending::Work(_));
        self.0.pending.retain(|_, pending| !asked(pending));
    }

    fn question(&mut self, step: &mut Step, again: bool) {
        self.forget_asked();
        (self.0.pending).retain(|_, pending| !matches!(pending, Pending::Gap { .. }));
        let request = json!({"subtype": "initialize", "hooks": null});
        let pending = Pending::Gap {
            closed: Vec::new(),
            again,
        };
        let kind = WriteKind::Protocol {
            again: String::new(),
        };
        self.ask(step, pending, kind, request);
    }

    /// Asks again while only background work may be running and the turn may be over.
    pub(super) fn ask_if_unsure(&mut self, step: &mut Step) {
        if self.0.unsure && !self.0.asked_to_end {
            self.question(step, self.asked_again() == Some(true));
        }
    }

    /// A request closed after a question was written is not opened by its answer.
    pub(super) fn closed_request(&mut self, wire: &str) {
        for pending in self.0.pending.values_mut() {
            if let Pending::Gap { closed, .. } = pending {
                closed.push(wire.to_owned());
            }
        }
    }

    pub(super) fn gap_answered(
        &mut self,
        step: &mut Step,
        closed: &[String],
        listed: Option<&[wire::ControlRequest]>,
        reply: Result<Option<&str>, String>,
    ) {
        let Ok(Some(body)) = reply else {
            return;
        };
        let answer: wire::Initialized = serde_json::from_str(body).unwrap_or_default();
        // Without a list nothing is said of the requests, and no card is touched.
        if let Some(listed) = listed {
            self.reconcile_listed(step, closed, listed);
        }
        self.settle(step, &answer);
    }

    fn reconcile_listed(
        &mut self,
        step: &mut Step,
        closed: &[String],
        listed: &[wire::ControlRequest],
    ) {
        let listed: Vec<(&str, wire::CanUseTool)> = listed
            .iter()
            .filter_map(|line| {
                let id = line.request_id.as_deref()?;
                let request = line.request.as_ref();
                let request = request.and_then(|raw| serde_json::from_str(raw.get()).ok());
                (!closed.iter().any(|closed| closed == id))
                    .then(|| (id, request.unwrap_or_default()))
            })
            .collect();
        let waiting: Vec<wire::ToolRequest> = listed
            .iter()
            .map(|(request_id, request)| wire::ToolRequest {
                request_id,
                request,
            })
            .collect();
        self.reconcile(step, &waiting);
    }

    fn settle(&mut self, step: &mut Step, answer: &wire::Initialized) {
        self.0.crons = work::crons(answer.work_in_flight.as_ref());
        // A lost line may have told it, such as the one after an approved plan. A change that
        // waits is told by its own answer.
        let mut waiting = self.0.pending.values().filter_map(Pending::sets);
        if !waiting.any(|key| key == SettingKey::Permission) {
            self.tell_changed(step, None, answer.current_permission_mode.clone());
        }
        if answer.session_state.as_deref() == Some("idle") {
            return self.settle_idle(step);
        }
        // "running" also while only a subagent in the background works, so no turn is closed.
        let work = answer.work_in_flight.as_ref();
        let background = work.and_then(|work| work.background_tasks).unwrap_or(0);
        if self.0.turn.is_some() && background > 0 {
            self.0.unsure = true;
        }
    }

    /// The tool is done with all it had accepted. What it has not may be a line it has not read.
    fn settle_idle(&mut self, step: &mut Step) {
        self.0.gap = false;
        self.0.unsure = false;
        let held = std::mem::take(&mut self.0.held);
        let mut ended = !held.is_empty();
        for id in held {
            if self.is_compaction(&id) {
                self.begin(step, TurnBy::User, true);
                self.end_turn(step, TurnEnd::Quiet);
            } else {
                step.events.push(Event::Finished { instruction: id });
            }
        }
        if self.0.turn.is_some() {
            let end = if self.stopping() {
                TurnEnd::Interrupted
            } else {
                TurnEnd::Quiet
            };
            self.end_turn(step, end);
            ended = true;
        }
        (self.0.given).retain(|given| given.state != GivenState::Accepted);
        if ended {
            self.0.blocked = None;
            self.0.api_error = None;
            self.ask_context(step);
        }
    }

    /// A line of the model that is not `requesting`. After a gap one that names no instruction
    /// may still be the answer to one of ours whose start was in the gap; `requesting` of such a
    /// turn always names it.
    pub(super) fn spoke(&mut self, step: &mut Step, ids: &[String]) {
        let mut given = self.0.given.iter();
        let waiting = given.any(|given| {
            given.state != GivenState::Accepted && !matches!(given.kind, GivenKind::Compact)
        });
        if self.0.gap
            && waiting
            && ids.is_empty()
            && self.0.turn.is_none()
            && self.0.held.is_empty()
        {
            self.begin(step, TurnBy::User, false);
        }
        self.working(step, ids);
    }

    /// Anything the tool may still be doing or be about to do for us.
    fn busy(&self) -> bool {
        self.0.turn.is_some()
            || !self.0.held.is_empty()
            || !self.0.asked.is_empty()
            || (self.0.given.iter()).any(|given| given.state != GivenState::Accepted)
    }

    pub(super) fn close(&mut self, step: &mut Step) {
        // A tool that left was already asked to end.
        if self.0.left.is_some() {
            self.0.closing = true;
            return;
        }
        if !self.is_open() {
            self.0.closing = true;
            self.0.asked_to_end = true;
            step.process = Some(self.ending());
            return;
        }
        if std::mem::replace(&mut self.0.closing, true) || !self.busy() {
            return;
        }
        // Only closing its input, the tool would finish its work and call the model once more.
        if let Some(turn) = &mut self.0.turn {
            turn.stopping = true;
        }
        let request = json!({"subtype": "interrupt", "cancel_queued": true});
        let kind = WriteKind::Protocol {
            again: String::new(),
        };
        self.ask(step, Pending::Stop, kind, request);
    }

    /// Only closing its input, a tool with something in the background waits for it and calls the
    /// model once more.
    fn ending(&self) -> ProcessStep {
        if self.background() {
            ProcessStep::Terminate
        } else {
            ProcessStep::CloseInput
        }
    }

    /// Closes the input once, at the first step after `Close` with nothing left to wait for.
    pub(super) fn end_input(&mut self, step: &mut Step) {
        let stop = (self.0.pending.values()).any(|p| matches!(p, Pending::Stop));
        if self.0.closing
            && !self.0.asked_to_end
            && self.0.left.is_none()
            && self.is_open()
            && !stop
            && !self.busy()
        {
            self.0.asked_to_end = true;
            step.process = Some(self.ending());
        }
    }
}
