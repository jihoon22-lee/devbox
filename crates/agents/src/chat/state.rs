//! The state of a task from the facts of its conversation.

use super::model::{ChatFailure, ChatProcess, OpenTurn};
use crate::state::AgentState;

pub struct ChatFacts<'a> {
    pub process: ChatProcess,
    pub turn: Option<&'a OpenTurn>,
    pub open_requests: usize,
    pub sending: bool,
    pub failure: Option<&'a ChatFailure>,
}

/// The state and its reason. `before` is what the task has now.
pub fn task_state(
    before: (AgentState, Option<&str>),
    facts: &ChatFacts<'_>,
) -> (AgentState, Option<String>) {
    let (state, reason) = before;
    let kept = || (state, reason.map(str::to_owned));
    if let Some(failure) = facts.failure {
        let reason = match failure {
            ChatFailure::Start { .. } => "start_failed".into(),
            ChatFailure::Prepare { code } => format!("setup:{code}"),
            ChatFailure::Open { .. } => "open_failed".into(),
            ChatFailure::Lost => "session_lost".into(),
        };
        return (AgentState::Failed, Some(reason));
    }
    if facts.process == ChatProcess::Starting {
        (AgentState::Preparing, None)
    } else if state == AgentState::Failed
        // What is prepared stays so while nobody can tell how its process is.
        || (state == AgentState::Preparing && facts.process == ChatProcess::Unknown)
    {
        kept()
    } else if facts.open_requests > 0 {
        (AgentState::Waiting, None)
    } else if facts.turn.is_some() || facts.sending {
        (AgentState::Running, None)
    } else if state == AgentState::Review {
        kept()
    } else {
        (AgentState::Idle, None)
    }
}
