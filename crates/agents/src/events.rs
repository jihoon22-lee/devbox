use crate::{
    AgentsAttentionTopic, AgentsChangedTopic,
    hooks::HookSource,
    model::{AgentTask, AgentsAttention, AgentsChanged, Attention, PreviousIdleAttention},
    state::{self, AgentEvent, AgentState},
};
use devbox_core::Hub;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Announcement {
    Normal,
    Claude,
    Deferred,
}
impl Announcement {
    pub(crate) fn for_hook(source: HookSource, events: &[AgentEvent]) -> Self {
        match source {
            HookSource::Claude => Self::Claude,
            // pi can ask about trust even in an already trusted folder and go on at once.
            HookSource::Pi
                if events.iter().any(|event| {
                    matches!(event, AgentEvent::NeedsInput { message }
                    if message == crate::plugin_event::PI_TRUST_COPY)
                }) =>
            {
                Self::Deferred
            }
            _ => Self::Normal,
        }
    }

    /// Claude can replace a live approval with another approval or a teammate's
    /// question. Only approvals have a tool ending to track in memory.
    pub(crate) fn renewed(self, task: &AgentTask, previous: u64) -> bool {
        self == Self::Claude
            && task.state == AgentState::Waiting
            && task
                .attention
                .as_ref()
                .is_some_and(|a| a.kind == "input" && a.seq.is_some_and(|seq| seq != previous))
    }
}

pub(crate) fn changed_id(hub: &Hub, id: &str, rev: u64) {
    hub.publish::<AgentsChangedTopic>(
        rev,
        &AgentsChanged {
            rev: rev.to_string(),
            id: id.to_owned(),
        },
    );
}

pub(crate) fn changed(hub: &Hub, task: &AgentTask, rev: u64, entered_attention: bool) {
    changed_id(hub, &task.id, rev);
    if entered_attention && state::is_attention(task.state) {
        announce(hub, task, rev);
    }
}
/// The notice that `task` needs the user, which the app shows and may raise as a notification.
pub(crate) fn announce(hub: &Hub, task: &AgentTask, rev: u64) {
    hub.publish::<AgentsAttentionTopic>(
        rev,
        &AgentsAttention {
            kind: task.attention.as_ref().map(|a| a.kind.clone()),
            id: task.id.clone(),
            state: task.state,
            at_ms: task.attention.as_ref().map(|a| a.at_ms),
            seq: task.attention.as_ref().and_then(|a| a.seq),
            message: task
                .attention
                .as_ref()
                .map(|a| a.message.clone())
                .unwrap_or_default(),
            title: Some(task.title.clone()),
            profile: Some(task.profile.clone()),
            project_id: task.project_id.clone(),
            request: task.attention.as_ref().and_then(|a| a.request),
        },
    );
}
pub(crate) fn apply_event(t: &mut AgentTask, event: &AgentEvent, now: i64) -> bool {
    if matches!(event, AgentEvent::Standby | AgentEvent::ScreenIdle)
        && t.state == AgentState::Waiting
        && t.attention.as_ref().is_some_and(|a| a.kind == "input")
    {
        return false;
    }
    if matches!(event, AgentEvent::OutputWaiting { .. })
        && !matches!(t.state, AgentState::Running | AgentState::Idle)
    {
        return false;
    }
    // Only a wait resumes. Claude's tool endings get here only when they end the wait's
    // last approval (see `approvals`); output observation only resumes its own waits
    // (see `watch::eligible`).
    if matches!(event, AgentEvent::OutputResumed) && t.state != AgentState::Waiting {
        return false;
    }
    if matches!(event, AgentEvent::IdleDialogDismissed) && !t.waiting_from_idle_output() {
        return false;
    }
    if t.state == AgentState::Closed {
        return false;
    }
    let ended = matches!(
        event,
        AgentEvent::Exited { .. }
            | AgentEvent::SetupFailed { .. }
            | AgentEvent::SessionLost
            | AgentEvent::ClaudeConversationMissing { .. }
            | AgentEvent::Closed { .. }
    );
    if t.tool_exited && !ended && !matches!(event, AgentEvent::UserReview) {
        return false;
    }
    let exit_changed = ended && !t.tool_exited;
    t.tool_exited |= ended;
    // A first instruction still queued for a tool that ended, or a task that closes, never goes.
    let unsent = ended && crate::first_instruction::cancel(t, now);
    let mut updated = exit_changed
        || unsent
        || matches!(
            event,
            AgentEvent::PromptSubmitted | AgentEvent::UserInstructed
        ) && matches!(
            t.state,
            AgentState::Running | AgentState::Waiting | AgentState::Idle
        );
    let previous_state = t.state;
    let mut transitioned = false;
    if let AgentEvent::SessionStarted { session_id } = event
        && t.session_id.as_ref() != Some(session_id)
    {
        // A late session id advances activity, but the old wait still owns its snooze.
        if t.state == AgentState::Waiting
            && let Some(note) = &mut t.attention
        {
            note.seq.get_or_insert(t.activity_seq);
        }
        t.session_id = Some(session_id.clone());
        updated = true;
    }
    if let Some(next) = state::next(t.state, event) {
        transitioned = true;
        t.state = next;
        t.reason = state::fail_reason(event);
        updated = true;
    }
    if matches!(event, AgentEvent::ClaudeConversationMissing { .. })
        && t.reason.as_deref() != Some(crate::claude_recovery::REASON)
    {
        t.reason = Some(crate::claude_recovery::REASON.into());
        updated = true;
    }
    // A Stop settles even a live request. Only an actual reply is a result.
    let answer = match event {
        AgentEvent::TurnComplete { message } => message.as_deref().filter(|s| !s.trim().is_empty()),
        _ => None,
    };
    // A repeated empty Stop is not another turn and must not hide the last answer.
    if previous_state == AgentState::Idle
        && matches!(event, AgentEvent::TurnComplete { .. })
        && answer.is_none()
        && t.attention.as_ref().is_some_and(|a| a.kind == "idle")
    {
        return false;
    }
    let message = match event {
        AgentEvent::ClaudeConversationMissing { .. } => {
            Some(crate::claude_recovery::MESSAGE.into())
        }
        AgentEvent::NeedsInput { message } if t.state == AgentState::Waiting => {
            Some(crate::limits::attention_message(message))
        }
        AgentEvent::TurnComplete { .. } if t.state == AgentState::Idle => Some(
            crate::limits::attention_message(answer.unwrap_or("다음 지시를 기다립니다")),
        ),
        AgentEvent::OutputWaiting { reason } if t.state == AgentState::Waiting => Some(
            reason
                .as_deref()
                .map(crate::limits::attention_message)
                .filter(|m| !m.is_empty())
                .unwrap_or_else(|| "입력을 기다립니다".into()),
        ),
        // The notice says what happened; the other failures show their reason's code.
        AgentEvent::SessionMismatch if t.state == AgentState::Failed => {
            Some("도구가 이 작업의 대화가 아닌 다른 대화를 열었습니다".into())
        }
        _ => None,
    };
    if matches!(event, AgentEvent::IdleDialogDismissed) && transitioned {
        t.attention = t.attention.take().and_then(|a| match a.previous_idle? {
            PreviousIdleAttention::Absent => None,
            PreviousIdleAttention::Notice {
                message,
                at_ms,
                kind,
                seq,
            } => Some(Attention {
                kind: match kind.as_deref() {
                    None | Some("idle") => "idle",
                    Some(k @ ("estimatedIdle" | "standby")) => k,
                    _ => return None,
                }
                .into(),
                message,
                at_ms,
                seq,
                previous_idle: None,
                request: None,
            }),
        });
    } else if state::is_attention(t.state) && (transitioned || message.is_some()) {
        let message = message.unwrap_or_else(|| {
            t.reason
                .clone()
                .unwrap_or_else(|| "다음 지시를 기다립니다".into())
        });
        let kind = match t.state {
            AgentState::Waiting if matches!(event, AgentEvent::OutputWaiting { .. }) => "output",
            AgentState::Waiting => "input",
            AgentState::Idle if matches!(event, AgentEvent::ScreenIdle) => "estimatedIdle",
            AgentState::Idle if answer.is_none() => "standby",
            AgentState::Idle => "idle",
            _ => "failed",
        };
        let attention_changed = t
            .attention
            .as_ref()
            .is_none_or(|a| a.message != message || a.kind != kind);
        if attention_changed {
            updated = true;
        }
        if transitioned || attention_changed {
            let previous_idle = (previous_state == AgentState::Idle
                && matches!(event, AgentEvent::OutputWaiting { .. }))
            .then(|| match t.attention.take() {
                Some(a) => PreviousIdleAttention::Notice {
                    message: a.message,
                    at_ms: a.at_ms,
                    kind: (a.kind != "idle").then_some(a.kind),
                    seq: a.seq,
                },
                None => PreviousIdleAttention::Absent,
            });
            t.attention = Some(Attention {
                request: None,
                previous_idle,
                kind: kind.into(),
                message,
                at_ms: now,
                seq: Some(t.activity_seq.wrapping_add(1)),
            });
        }
    } else if transitioned {
        t.attention = None;
    }
    if updated {
        t.activity_seq = t.activity_seq.wrapping_add(1);
        t.updated_ms = now;
    }
    updated
}
