//! Opening a conversation again. There is one way to do it, and the callers only differ in why
//! (`actor/reopen.rs` walks it).

use super::{actor::ActorMessage, model::*};
use crate::{
    model::{AgentTask, AgentsError},
    service::{AgentsService, Result},
};

/// How long a stop may stay unanswered before the tool counts as one that does not stop.
const STOP_MS: i64 = 10_000;
/// The same for an instruction that is neither confirmed nor answered with a turn.
const SENDING_MS: i64 = 30_000;

impl ChatRecord {
    pub(super) fn needs_new_task(&self) -> bool {
        self.bound_start_pending
            && (self.failure.is_some()
                || matches!(self.process, ChatProcess::Off | ChatProcess::Unknown))
    }

    /// The pending approval belongs to the first host alone. Attaching to it
    /// can still recover its Started record after a daemon restart.
    pub(super) fn check_reopen(&self) -> Result<()> {
        if self.bound_start_pending {
            return Err(AgentsError::ResumeUnavailable.into());
        }
        Ok(())
    }
}

/// Once a turn has opened, elapsed time alone cannot tell us the work stopped.
pub(super) fn timed_out_without_turn(since: i64, turn: bool, now_ms: i64) -> bool {
    !turn && now_ms.saturating_sub(since) > SENDING_MS
}

/// Why a conversation is opened again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReopenFor {
    /// `agents.reopen`: nothing that waits goes out.
    User,
    /// The same to change the answer about the folder's settings: a tool that is open and idle
    /// is ended for it.
    Trust,
    /// An instruction was to go out and the tool is off.
    Instruction,
    /// A chosen setting needs the tool to be opened again.
    Setting,
    /// The save authorizes a host change only while this version is enabled.
    Delegation(u32),
}

impl ReopenFor {
    /// The user asked for it and looks at the conversation.
    pub(crate) fn by_user(self) -> bool {
        matches!(self, ReopenFor::User | ReopenFor::Trust)
    }
}

/// What the answer to `agents.reopen` rests on.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Standing {
    pub generation: u32,
    pub process: ChatProcess,
    /// The task failed.
    pub failed: bool,
    pub turn: bool,
    pub requests: bool,
    /// When the accepted instruction that waits for its turn went out.
    pub awaiting_since: Option<i64>,
    /// When the oldest instruction that is being sent went out.
    pub sending_since: Option<i64>,
    /// The delivery of an instruction is not confirmed.
    pub unknown: bool,
    pub missing_link: bool,
    /// When the stop of the open turn was sent.
    pub stopping: Option<i64>,
    /// When the `Set` that is waited for went out.
    pub asked_since: Option<i64>,
    /// The same for the compaction.
    pub compacting_since: Option<i64>,
}

/// Whether the tool may be opened again. The daemon's own reasons come from `next_step`, so only
/// the user's is weighed here.
pub(crate) fn may_open(
    why: ReopenFor,
    s: &Standing,
    now_ms: i64,
) -> std::result::Result<(), AgentsError> {
    // Its preparation never ended, and no tool was ever started.
    if s.generation == 0 {
        return Err(AgentsError::ResumeUnavailable);
    }
    let longer = |since: Option<i64>, limit| since.is_some_and(|at| now_ms - at > limit);
    let gone = matches!(s.process, ChatProcess::Off | ChatProcess::Unknown) || s.failed;
    let sent = [s.sending_since, s.awaiting_since, s.compacting_since];
    let unanswered = sent
        .into_iter()
        .flatten()
        .any(|since| timed_out_without_turn(since, s.turn, now_ms));
    // A turn shows that an instruction or the compaction arrived, and nothing of a setting.
    let stuck = longer(s.stopping, STOP_MS) || longer(s.asked_since, SENDING_MS) || unanswered;
    // Only the tool's own record can tell whether an unconfirmed instruction arrived.
    let idle = s.process == ChatProcess::On
        && !s.turn
        && !s.requests
        && s.awaiting_since.is_none()
        && s.sending_since.is_none();
    let settled = s.asked_since.is_none() && s.compacting_since.is_none();
    let idle_too = idle && settled && (s.unknown || s.missing_link || why == ReopenFor::Trust);
    if !why.by_user() || gone || stuck || idle_too {
        Ok(())
    } else if s.process == ChatProcess::On && !idle {
        // What `agents.submit` would call busy too, but for a `direct` that is not sent yet.
        Err(AgentsError::TurnRunning {})
    } else {
        Err(AgentsError::ChatOpen {})
    }
}

impl ReopenChat {
    pub(super) fn why(&self) -> ReopenFor {
        if self.ask_again {
            ReopenFor::Trust
        } else {
            ReopenFor::User
        }
    }
}

impl AgentsService {
    /// Answers once the new generation is stored; what fails later shows as the task's state.
    pub async fn reopen(&self, p: ReopenChat) -> Result<AgentTask> {
        let (id, generation, why) = (p.id.clone(), p.generation, p.why());
        let (stop_running, confirmed) = (p.stop_running, p.confirmed.clone());
        // The actor that did the first check can leave before the hold.
        let trust = p.trust.clone();
        let opened = self
            .chats
            .ask(&id, |reply| ActorMessage::Reopen { request: p, reply })
            .await?;
        if let Some(task) = opened {
            return Ok(task);
        }
        // A tool is still there with what it runs, or the user has confirmed what ends.
        let task = self.get(&id).await?;
        let held = self
            .hold_chat(&task, stop_running, confirmed.as_deref())
            .await?;
        let present = self.get(&id).await?.chat.map_or(0, |chat| chat.generation);
        if present != generation {
            return Err(AgentsError::ChatChanged {
                generation: present,
            }
            .into());
        }
        held.reopen(why, trust).await?;
        self.get(&id).await
    }
}
