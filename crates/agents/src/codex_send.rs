//! A Codex turn can end while the next instruction is in flight. Its notify cannot wait
//! for tmux, which can itself be waiting for the hook to return.
use crate::{
    hooks::CodexCompletionCandidate,
    lifecycle::Switch,
    model::{AgentTask, InstructionDelivery},
    service::{AgentsService, apply_event, now_ms},
    state::{AgentEvent, AgentState},
    tracker::{self, Binding, FileId, Samples, Stamp},
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[path = "codex_evidence.rs"]
mod evidence;
use evidence::{Side, sent_since};

type Turn = (String, String);

/// The bound rollout is the only file whose contents a send may inspect.
#[derive(Default)]
pub(crate) struct BeforeSend {
    before: Option<Turn>,
    ready: Option<Box<Ready>>,
}

/// Only the final, checked Ready pane supplies this boundary. Keep it through delivery
/// until a new turn completes, even if this launch has yet to identify its conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Ready {
    checked_ms: i64,
    file: Option<BoundFile>,
    #[serde(default, skip_serializing_if = "Samples::is_empty")]
    samples: Samples,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    instruction: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ended: Option<Box<Held>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct BoundFile {
    thread: String,
    file: FileId,
    /// Unavailable if only the previously verified file identity survived.
    end: Option<u64>,
}

impl Switch {
    fn report(from_launch: bool, ready: Option<&Ready>, now_ms: i64) -> Self {
        if !from_launch {
            Self::Never
        } else if let Some(ready) = ready {
            Self::Proven {
                checked_ms: ready.checked_ms,
            }
        } else {
            Self::ByClock { now_ms }
        }
    }
}

impl AgentsService {
    pub(crate) async fn codex_before_send(
        &self,
        task: &AgentTask,
        binding: &Binding,
        samples: Samples,
    ) -> BeforeSend {
        let mut before = binding.thread_id.clone().zip(binding.turn_id.clone());
        let mut file = None;
        if let (Some(path), Some(thread)) = (binding.rollout.clone(), binding.thread_id.clone()) {
            let root = self.paths.home.join(".codex/sessions");
            let cwd = task.workdir.clone();
            let bound = binding.clone();
            let read = tokio::task::spawn_blocking(move || {
                let stamp = Stamp::bound(&root, &path)?;
                let verified = tracker::refresh(&root, &cwd, &bound).ok();
                Some((stamp, verified))
            });
            if let Ok(Some((stamp, verified))) = read.await {
                file = Some(BoundFile {
                    thread,
                    file: stamp.file,
                    end: Some(stamp.len),
                });
                if let Some(verified) = verified {
                    before = verified.thread_id.zip(verified.turn_id);
                }
            } else if let Some(stamp) = &binding.rollout_stamp {
                file = Some(BoundFile {
                    thread,
                    file: stamp.file.clone(),
                    end: None,
                });
            }
        }
        // Sample immediately before the final pane check. The previous turn can
        // still be writing its rollout during the first capture's redraw delay.
        BeforeSend {
            before,
            ready: Some(Box::new(Ready {
                checked_ms: now_ms(),
                file,
                samples,
                instruction: String::new(),
                ended: None,
            })),
        }
    }
}

/// The previous turn and at most one verified report held until the paste's outcome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PendingSend {
    instruction: String,
    before: Option<Turn>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ready: Option<Box<Ready>>,
    held: Option<Held>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Held {
    thread: String,
    turn: String,
    started_ms: Option<i64>,
    offset: Option<u64>,
    rollout: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stamp: Option<Box<Stamp>>,
    from_launch: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    from_chat: bool,
    message: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    unproven: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    written_ms: Option<i64>,
}

impl Held {
    fn conflicts_with(&self, thread: Option<&str>) -> bool {
        self.from_launch && thread.is_some_and(|t| t != self.thread)
    }

    fn verified(
        seen: Binding,
        candidate: CodexCompletionCandidate,
        from_launch: bool,
        unproven: bool,
        now_ms: i64,
    ) -> Self {
        // Retain no input text. Only a failed paste may need the bounded reply.
        let written_ms = seen
            .rollout_stamp
            .as_ref()
            .and_then(|s| s.modified_ms)
            .filter(|&at| at <= now_ms);
        Self {
            thread: candidate.thread_id,
            turn: candidate.turn_id,
            started_ms: seen.turn_started_ms,
            offset: seen.turn_offset,
            rollout: seen.rollout,
            stamp: seen.rollout_stamp,
            from_launch,
            from_chat: seen.from_chat,
            unproven,
            written_ms,
            message: candidate
                .message
                .as_deref()
                .filter(|text| !text.trim().is_empty())
                .map(crate::limits::attention_message),
        }
    }

    fn bind(&mut self, binding: &mut Binding) {
        binding.from_chat = self.from_chat;
        binding.thread_id = Some(self.thread.clone());
        binding.turn_id = Some(self.turn.clone());
        binding.turn_offset = self.offset;
        binding.rollout = self.rollout.take();
        binding.rollout_stamp = self.stamp.take();
    }
}

impl BeforeSend {
    pub(crate) fn reserve(mut self, instruction: String) -> Box<PendingSend> {
        if let Some(ready) = &mut self.ready {
            ready.instruction.clone_from(&instruction);
        }
        Box::new(PendingSend {
            instruction,
            before: self.before,
            ready: self.ready,
            held: None,
        })
    }
}

impl PendingSend {
    fn known(&self, seen: &Binding) -> bool {
        self.before
            .as_ref()
            .is_some_and(|(thread, turn)| seen.matches(thread, turn))
            || self
                .held
                .as_ref()
                .is_some_and(|held| seen.matches(&held.thread, &held.turn))
    }

    pub(crate) fn precedes_at(&self, seen: &Binding, now_ms: i64) -> bool {
        self.known(seen)
            || self
                .ready
                .as_ref()
                .is_some_and(|r| r.precedes_at(seen, now_ms))
    }

    fn retire(self, binding: &mut Binding) {
        if let Some((thread, turn)) = self.before {
            binding.remember_turn(&thread, &turn);
        }
        if let Some(held) = self.held {
            binding.remember_turn(&held.thread, &held.turn);
        }
    }
}

impl Binding {
    // An earlier timestamp alone cannot undo a verified append to this launch's bound file.
    pub(crate) fn appended_since_send(&self, stamp: &Stamp, offset: u64) -> bool {
        let pending = self.codex_send.as_ref().and_then(|p| p.ready.as_deref());
        pending
            .or(self.codex_ready.as_deref())
            .and_then(|r| r.file.as_ref())
            .is_some_and(|bound| {
                self.launch_id.is_some()
                    && self.thread_id.as_ref() == Some(&bound.thread)
                    && bound.file.matches(&stamp.file)
                    && bound.end.is_some_and(|end| offset >= end)
            })
    }

    pub(crate) fn unproven_end(&self, task: &AgentTask) -> bool {
        self.codex_ready.as_ref().is_some_and(|r| r.ended.is_some())
            && self.codex_send.is_none()
            && task.state == AgentState::Running
            && task.attention.is_none()
    }

    /// Consume the evidence once, after the writer rechecked the pane's snapshot.
    pub(crate) fn quiet_end(&mut self, task: &mut AgentTask) -> bool {
        if self.awaits_first_instruction(task) {
            self.resumed_session = false;
            return true;
        }
        if !self.unproven_end(task) {
            return false;
        }
        let Some(ready) = self.codex_ready.take() else {
            return false;
        };
        let Some(mut ended) = ready.ended else {
            return false;
        };
        // A different report may have occupied the pending send's held slot.
        self.remember_turn(&ended.thread, &ended.turn);
        ended.bind(self);
        // The report's start clock is untrusted, even if it is far in the future.
        self.turn_started_ms = self.turn_started_ms.max(Some(ready.checked_ms));
        self.report_session(task, ended.thread, ended.from_launch, now_ms());
        true
    }

    pub(crate) fn precedes_delivery(&self, seen: &Binding, now_ms: i64) -> bool {
        self.codex_ready
            .as_ref()
            .is_some_and(|ready| ready.precedes_at(seen, now_ms))
    }

    /// None rejects the report without a write. Some(false) stores only correlation state.
    pub(crate) fn codex_report(
        &mut self,
        task: &mut AgentTask,
        verified: Binding,
        candidate: CodexCompletionCandidate,
        from_launch: bool,
        instruction: (usize, Option<String>),
        now_ms: i64,
    ) -> Option<bool> {
        if !verified.matches(&candidate.thread_id, &candidate.turn_id)
            || candidate.cwd != task.workdir
            || (!from_launch && self.thread_id.is_some() && self.thread_id != verified.thread_id)
        {
            return None;
        }
        self.remember_legacy_turn(task);
        if !self.accepts_turn(&verified) {
            return None;
        }

        let judge = |ready: &Ready| {
            let own = sent_since(task, &ready.instruction, candidate.last_input.as_deref());
            ready.side(&verified, own, now_ms)
        };
        let earlier = self.codex_ready.as_deref().map(judge);
        if earlier == Some(Side::Before) {
            self.remember_turn(&candidate.thread_id, &candidate.turn_id);
            return Some(false);
        }
        let current = task.codex_instruction();
        // A shorter list is a rolled-back reservation. A replacement in the same slot
        // is a different instruction even when both reservations have the same timestamp.
        let newer = current.0 >= instruction.0 && current != instruction;
        let mut pending = self
            .codex_send
            .as_deref_mut()
            .filter(|p| current.1.as_ref() == Some(&p.instruction));
        let before = newer || pending.as_deref().is_some_and(|p| p.known(&verified));
        let ready = pending.as_deref_mut().and_then(|p| p.ready.as_deref_mut());
        let side = if before {
            Some(Side::Before)
        } else {
            ready.as_deref().map(judge).or(earlier)
        };
        let boundary = ready.or(self.codex_ready.as_deref_mut());
        if matches!(side, Some(Side::Before | Side::Unknown)) {
            let report = Held::verified(
                verified,
                candidate,
                from_launch,
                earlier == Some(Side::Unknown),
                now_ms,
            );
            let marked = side == Some(Side::Unknown)
                && boundary.is_some_and(|r| r.keep_end(report.clone(), now_ms));
            if marked && report.conflicts_with(self.thread_id.as_deref()) {
                let mut switch = report.clone();
                switch.message = None;
                self.codex_switch = Some(Box::new(switch));
            }
            if let Some(p) = pending {
                if p.held.is_some() {
                    return marked.then_some(false);
                }
                if p.ready.is_some() || newer {
                    p.held = Some(report);
                    return Some(false);
                }
            }
            self.remember_turn(&report.thread, &report.turn);
            return Some(false);
        }
        let switch = Switch::report(from_launch, boundary.as_deref(), now_ms);
        let next = self.observe_turn(verified, switch)?;
        self.apply_report(
            task,
            next,
            candidate.thread_id,
            candidate.turn_id,
            candidate.message,
            from_launch,
        )
        .then_some(true)
    }

    /// Keep the new instruction's ownership even on uncertain delivery. Only a confirmed
    /// unsent paste rolls back, releasing the older report in that same transaction.
    pub(crate) fn settle_codex_send(
        &mut self,
        task: &mut AgentTask,
        instruction: &str,
        delivery: Option<InstructionDelivery>,
        unchanged: bool,
        now_ms: i64,
    ) -> Option<bool> {
        let mut pending = self.codex_send.take_if(|p| p.instruction == instruction)?;
        if delivery.is_some() {
            if let Some(ready) = pending.ready.take() {
                // Older bindings have the evidence only on the retiring boundary.
                if self.codex_switch.is_none() {
                    self.codex_switch = self
                        .codex_ready
                        .take()
                        .and_then(|r| r.ended)
                        .filter(|h| h.conflicts_with(self.thread_id.as_deref()));
                }
                self.codex_ready = Some(ready);
            }
            pending.retire(self);
            return Some(false);
        }
        let Some(mut held) = pending.held.filter(|_| unchanged) else {
            return Some(false);
        };
        if held.unproven {
            self.remember_turn(&held.thread, &held.turn);
            if let Some(ready) = &mut self.codex_ready {
                ready.keep_end(held, now_ms);
            }
            return Some(false);
        }
        let mut seen = self.clone();
        held.bind(&mut seen);
        seen.turn_started_ms = held.started_ms;
        let switch = Switch::report(held.from_launch, self.codex_ready.as_deref(), now_ms);
        let Some(next) = self.observe_turn(seen, switch) else {
            return Some(false);
        };
        Some(self.apply_report(
            task,
            next,
            held.thread,
            held.turn,
            held.message,
            held.from_launch,
        ))
    }

    // The same verified launch owns an immediate end, a held report and a confirmed switch.
    pub(crate) fn report_session(
        &mut self,
        task: &mut AgentTask,
        thread: String,
        from_launch: bool,
        now: i64,
    ) {
        let previous = task.session_id.clone();
        if previous.as_ref().is_some_and(|id| id != &thread) {
            task.tokens = None;
            task.tokens_truncated = false;
        }
        apply_event(
            task,
            &AgentEvent::SessionStarted { session_id: thread },
            now,
        );
        if from_launch {
            self.codex_switch = None;
            self.record_switch(task, previous);
        }
    }

    /// A quiet end that never got its pane check can propose a session, not complete a turn.
    pub(crate) fn pending_switch(&self) -> Option<Self> {
        let ready = self.codex_send.as_ref().and_then(|p| p.ready.as_deref());
        let end = ready
            .into_iter()
            .chain(self.codex_ready.as_deref())
            .filter_map(|r| r.ended.as_deref())
            .chain(self.codex_switch.as_deref())
            .find(|h| self.launch_id.is_some() && h.conflicts_with(self.thread_id.as_deref()))?;
        let mut candidate = self.clone();
        end.clone().bind(&mut candidate);
        candidate.turn_started_ms = end.started_ms;
        Some(candidate)
    }

    fn apply_report(
        &mut self,
        task: &mut AgentTask,
        mut next: Binding,
        thread: String,
        turn: String,
        message: Option<String>,
        from_launch: bool,
    ) -> bool {
        if task.tool_exited
            || !matches!(
                task.state,
                AgentState::Preparing
                    | AgentState::Running
                    | AgentState::Waiting
                    | AgentState::Idle
            )
        {
            return false;
        }
        // A newer turn can finish before tmux returns, or after a daemon restart where
        // no delivery result will arrive. Never send the instruction a second time.
        if let Some(pending) = next.codex_send.take() {
            pending.retire(&mut next);
        }
        next.codex_ready = None;
        next.remember_turn(&thread, &turn);
        *self = next;
        let now = now_ms();
        self.report_session(task, thread, from_launch, now);
        // A turn typed in the pane can end before a poll sees it start. Its notice
        // replaces the previous one even when the text is identical.
        if task.state == AgentState::Idle {
            task.attention = None;
        }
        apply_event(task, &AgentEvent::TurnComplete { message }, now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsampled_clock_ties_and_reversal_do_not_exclude_a_turn() {
        let root = tempfile::tempdir().expect("owned");
        let path = root.path().join("rollout-owned.jsonl");
        std::fs::write(&path, "owned metadata").expect("fixture");
        let mut stamp = Stamp::bound(root.path(), &path).expect("stamp");
        let checked_ms = now_ms();
        stamp.modified_ms = Some(checked_ms);
        stamp.usage_after_start = true;
        let mut seen = Binding::new(1);
        seen.rollout_stamp = Some(Box::new(stamp));
        seen.turn_offset = Some(0);
        seen.turn_started_ms = Some(checked_ms);
        let mut ready = Ready {
            checked_ms,
            file: None,
            samples: Samples::default(),
            instruction: String::new(),
            ended: None,
        };
        assert!(!ready.precedes_send(&seen), "same millisecond");
        ready.checked_ms += 60_000;
        assert!(
            !ready.precedes_send(&seen),
            "wall clock moved behind the send"
        );
    }
}

#[cfg(all(test, unix))]
#[path = "codex_order_matrix_tests.rs"]
mod order_matrix;
