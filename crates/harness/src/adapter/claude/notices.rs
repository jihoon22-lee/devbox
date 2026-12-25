//! What the tool says around a turn: the notices, and why a hook blocked an instruction.

use super::turn::HOOK_BLOCKED;
use super::{Session, message, wire};
use crate::adapter::{Event, ItemUpdate, Step};
use crate::model::{ChatItemBody, NoticeCode, NoticeLevel};

impl Session {
    /// The notices of the open turn, and the reason a hook blocked an instruction. That line's
    /// `content` holds the user's words and is never read.
    pub(super) fn told(&mut self, step: &mut Step, line: &wire::Line<'_>) {
        let Some(said) = line.read::<wire::Told>() else {
            return;
        };
        if let Some(outcome) = &said.prompt_submit_outcome
            && outcome.kind.as_deref() == Some("blocked_by_hook")
        {
            let mut reason = message(outcome.reason.as_deref().unwrap_or_default());
            if reason.is_empty() {
                reason = HOOK_BLOCKED.into();
            }
            // A turn that has spoken goes on: only what was steered into it is blocked.
            if self.0.turn.as_ref().is_some_and(|turn| turn.said) {
                self.notice(step, NoticeLevel::Warning, NoticeCode::Tool, &reason);
            } else if self.0.turn.is_some() || !self.0.held.is_empty() {
                self.0.blocked = Some(reason);
            }
            return;
        }
        match line.subtype.as_deref() {
            Some("api_retry") => self.retrying(step, said),
            Some("model_fallback") => {
                let text = said.content.unwrap_or_default();
                self.notice(step, NoticeLevel::Info, NoticeCode::Tool, &text);
            }
            Some("informational") => {
                let level = match said.level.as_deref() {
                    Some("warning") => NoticeLevel::Warning,
                    Some("error") => NoticeLevel::Error,
                    _ => NoticeLevel::Info,
                };
                let text = said.content.unwrap_or_default();
                self.notice(step, level, NoticeCode::Tool, &text);
            }
            Some("notification") => {
                let text = said.text.unwrap_or_default();
                self.notice(step, NoticeLevel::Info, NoticeCode::Tool, &text);
            }
            _ => {}
        }
    }

    /// One notice per turn, rewritten on every try.
    fn retrying(&mut self, step: &mut Step, said: wire::Told) {
        let status = said.error_status.map(|status| format!("{status} "));
        let text = format!(
            "{}{} ({}/{})",
            status.unwrap_or_default(),
            said.error.as_deref().unwrap_or("unknown"),
            said.attempt.unwrap_or_default(),
            said.max_retries.unwrap_or_default(),
        );
        let body = ChatItemBody::Notice {
            level: NoticeLevel::Warning,
            code: NoticeCode::Retrying,
            text: message(&text),
        };
        step.events.push(self.in_turn("retry", body));
    }

    /// A closed item under the open turn, or under the generation between turns.
    pub(super) fn in_turn(&self, name: &str, body: ChatItemBody) -> Event {
        let turn = self.0.turn.as_ref().map(|turn| turn.id.clone());
        let before = turn.clone();
        let before = before.unwrap_or_else(|| format!("g{}", self.0.open.generation));
        Event::Item(ItemUpdate {
            key: format!("{before}/{name}"),
            turn,
            open: false,
            body,
        })
    }
}
