//! `agents.compact`: the tool shortens its context. That is over with its turn, with the tool's
//! word that it failed or with the process, whichever comes first.

use super::{
    actor::{ActorMessage, Ask, Sends},
    conversation::features_of,
    requests::same_generation,
    settings::idle,
    store::ChatRow,
    submit::Refusal,
    wire::CompactChat,
};
use crate::{
    model::AgentsError,
    service::{AgentsService, Result, now_ms},
};
use devbox_harness::adapter::Command;
use devbox_protocol::Done;
use rusqlite::Transaction;
use std::sync::Arc;

/// Every check comes before the write. A window that lost the answer asks again, and the tool is
/// not told a second time.
pub(super) fn compact(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    p: &CompactChat,
    linked: bool,
) -> std::result::Result<Option<Command>, Refusal> {
    same_generation(chat, p.generation)?;
    if chat.record.compacting.is_some() {
        return Ok(None);
    }
    if !linked || !features_of(&chat.record).compact || !idle(tx, chat)? {
        return Err(AgentsError::CompactUnavailable {}.into());
    }
    crate::delegation::again::room(tx, &chat.id)?.map_err(AgentsError::from)?;
    chat.record.compacting = Some(now_ms());
    Ok(Some(Command::Compact))
}

impl Ask<()> {
    pub(super) fn compact(p: CompactChat) -> Self {
        Ask {
            delegated: None,
            sends: Sends::Nothing,
            generation: p.generation,
            trust: None,
            ends: None,
            act: Box::new(move |tx, chat, _, linked| compact(tx, chat, &p, linked)),
            answer: Arc::new(|_, _| Ok(())),
        }
    }
}

impl AgentsService {
    pub async fn compact(&self, p: CompactChat) -> Result<Done> {
        let id = p.id.clone();
        self.chats
            .ask(&id, |reply| ActorMessage::Compact { request: p, reply })
            .await?;
        Ok(self.done())
    }
}
