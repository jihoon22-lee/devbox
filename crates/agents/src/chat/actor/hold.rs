//! What an actor is asked, and holding it: while a task ends, everything else that is asked waits
//! and nothing goes out.

use super::{Actor, ActorMessage, After, Watch};
use crate::{
    chat::{apply::apply, model::PauseReason, queue::pause, restore::Scopes, store::ReadChat},
    model::AgentsError,
    service::Result,
};
use devbox_protocol::{Fail, Internal};
use std::{collections::VecDeque, convert::Infallible};
use tokio::sync::{
    mpsc::UnboundedReceiver,
    oneshot::{Receiver, Sender},
};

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
}

impl Inbox {
    pub(super) fn new(messages: UnboundedReceiver<ActorMessage>) -> Self {
        Self {
            messages,
            waiting: VecDeque::new(),
            hold: None,
        }
    }

    pub(super) fn held(&self) -> bool {
        self.hold.is_some()
    }

    pub(super) fn let_go(&mut self) {
        self.hold = None;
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
                    | ActorMessage::Configure { held: true, .. }) => {
                        return Some(Taken::Message(message));
                    }
                    message => self.waiting.push_back(message),
                },
                _ = hold => {
                    self.hold = None;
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
    pub(super) async fn hold(&mut self, until: Receiver<Infallible>, reply: Sender<Result<()>>) {
        self.inbox.hold = Some(until);
        self.commit(true).await;
        let _ = reply.send(Ok(()));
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

/// Answers a message that nothing is done for.
pub(super) fn refuse(message: ActorMessage, error: Fail<AgentsError>) {
    match message {
        ActorMessage::Launch { reply, .. }
        | ActorMessage::Hold { reply, .. }
        | ActorMessage::Stop { reply }
        | ActorMessage::Halt { reply }
        | ActorMessage::ReopenHeld { reply, .. }
        | ActorMessage::Respond { reply, .. }
        | ActorMessage::Interrupt { reply, .. } => {
            let _ = reply.send(Err(error));
        }
        ActorMessage::Reopen { reply, .. } => {
            let _ = reply.send(Err(error));
        }
        ActorMessage::Submit { reply, .. } => {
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
