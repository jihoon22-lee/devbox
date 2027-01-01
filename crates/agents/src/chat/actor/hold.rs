//! What an actor is asked, and holding it: while a task ends, everything else that is asked waits
//! and nothing goes out.

use super::{Actor, ActorMessage, After, Watch};
use crate::{
    chat::{
        apply::apply,
        model::{ChatProcess, InterruptChat, InterruptWhat, PauseReason, QueueChange},
        queue::pause,
        restore::Scopes,
        store::ReadChat,
        takes_input,
    },
    model::AgentsError,
    service::Result,
};
use devbox_protocol::{Fail, Internal};
use std::{collections::VecDeque, convert::Infallible};
use tokio::sync::{
    mpsc::UnboundedReceiver,
    oneshot::{Receiver, Sender},
};
use tokio::time::{Instant, sleep_until};

/// Answers a message that nothing is done for.
pub(super) fn refuse(message: ActorMessage, error: Fail<AgentsError>) {
    match message {
        ActorMessage::Launch { reply, .. }
        | ActorMessage::Hold { reply, .. }
        | ActorMessage::SaveDelegation { reply, .. }
        | ActorMessage::Halt { reply }
        | ActorMessage::Stop { reply }
        | ActorMessage::ReopenHeld { reply, .. }
        | ActorMessage::Respond { reply, .. }
        | ActorMessage::Interrupt { reply, .. } => {
            let _ = reply.send(Err(error));
        }
        ActorMessage::Reopen { reply, .. } => {
            let _ = reply.send(Err(error));
        }
        ActorMessage::Grant(_) | ActorMessage::Tell { .. } => {}
        ActorMessage::Workflow(request) => {
            let _ = request.reply.send(Err(error));
        }
        ActorMessage::Delegate { reply, .. } | ActorMessage::Submit { reply, .. } => {
            let _ = reply.send(Err(error));
        }
        ActorMessage::Queue { reply, .. } => {
            let _ = reply.send(Err(error));
        }
        ActorMessage::Configure { reply, .. } => {
            let _ = reply.send(Err(error));
        }
        ActorMessage::Compact { reply, .. } => {
            let _ = reply.send(Err(error));
        }
    }
}

/// What an actor turns to next.
pub(super) enum Taken {
    Message(ActorMessage),
    /// Whoever held the conversation let go.
    LetGo,
}

pub(in crate::chat) struct Inbox {
    messages: UnboundedReceiver<ActorMessage>,
    /// What came while the conversation was held.
    waiting: VecDeque<ActorMessage>,
    /// Ends when the holder is gone, however that came.
    hold: Option<Receiver<Infallible>>,
    confirmed: Option<String>,
}

impl Inbox {
    pub(super) fn new(messages: UnboundedReceiver<ActorMessage>) -> Self {
        Self {
            messages,
            waiting: VecDeque::new(),
            hold: None,
            confirmed: None,
        }
    }

    pub(super) fn pending(&self) -> bool {
        !self.messages.is_empty() || !self.waiting.is_empty()
    }

    pub(super) fn held(&self) -> bool {
        self.hold.is_some()
    }

    pub(super) fn let_go(&mut self) {
        self.hold = None;
        self.confirmed = None;
    }

    /// Nothing is lost when this is dropped while it waits.
    pub(super) async fn next(&mut self) -> Option<Taken> {
        loop {
            let Some(hold) = &mut self.hold else {
                return match self.waiting.pop_front() {
                    Some(message) => Some(message),
                    None => self.messages.recv().await,
                }
                .map(Taken::Message);
            };
            tokio::select! {
                biased;
                message = self.messages.recv() => match message? {
                    // These come from the holder.
                    message @ (ActorMessage::Stop { .. }
                    | ActorMessage::ReopenHeld { .. }
                    | ActorMessage::SaveDelegation { .. }
                    | ActorMessage::Configure { held: true, .. }) => {
                        return Some(Taken::Message(message));
                    }
                    message @ ActorMessage::Workflow(_) => refuse(message, AgentsError::ChatOff {}.into()),
                    message => self.waiting.push_back(message),
                },
                _ = hold => {
                    self.let_go();
                    return Some(Taken::LetGo);
                }
            }
        }
    }

    /// They come before everything that nobody has looked at yet.
    pub(super) fn put_back(&mut self, messages: Vec<ActorMessage>) {
        for message in messages.into_iter().rev() {
            self.waiting.push_front(message);
        }
    }

    /// What is there already.
    pub(in crate::chat) fn take(&mut self) -> Option<ActorMessage> {
        self.waiting
            .pop_front()
            .or_else(|| self.messages.try_recv().ok())
    }
}

impl Actor {
    /// A task that closed or moved to a terminal while its conversation was held takes nothing any
    /// more. While a process of before is out of reach nothing is opened, sent or set.
    pub(super) async fn refuse_old(&mut self, message: ActorMessage) -> Option<ActorMessage> {
        let task = self.svc.get(&self.id).await;
        if let Ok(Err(over)) = task.as_ref().map(takes_input) {
            refuse(message, over.into());
            return None;
        }
        let unknown = task.is_ok_and(|task| {
            task.chat
                .is_some_and(|chat| chat.process == ChatProcess::Unknown)
        });
        // A conversation that cannot be read says so itself; its summary says unknown too.
        let unreadable = |error| matches!(error, Fail::Domain(AgentsError::ChatUnreadable {}));
        if !unknown || self.row().await.is_err_and(unreadable) {
            return Some(message);
        }
        match message {
            // They are what ends a process of before.
            message @ (ActorMessage::Reopen { .. }
            | ActorMessage::Hold { .. }
            | ActorMessage::SaveDelegation { .. }
            | ActorMessage::Stop { .. }
            | ActorMessage::Halt { .. }
            | ActorMessage::Interrupt {
                request: InterruptChat { what: InterruptWhat::Everything {} | InterruptWhat::Instruction { .. }, .. },
                ..
            }
            | ActorMessage::ReopenHeld { .. }
            // It looks at the generation first.
            | ActorMessage::Configure { .. }) => Some(message),
            // What only changes the store.
            ActorMessage::Queue { ref request, .. }
                if !matches!(request.change, QueueChange::Resume) =>
            {
                Some(message)
            }
            message => {
                refuse(message, AgentsError::OldProcess {}.into());
                None
            }
        }
    }

    pub(super) async fn take_up(&mut self, taken: Taken) {
        match taken {
            Taken::Message(message) => self.handle(message).await,
            // What could not go out meanwhile goes now.
            Taken::LetGo => {
                self.staged = None;
                self.commit(true).await;
            }
        }
    }

    /// Answers once everything the tool said so far is stored.
    pub(super) async fn hold(
        &mut self,
        until: Receiver<Infallible>,
        confirmed: Option<String>,
        reply: Sender<Result<()>>,
    ) {
        self.inbox.hold = Some(until);
        self.inbox.confirmed = confirmed;
        let _ = reply.send(self.flush_host().await);
    }

    async fn flush_host(&mut self) -> Result<()> {
        self.flush_snapshot(Instant::now() + super::END, true)
            .await?;
        Ok(())
    }

    fn check_deadline(&self, deadline: Instant) -> Result<()> {
        if self.svc.stop.is_cancelled() {
            return Err(AgentsError::ChatOff {}.into());
        }
        if Instant::now() >= deadline {
            return Err(Fail::Internal("work check timed out".into()));
        }
        Ok(())
    }

    /// Only drain the queue as it stood at this point. The first flush also
    /// commits earlier buffered text. A write owns the link until it returns.
    async fn flush_snapshot(&mut self, deadline: Instant, initial: bool) -> Result<bool> {
        self.check_deadline(deadline)?;
        let Some(link) = &self.link else {
            return Ok(false);
        };
        let mut left = match link.client.queued() {
            Some(0) if !initial => return Ok(false),
            Some(count) => count,
            None => {
                self.records(None).await;
                return Err(AgentsError::ChatOff {}.into());
            }
        };
        while left > 0 {
            let Some(link) = &mut self.link else {
                return Err(AgentsError::ChatOff {}.into());
            };
            let first = link.client.next().await.ok_or(AgentsError::ChatOff {})?;
            left -= self.batch(first, left).await;
            self.check_deadline(deadline)?;
        }
        if self.link.is_none() {
            // A failed write disconnects too. Only a stored end is safe.
            if self.row().await?.0.record.process != crate::ChatProcess::Off {
                return Err(AgentsError::ChatOff {}.into());
            }
        } else {
            self.transact::<()>(true, None).await?;
        }
        self.check_deadline(deadline)?;
        Ok(true)
    }

    /// A hold queues app requests, but the host can still start new work. Drain it
    /// again if anything arrived during the process scan.
    pub(super) async fn check_held(&mut self) -> Result<()> {
        let confirmed = self.inbox.confirmed.clone();
        self.check_ending(confirmed.as_deref()).await
    }

    pub(super) async fn check_ending(&mut self, confirmed: Option<&str>) -> Result<()> {
        let stop = self.svc.stop.clone();
        let deadline = Instant::now() + super::END;
        let mut previous = None;
        loop {
            let flushed = self.flush_snapshot(deadline, previous.is_none()).await?;
            if previous.is_some() && !flushed {
                return self.check_deadline(deadline);
            }
            // Only the read-only scan is safe to cancel in flight.
            #[cfg(test)]
            let client = self.link.as_ref().map(|link| &link.client);
            let scan = async {
                let task = self.svc.get(&self.id).await?;
                let facts = self.svc.consent_facts(&task).await?;
                if previous.as_ref() == Some(&facts) {
                    return Ok(None);
                }
                self.svc.check_work(&task, confirmed).await?;
                #[cfg(test)]
                if let Some(client) = client {
                    self.svc.gate.before_scan_stop(client).await;
                }
                self.svc.at(crate::chat::fault::Fault::WorkScanned).await;
                Ok(Some(facts))
            };
            let scanned: Result<_> = tokio::select! {
                biased;
                _ = stop.cancelled() => return Err(AgentsError::ChatOff {}.into()),
                _ = sleep_until(deadline) => return Err(Fail::Internal("work check timed out".into())),
                result = scan => result,
            };
            previous = scanned?;
            if previous.is_none() {
                return self.check_deadline(deadline);
            }
        }
    }

    pub(super) async fn save_delegation(
        &mut self,
        save: crate::delegation::settings::Save,
        stop_running: bool,
        reply: Sender<Result<()>>,
    ) {
        use crate::chat::{fault::Fault, reopen::ReopenFor};
        let result = async {
            self.flush_host().await?;
            let (chat, task) = self.row().await?;
            let once = if save.reopens(&chat) {
                let once = save.trust(&self.svc, &task, &chat).await?;
                self.check_held().await?;
                once
            } else {
                None
            };
            let Some(version) = self.svc.store_delegation(save, true).await? else {
                return Ok(None);
            };
            self.svc.at(Fault::DelegationSaved).await;
            self.svc.require_grant(&self.id, version).await?;
            self.check_held().await?;
            let (chat, _) = self.row().await?;
            if chat.record.process == crate::ChatProcess::Off {
                return Ok(None);
            }
            self.once = once;
            self.reopen_as(ReopenFor::Delegation(version), stop_running)
                .await
                .map(Some)
        }
        .await;
        match result {
            Ok(Some((chat, task))) => {
                let _ = reply.send(Ok(()));
                self.svc.at(Fault::ReopenStored).await;
                self.host(chat, task).await;
            }
            other => {
                let _ = reply.send(other.map(|_| ()));
            }
        }
    }

    /// The same for whoever holds the conversation: what is there is ended. A setting is stored
    /// before this, so one that cannot be opened for now waits for the user like the daemon's own.
    pub(super) async fn reopen_held(
        &mut self,
        why: crate::chat::reopen::ReopenFor,
        stop_running: bool,
        reply: Sender<Result<()>>,
    ) {
        use crate::chat::{fault::Fault, reopen::ReopenFor};
        let staged = self.staged.is_some();
        let raised = match self.may_reopen(None, why).await {
            Ok(_) => self.reopen_as(why, stop_running).await,
            Err(error) => Err(error),
        };
        match raised {
            Ok((chat, task)) => {
                let _ = reply.send(Ok(()));
                self.svc.at(Fault::ReopenStored).await;
                self.host(chat, task).await;
            }
            Err(error)
                if why == ReopenFor::Setting
                    && !staged
                    && !matches!(error, Fail::Domain(AgentsError::WorkRunning { .. })) =>
            {
                self.log_failure(&error);
                self.put_off().await;
                let _ = reply.send(Ok(()));
            }
            Err(error) => {
                let _ = reply.send(Err(error));
            }
        }
    }

    /// Ends the tool because the user ends the task, and stops what waits. A host that takes no
    /// request, or stays, is left to whoever ends the processes of the task next: its end was
    /// asked for as well.
    pub(super) async fn stop(&mut self) -> Result<()> {
        self.arrived().await?;
        if matches!(self.watch, Some(Watch::Again(_))) {
            self.attach(&Scopes::NotAsked).await;
        }
        match self.end_tool().await {
            Err(Fail::Domain(AgentsError::OldProcess {})) => {}
            ended => ended?,
        }
        let (ReadChat::Found(chat), _) = self.stored_chat().await? else {
            return Ok(());
        };
        let generation = chat.generation;
        if matches!(self.watch, Some(Watch::Turn { .. })) {
            // Nothing was started yet.
            self.watch = None;
            self.over(generation, true, false).await;
        }
        match &mut self.watch {
            Some(Watch::Again(_)) => {
                self.unspeakable(generation).await;
                self.watch_gone_then(generation, After::Quiet);
            }
            Some(Watch::Gone { then, .. }) if matches!(then, After::End) => *then = After::Quiet,
            _ => {}
        }
        self.svc
            .chat_write(&self.id, generation, |tx, chat, task| {
                // Whoever ends the task is told nothing of it any more.
                chat.record.untold = None;
                pause(tx, chat, PauseReason::User).internal("pause instructions")?;
                apply(tx, chat, task, Vec::new())
            })
            .await?;
        Ok(())
    }
}
