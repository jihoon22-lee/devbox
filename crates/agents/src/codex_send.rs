//! A Codex turn can end while the next instruction is in flight. Its notify cannot wait
//! for tmux, which can itself be waiting for the hook to return.
use crate::{
    hooks::CodexCompletionCandidate,
    model::{AgentTask, InstructionDelivery},
    service::{AgentsService, apply_event, now_ms},
    state::{AgentEvent, AgentState},
    tracker::{self, Binding},
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

type Turn = (String, String);

/// A send only samples the exact bound rollout. Never search the session tree on a send.
#[derive(Default)]
pub(crate) struct BeforeSend(Option<Turn>);

impl AgentsService {
    pub(crate) async fn codex_before_send(
        &self,
        task: &AgentTask,
        binding: &Binding,
    ) -> BeforeSend {
        let mut before = binding.thread_id.clone().zip(binding.turn_id.clone());
        if binding.rollout.is_some() && binding.thread_id.is_some() {
            let root = self.paths.home.join(".codex/sessions");
            let cwd = task.workdir.clone();
            let bound = binding.clone();
            let read = tokio::task::spawn_blocking(move || tracker::refresh(&root, &cwd, &bound));
            if let Ok(Ok(verified)) = read.await {
                before = verified.thread_id.zip(verified.turn_id);
            }
        }
        BeforeSend(before)
    }
}

/// The previous turn and at most one verified report held until the paste's outcome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PendingSend {
    instruction: String,
    before: Option<Turn>,
    held: Option<Held>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Held {
    thread: String,
    turn: String,
    started_ms: Option<i64>,
    offset: Option<u64>,
    rollout: Option<PathBuf>,
    from_launch: bool,
    message: Option<String>,
}

impl BeforeSend {
    pub(crate) fn reserve(self, instruction: String) -> Box<PendingSend> {
        Box::new(PendingSend {
            instruction,
            before: self.0,
            held: None,
        })
    }
}

impl PendingSend {
    pub(crate) fn precedes_send(&self, seen: &Binding) -> bool {
        self.before
            .as_ref()
            .is_some_and(|(thread, turn)| seen.matches(thread, turn))
            || self
                .held
                .as_ref()
                .is_some_and(|held| seen.matches(&held.thread, &held.turn))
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
    /// None rejects the report without a write. Some(false) stores only correlation state.
    pub(crate) fn codex_report(
        &mut self,
        task: &mut AgentTask,
        verified: Binding,
        candidate: CodexCompletionCandidate,
        from_launch: bool,
        instruction: (usize, Option<String>),
    ) -> Option<bool> {
        if !verified.matches(&candidate.thread_id, &candidate.turn_id)
            || candidate.cwd != task.workdir
        {
            return None;
        }
        self.remember_legacy_turn(task);
        let next = self.observe_turn(verified, from_launch)?;
        let current = task.codex_instruction();
        // A shorter list is a rolled-back reservation. A replacement in the same slot
        // is a different instruction even when both reservations have the same timestamp.
        let newer = current.0 >= instruction.0 && current != instruction;
        if let Some(pending) = &mut self.codex_send
            && current.1.as_ref() == Some(&pending.instruction)
            && (newer || pending.precedes_send(&next))
        {
            if pending.held.is_some() {
                return None;
            }
            // Keep only the verified metadata needed to recheck the turn and the same
            // bounded text the attention would hold. No payload, cwd or instruction text.
            pending.held = Some(Held {
                thread: candidate.thread_id,
                turn: candidate.turn_id,
                started_ms: next.turn_started_ms,
                offset: next.turn_offset,
                rollout: next.rollout,
                from_launch,
                message: candidate
                    .message
                    .as_deref()
                    .map(crate::limits::attention_message),
            });
            return Some(false);
        }
        if newer {
            self.remember_turn(&candidate.thread_id, &candidate.turn_id);
            return Some(false);
        }
        self.apply_report(
            task,
            next,
            candidate.thread_id,
            candidate.turn_id,
            candidate.message,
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
    ) -> Option<bool> {
        let pending = self.codex_send.take_if(|p| p.instruction == instruction)?;
        if delivery.is_some() {
            pending.retire(self);
            return Some(false);
        }
        let Some(held) = pending.held.filter(|_| unchanged) else {
            return Some(false);
        };
        let mut seen = self.clone();
        seen.thread_id = Some(held.thread.clone());
        seen.turn_id = Some(held.turn.clone());
        seen.turn_started_ms = held.started_ms;
        seen.turn_offset = held.offset;
        seen.rollout = held.rollout;
        let Some(next) = self.observe_turn(seen, held.from_launch) else {
            return Some(false);
        };
        Some(self.apply_report(task, next, held.thread, held.turn, held.message))
    }

    fn apply_report(
        &mut self,
        task: &mut AgentTask,
        mut next: Binding,
        thread: String,
        turn: String,
        message: Option<String>,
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
        if self.thread_id.is_some() && self.thread_id != next.thread_id {
            task.tokens = None;
            task.tokens_truncated = false;
        }
        // A newer turn can finish before tmux returns, or after a daemon restart where
        // no delivery result will arrive. Never send the instruction a second time.
        if let Some(pending) = next.codex_send.take() {
            pending.retire(&mut next);
        }
        next.remember_turn(&thread, &turn);
        *self = next;
        let now = now_ms();
        apply_event(
            task,
            &AgentEvent::SessionStarted { session_id: thread },
            now,
        );
        // A turn typed in the pane can end before a poll sees it start. Its notice
        // replaces the previous one even when the text is identical.
        if task.state == AgentState::Idle {
            task.attention = None;
        }
        apply_event(task, &AgentEvent::TurnComplete { message }, now)
    }
}
