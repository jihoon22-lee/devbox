//! Bound the wait for a marked child without treating a missing reply as an approval.
use super::{Actor, Link};
use crate::{
    AgentTask, AgentsError,
    chat::{
        model::ChatProcess,
        requests,
        store::{self as chats, ChatRow, ReadChat},
    },
    delegation::stop,
    service::now_ms,
};
use devbox_harness::adapter::Command;
use devbox_protocol::Fail;
use futures::FutureExt;
use rusqlite::Transaction;
use tokio::time::{Duration, Instant};

const GRACE: Duration = Duration::from_secs(30);

impl Link {
    pub(super) fn stops(
        &mut self,
        tx: &Transaction<'_>,
        chat: &mut ChatRow,
        task: &AgentTask,
    ) -> rusqlite::Result<Vec<Command>> {
        let commands = requests::due(tx, chat, task)?;
        if task.delegated_by.is_some() {
            if !commands.is_empty() && self.replay.is_none() {
                stop::delivered(tx, &chat.id)?;
            }
            let marker = stop::marked_at(tx, &chat.id)?;
            // Once connected, use the monotonic clock. Traffic and duplicate Halts
            // must not buy another thirty seconds.
            if self.halt.map(|(at, _)| at) != marker {
                self.halt = marker.map(|at| {
                    let elapsed = now_ms().saturating_sub(at).max(0) as u64;
                    (
                        at,
                        Instant::now() + GRACE.saturating_sub(Duration::from_millis(elapsed)),
                    )
                });
            }
        }
        Ok(commands)
    }

    pub(super) fn halt_at(&self) -> Option<Instant> {
        if self.replay.is_some() || !self.takes_instructions() {
            return None;
        }
        self.halt.map(|(_, deadline)| deadline)
    }
}

fn unsettled(
    tx: &Transaction<'_>,
    id: &str,
    generation: u32,
    marker: i64,
) -> rusqlite::Result<bool> {
    if stop::marked_at(tx, id)? != Some(marker) {
        return Ok(false);
    }
    let ReadChat::Found(chat) = chats::read(tx, id)? else {
        return Ok(false);
    };
    let record = &chat.record;
    Ok(chat.generation == generation
        && record.process == ChatProcess::On
        && (record.turn.is_some()
            || record.awaiting_turn.is_some()
            || record.compacting.is_some()
            || chats::sending(tx, id)?
            || !chats::open_requests(tx, id)?.is_empty()))
}

impl Actor {
    pub(super) async fn due(&mut self) {
        self.link_due().await;
        let Some(link) = &mut self.link else { return };
        if link.halt_at().is_none_or(|at| at > Instant::now()) {
            return;
        }
        // The timer and a final record may be ready together. Take one bounded
        // batch first, then check the marker even if output keeps streaming.
        if let Some(entry) = link.client.next().now_or_never() {
            self.records(entry).await;
        }
        let Some(link) = &mut self.link else { return };
        if link.halt_at().is_none_or(|at| at > Instant::now()) {
            return;
        }
        let Some((marker, _)) = link.halt.take() else {
            return;
        };
        // Settlement and a new direct send both clear the marker. Read it again
        // before ending the tool, without holding a database lock across shutdown.
        let generation = link.generation;
        let id = self.id.clone();
        match self
            .svc
            .db
            .read(move |tx| unsettled(tx, &id, generation, marker))
            .await
        {
            Ok(false) => return,
            Err(_) => {
                link.halt = Some((marker, Instant::now() + Duration::from_secs(1)));
                return;
            }
            Ok(true) => {}
        }
        if let Err(error) = self.end_tool().await {
            self.log_failure(&error);
            if matches!(error, Fail::Domain(AgentsError::OldProcess {})) {
                self.again();
            }
        }
    }
}
