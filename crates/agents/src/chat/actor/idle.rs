//! Ending the tool of a conversation that nobody has used for a while, and opening it again for
//! what comes meanwhile. When that may be is in `chat/idle.rs`.

use super::{Actor, ActorMessage, Ask, Sends, hold::Taken};
use crate::{
    chat::{
        fault::Fault,
        idle::{IdleFacts, may_stop},
        model::ChatProcess,
        store::{self as chats, ReadChat},
        work::StillRunning,
    },
    service::{Result, now_ms},
};
use devbox_harness::{adapter::rpc::dialogs::only_draws, client::Received, wire::Entry};
use devbox_protocol::Internal;
use futures::FutureExt;
use std::sync::Arc;
use tokio::{
    sync::oneshot,
    time::{Duration, Instant},
};

/// The longest time between two looks at a tool that may not end yet.
const LOOK: Duration = Duration::from_secs(10 * 60);

/// How long the conversation has been left alone.
pub(super) struct Rest {
    /// The last record of the tool or request of the app. A new daemon counts from its start.
    pub(super) used: Instant,
    /// The tool is not looked at again before this.
    again: Instant,
    /// What was asked while the tool ended, and waits until it has.
    later: Vec<ActorMessage>,
}

impl Rest {
    pub(super) fn new() -> Self {
        let now = Instant::now();
        Self {
            used: now,
            again: now,
            later: Vec::new(),
        }
    }

    /// Whatever the tool tells is a use of the conversation, but for what nobody reads here.
    pub(super) fn told(&mut self, entry: &Received) {
        let unread = match entry.entry {
            Entry::Err => true,
            Entry::Out => only_draws(&entry.body),
            _ => false,
        };
        if !unread {
            self.used = Instant::now();
        }
    }
}

impl Actor {
    /// When to look whether the tool may be ended. `None` as long as it may not be anyway.
    pub(super) fn rests_at(&self) -> Option<Instant> {
        let link = self.link.as_ref()?;
        let limit = self.svc.idle_limit();
        let may = !limit.is_zero()
            && link.takes_instructions()
            && link.replay.is_none()
            && !self.inbox.held()
            && link.tool.resume_proven().is_some()
            && self.svc.chats.rests(&link.named);
        may.then(|| (self.rest.used + limit).max(self.rest.again))
    }

    /// Ends the tool if nothing is lost by it.
    pub(super) async fn rest(&mut self) {
        self.rest.again = Instant::now() + self.svc.idle_limit().min(LOOK);
        let svc = self.svc.clone();
        match svc.get(&self.id).await {
            Ok(task) => self.rest_after(svc.still_running(&task)).await,
            Err(error) => self.log_failure(&error),
        }
    }

    /// The same, where `scan` reads what still runs. What comes while it does is a use of the
    /// conversation: it goes to the present tool at once, and nothing is ended.
    pub(super) async fn rest_after(&mut self, scan: impl Future<Output = StillRunning>) {
        let limit = self.svc.idle_limit();
        let svc = self.svc.clone();
        let mut scan = std::pin::pin!(scan);
        let running = loop {
            let Some(link) = &mut self.link else {
                return;
            };
            let entry = tokio::select! {
                biased;
                _ = svc.stop.cancelled() => return,
                Some(taken) = self.inbox.next() => return self.take_up(taken).await,
                running = &mut scan => break running,
                entry = link.client.next() => entry,
            };
            if self.used_by(entry).await {
                return;
            }
        };
        match self.may_rest(&running, limit).await {
            Ok(true) => {}
            Ok(false) => return,
            Err(error) => return self.log_failure(&error),
        }
        // The store was read meanwhile. A turn that began then would be cut off by the end.
        if !self.silent().await {
            return;
        }
        let Some(link) = &mut self.link else {
            return;
        };
        link.rests = true;
        tracing::info!(agent = %self.id, "ending the tool of a conversation that nobody uses");
        let ended = self.end_tool().await;
        let later = std::mem::take(&mut self.rest.later);
        self.inbox.put_back(later);
        if let Err(error) = ended {
            self.log_failure(&error);
            // It may still run, so nothing is opened for what came meanwhile.
            self.hold_back(Arc::new(|_, _| Ok(()))).await;
        } else if !svc.stop.is_cancelled() {
            svc.reached(Fault::IdleStopping);
            self.open_for_waiting().await;
        }
    }

    /// Whether the tool has told nothing up to now that was a use.
    pub(super) async fn silent(&mut self) -> bool {
        // One that never falls silent is looked at again later.
        for _ in 0..4 {
            let Some(link) = &mut self.link else {
                return false;
            };
            let Some(entry) = link.client.next().now_or_never() else {
                // It also says nothing when this task has had its share of the runtime.
                return link.client.queued() == Some(0);
            };
            if self.used_by(entry).await {
                return false;
            }
        }
        false
    }

    /// Takes in what the tool told during the look. Whether that was a use, or its host is gone.
    async fn used_by(&mut self, entry: Option<Received>) -> bool {
        let (gone, used) = (entry.is_none(), self.rest.used);
        self.records(entry).await;
        gone || self.rest.used != used
    }

    async fn may_rest(&mut self, running: &StillRunning, limit: Duration) -> Result<bool> {
        let (ReadChat::Found(chat), task) = self.stored_chat().await? else {
            return Ok(false);
        };
        if chat.record.process != ChatProcess::On
            || chat.record.failure.is_some()
            || self.svc.chat_profile(&task, &chat.record.tool).is_err()
        {
            return Ok(false);
        }
        let id = self.id.clone();
        let daemon = self.svc.chats.workflow_daemon.get().cloned();
        let (rows, requests, partner, approved) = self
            .svc
            .db
            .read(move |tx| {
                Ok((
                    chats::unfinished(tx, &id)?,
                    chats::open_requests(tx, &id)?,
                    crate::delegation::again::partner(tx, &id)?,
                    match daemon {
                        Some(daemon) => devbox_workflows::WorkflowStore::keeps_chat_open(
                            tx,
                            &daemon,
                            &id,
                            now_ms(),
                        )?,
                        None => false,
                    },
                ))
            })
            .await
            .internal("read instructions")?;
        let proven = self
            .link
            .as_ref()
            .and_then(|link| link.tool.resume_proven());
        let quiet = self.rest.used.elapsed();
        let mut facts = IdleFacts::of(&chat.record, &rows, requests.len(), running, quiet, proven);
        facts.partner = partner;
        Ok(!approved && may_stop(&facts, limit))
    }

    /// While the tool ends an instruction is stored and answered, and goes to the tool that is
    /// opened next. Anything else waits for the end, and so does all that comes after it.
    pub(super) async fn asked_meanwhile(&mut self, taken: Taken) {
        let Taken::Message(message) = taken else {
            return;
        };
        match message {
            // One with an answer about the folder is for the opening itself.
            ActorMessage::Submit { request, reply }
                if self.rest.later.is_empty() && request.trust.is_none() =>
            {
                let ask = self.features().await;
                let paths = self.svc.paths.clone();
                let ask = ask.map(|features| Ask::submit(request, features, paths));
                let _ = reply.send(self.only_stored(ask).await);
            }
            ActorMessage::Queue { request, reply }
                if self.rest.later.is_empty() && request.trust.is_none() =>
            {
                let ask = self.features().await;
                let paths = self.svc.paths.clone();
                let ask = ask.map(|features| Ask::change(request, features, paths));
                let _ = reply.send(self.only_stored(ask).await);
            }
            message => self.rest.later.push(message),
        }
    }

    async fn only_stored<T: Send + 'static>(&mut self, ask: Result<Ask<T>>) -> Result<T> {
        let mut ask = ask?;
        ask.sends = Sends::Nothing;
        self.asked(ask).await
    }

    /// The tool is off. An instruction that came while it ended has it opened again.
    pub(super) async fn open_for_waiting(&mut self) {
        if !self.opens(Sends::Settled).await {
            return;
        }
        if let Err(error) = self.open_for_stored().await {
            self.log_failure(&error);
        }
        // It was answered already. Left with neither a tool nor a stop, it would have every
        // [보내기] refused.
        if self.off().await && self.opens(Sends::Settled).await {
            self.hold_back(Arc::new(|_, _| Ok(()))).await;
        }
    }

    async fn open_for_stored(&mut self) -> Result<()> {
        let (chat, _) = self.row().await?;
        let ask = Ask {
            delegated: None,
            act: Box::new(|_, _, _, _| Ok(None)),
            answer: Arc::new(|_, _| Ok(())),
            // It was answered: nobody is there to ask.
            sends: Sends::Settled,
            generation: chat.generation,
            trust: None,
            ends: None,
        };
        let (reply, answered) = oneshot::channel();
        self.ask_to_send(ask, reply).await;
        answered.await.unwrap_or(Ok(()))
    }
}
