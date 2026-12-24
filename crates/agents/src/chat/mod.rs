//! Conversations: what is stored of them, and the one way it is written.
//!
//! The three numbers mean different things: `position` is the order on the screen, `change`
//! counts written items for reading on, and `head` says that the state around them changed.
//!
//! One actor per conversation owns its rows and its connection to the tool's host.

pub(crate) mod actor;
mod apart;
pub mod apply;
pub mod fault;
pub(crate) mod launch;
pub mod live;
pub mod model;
pub mod next;
mod queue;
pub mod reopen;
mod requests;
pub(crate) mod restore;
pub mod state;
pub mod store;
mod submit;
mod timeline;
mod write;

pub(crate) use submit::reads_as_command;
pub use write::ChatWrite;

use crate::{
    model::{AgentMode, AgentsError},
    service::{AgentsService, Result},
    state::AgentState,
};
use actor::{Actor, ActorMessage};
use devbox_protocol::Fail;
use restore::Found;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, Weak,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::sync::{mpsc, oneshot};

/// The host processes this daemon started and has not seen end, by task: a generation and a pid.
#[derive(Clone, Default)]
pub(crate) struct Hosts(Arc<Mutex<HashMap<String, (u32, i32)>>>);

impl Hosts {
    pub(crate) fn ended(&self, id: &str, generation: u32) {
        let mut hosts = locked(&self.0);
        if hosts.get(id).is_some_and(|(of, _)| *of == generation) {
            hosts.remove(id);
        }
    }
}

#[derive(Default)]
pub(crate) struct Chats {
    service: OnceLock<Weak<AgentsService>>,
    actors: Mutex<HashMap<String, mpsc::UnboundedSender<ActorMessage>>>,
    hosts: Hosts,
    /// The daemon's start has stopped what waited in every conversation.
    restored: AtomicBool,
    /// The conversations that have had an actor.
    seen: Mutex<HashSet<String>>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Each change is one call on the map, so a panic elsewhere leaves it whole.
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

impl Chats {
    /// The service the actors work for. The first call stays.
    pub(crate) fn connect(&self, service: &Arc<AgentsService>) {
        let _ = self.service.set(Arc::downgrade(service));
    }

    /// Gives the conversation's actor a message, starting one when there is none. An actor with
    /// nothing to do and no process leaves by itself. A command-line task is `not_chat`.
    pub(crate) async fn ask<T>(
        &self,
        id: &str,
        command: impl FnOnce(oneshot::Sender<Result<T>>) -> ActorMessage,
    ) -> Result<T> {
        let gone = |what: &str| Fail::Internal(format!("conversation actor: {what}"));
        let service = self
            .service
            .get()
            .and_then(Weak::upgrade)
            .ok_or_else(|| gone("no service"))?;
        let task = service.get(id).await?;
        if task.mode != AgentMode::Chat {
            return Err(AgentsError::NotChat {}.into());
        }
        if task.state == AgentState::Closed {
            return Err(AgentsError::BadState {
                state: "closed".into(),
            }
            .into());
        }
        let (reply, answered) = oneshot::channel();
        let message = command(reply);
        {
            // Sent under the lock an actor takes to leave, so no message is lost.
            let mut actors = locked(&self.actors);
            let unsent = match actors.get(id) {
                Some(actor) => actor.send(message).err().map(|error| error.0),
                None => Some(message),
            };
            if let Some(message) = unsent {
                let sender = self.spawn(&mut actors, &service, id, None);
                let _ = sender.send(message);
            }
        }
        answered.await.map_err(|_| gone("left without an answer"))?
    }

    fn spawn<'a>(
        &self,
        actors: &'a mut HashMap<String, mpsc::UnboundedSender<ActorMessage>>,
        service: &Arc<AgentsService>,
        id: &str,
        found: Option<Found>,
    ) -> &'a mpsc::UnboundedSender<ActorMessage> {
        let (sender, receiver) = mpsc::unbounded_channel();
        // Without the start's own pass, the first actor of a conversation stops what waits.
        let first = locked(&self.seen).insert(id.to_owned());
        let stop_waiting = first && !self.restored.load(Ordering::SeqCst);
        let actor = Actor::new(service.clone(), id.to_owned());
        service
            .background
            .spawn(actor.run(receiver, found, stop_waiting));
        actors.entry(id.to_owned()).insert_entry(sender).into_mut()
    }

    fn restored(&self) {
        self.restored.store(true, Ordering::SeqCst);
    }

    /// An actor for a conversation found at the daemon's start.
    fn restore(&self, service: &Arc<AgentsService>, id: &str, found: Found) {
        let mut actors = locked(&self.actors);
        if !actors.contains_key(id) {
            self.spawn(&mut actors, service, id, Some(found));
        }
    }

    fn started(&self, id: &str, generation: u32, pid: i32) {
        locked(&self.hosts.0).insert(id.to_owned(), (generation, pid));
    }

    fn ended(&self, id: &str, generation: u32) {
        self.hosts.ended(id, generation);
    }

    fn hosts_handle(&self) -> Hosts {
        self.hosts.clone()
    }

    /// The pid of a host of this generation that still runs.
    fn host(&self, id: &str, generation: u32) -> Option<i32> {
        let hosts = locked(&self.hosts.0);
        hosts
            .get(id)
            .filter(|(of, _)| *of == generation)
            .map(|(_, pid)| *pid)
    }

    /// The next message for an actor that wants to leave. Without one it is taken off the map.
    fn leave(
        &self,
        id: &str,
        messages: &mut mpsc::UnboundedReceiver<ActorMessage>,
    ) -> Option<ActorMessage> {
        let mut actors = locked(&self.actors);
        let message = messages.try_recv().ok();
        if message.is_none() {
            actors.remove(id);
        }
        message
    }
}

#[cfg(test)]
mod apart_tests;
#[cfg(test)]
mod apply_end_tests;
#[cfg(test)]
mod apply_fixture;
#[cfg(test)]
mod apply_rule_tests;
#[cfg(test)]
mod apply_tests;
#[cfg(test)]
mod launch_tests;
#[cfg(test)]
mod next_tests;
#[cfg(test)]
mod queue_tests;
#[cfg(test)]
mod reopen_tests;
#[cfg(test)]
mod requests_stop_tests;
#[cfg(test)]
mod requests_tests;
#[cfg(test)]
mod restore_tests;
#[cfg(test)]
mod state_tests;
#[cfg(test)]
mod store_tests;
#[cfg(test)]
mod test_fixture;
#[cfg(test)]
mod timeline_tests;
