//! A tool-call ID is only unique within one session.

use super::{Asked, Card, MAX_REQUESTS, Session, Step};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub(super) enum Refusal {
    Scoped { child: String, call: String },
    // An earlier saved OpenCode adapter stored one already-prefixed ID.
    Native(String),
}

impl Refusal {
    fn matches(&self, child: &str, call: &str) -> bool {
        match self {
            Self::Scoped {
                child: owner,
                call: id,
            } => child == owner && call == id,
            Self::Native(id) => id == call,
        }
    }
}

impl Session {
    pub(super) fn note_child_refusal(&mut self, card: &Card) {
        if let Some(child) = &card.child
            && card.asked() == Asked::Permission
            && !card.call.is_empty()
        {
            let refused = &mut self.state.requests.refused_child_calls;
            if refused.len() == MAX_REQUESTS {
                refused.remove(0);
            }
            refused.push(Refusal::Scoped {
                child: child.clone(),
                call: card.call.clone(),
            });
        }
    }

    /// Declining a question refuses no call, nor can one child's decision affect its siblings.
    pub(in crate::adapter::acp) fn call_refused(&self, child: Option<&str>, call: &str) -> bool {
        let requests = &self.state.requests;
        let previous = match child {
            Some(id) => requests
                .refused_child_calls
                .iter()
                .any(|entry| entry.matches(id, call)),
            None => requests.refused_calls.iter().any(|id| id == call),
        };
        !call.is_empty()
            && (previous
                || requests.open.iter().any(|card| {
                    card.child.as_deref() == child
                        && card.call == call
                        && card.refused()
                        && card.asked() == Asked::Permission
                }))
    }

    pub(in crate::adapter::acp) fn forget_refusal(&mut self, child: Option<&str>, call: &str) {
        if let Some(id) = child {
            self.state
                .requests
                .refused_child_calls
                .retain(|entry| !entry.matches(id, call));
        }
    }

    pub(in crate::adapter::acp) fn child_asking(&self, child: &str) -> bool {
        self.state
            .requests
            .open
            .iter()
            .any(|card| card.child.as_deref() == Some(child))
    }

    /// Cancelling a standard child requires replies to this child's pending requests only.
    pub(in crate::adapter::acp) fn cancel_child_requests(&mut self, step: &mut Step, child: &str) {
        while let Some(at) = self
            .state
            .requests
            .open
            .iter()
            .position(|card| card.child.as_deref() == Some(child))
        {
            self.drop_card(step, at);
        }
    }

    /// The native adapter withdraws its own cards. Standard cancellations respond first.
    pub(in crate::adapter::acp) fn close_child(&mut self, step: &mut Step, child: &str) {
        while let Some(at) = self
            .state
            .requests
            .open
            .iter()
            .position(|card| card.child.as_deref() == Some(child))
        {
            self.close_card(step, at);
        }
        self.state
            .requests
            .refused_child_calls
            .retain(|entry| !matches!(entry, Refusal::Scoped {child: owner, ..} if owner == child));
        self.close_child_calls(step, child);
    }
}
