//! Whether the tool of a conversation that nobody has used for a while may be ended. Only when
//! nothing can be lost by it: the next instruction opens the same conversation again. The steps are
//! in `actor/idle.rs`.

use super::{
    apply::notice,
    model::{ChatFailure, ChatRecord, InstructionState},
    store::{ChatRow, InstructionRow},
    work::StillRunning,
};
use devbox_harness::{
    adapter::{OpenFailure, older},
    model::{NoticeCode, NoticeLevel},
};
use rusqlite::Transaction;
use serde::Deserialize;
use std::time::Duration;

/// A week.
const MAX_MINUTES: u32 = 10_080;

/// `[conversations]` of the configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ConversationSettings {
    /// How long a conversation rests before its tool is ended. 0: it never is.
    pub idle_stop_minutes: u32,
}

impl Default for ConversationSettings {
    fn default() -> Self {
        Self {
            idle_stop_minutes: 60,
        }
    }
}

impl ConversationSettings {
    pub fn from_table(table: &toml::Table) -> Result<Self, String> {
        let settings: Self = toml::Value::Table(table.clone())
            .try_into()
            .map_err(|error: toml::de::Error| error.message().to_owned())?;
        if settings.idle_stop_minutes > MAX_MINUTES {
            return Err(format!("idle_stop_minutes must be 0..={MAX_MINUTES}"));
        }
        Ok(settings)
    }
}

/// What the answer rests on. Each of them alone can say no.
pub(crate) struct IdleFacts<'a> {
    /// Since the last use.
    pub quiet: Duration,
    /// A turn is open, or what was sent waits for its own.
    pub turn: bool,
    /// How many requests are open.
    pub requests: usize,
    /// How many instructions are not delivered yet.
    pub waiting: usize,
    /// A changed setting has not reached the tool.
    pub pending: bool,
    /// The other side of a delegation is still working.
    pub partner: bool,
    pub running: &'a StillRunning,
    pub version: Option<&'a str>,
    /// `Tool::resume_proven`.
    pub proven: Option<&'a str>,
    /// Without an instruction in it the tool may have kept nothing to go on with.
    pub conversation_used: bool,
}

impl<'a> IdleFacts<'a> {
    pub(super) fn of(
        record: &'a ChatRecord,
        unfinished: &[InstructionRow],
        requests: usize,
        running: &'a StillRunning,
        quiet: Duration,
        proven: Option<&'a str>,
    ) -> Self {
        // A refused one was not taken, and the user still sees it.
        let waits = |row: &&InstructionRow| row.state != InstructionState::Refused;
        Self {
            quiet,
            partner: false,
            turn: record.turn.is_some()
                || record.awaiting_turn.is_some()
                || record.compacting.is_some(),
            requests,
            waiting: unfinished.iter().filter(waits).count() + usize::from(record.direct.is_some()),
            pending: !record.pending.is_empty() || record.asked.is_some(),
            running,
            version: record.version.as_deref(),
            proven,
            conversation_used: record.conversation.as_ref().is_some_and(|it| it.used),
        }
    }
}

pub(crate) fn may_stop(facts: &IdleFacts<'_>, limit: Duration) -> bool {
    !limit.is_zero()
        && facts.quiet >= limit
        && !facts.turn
        && facts.requests == 0
        && facts.waiting == 0
        && !facts.pending
        && !facts.partner
        && facts.running.none()
        && facts.conversation_used
        && facts
            .version
            .zip(facts.proven)
            .is_some_and(|(version, proven)| older(version, proven) == Some(false))
}

/// Whether a tool that was ended because nobody used it could not open its conversation again.
/// Then what was proven of it does not hold here.
pub(super) fn rest_failed(record: &ChatRecord) -> bool {
    use OpenFailure::{Gone, OtherConversation, Tool};
    record.idle_stopped
        && matches!(
            record.failure,
            Some(ChatFailure::Open {
                why: Gone | OtherConversation | Tool { .. }
            })
        )
}

/// [`rest_failed`], where the user is told of it once: each try to open it again can fail anew.
pub(super) fn unrested(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    at_ms: i64,
) -> rusqlite::Result<bool> {
    let failed = rest_failed(&chat.record);
    if failed && !std::mem::replace(&mut chat.record.idle_stop_told, true) {
        let (level, code) = (NoticeLevel::Warning, NoticeCode::IdleStopOff);
        notice(tx, chat, at_ms, None, level, code, "")?;
    }
    Ok(failed)
}
