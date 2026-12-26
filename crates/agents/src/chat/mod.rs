//! Conversations: what is stored of them, and the one way it is written.
//!
//! The three numbers mean different things: `position` is the order on the screen, `change`
//! counts written items for reading on, and `head` says that the state around them changed.
//!
//! One actor per conversation owns its rows and its connection to the tool's host.

pub(crate) mod actor;
mod alone;
mod apart;
pub mod apply;
mod capabilities;
mod command;
mod compact;
mod conversation;
pub mod fault;
pub mod idle;
mod image_folder;
pub(crate) mod images;
pub(crate) mod launch;
pub mod live;
pub mod model;
pub mod next;
mod probe;
pub(crate) mod procs;
mod queue;
pub mod reopen;
mod requests;
pub(crate) mod restore;
mod send_images;
pub(crate) mod settings;
pub mod state;
pub mod store;
mod submit;
pub(crate) mod terminal_policy;
mod timeline;
pub mod to_terminal;
pub(crate) mod trust;
pub mod turn_changes;
pub mod wire;
pub(crate) mod work;
mod write;

pub(crate) use submit::reads_as_command;
pub use write::ChatWrite;

use crate::{
    model::{AgentMode, AgentTask, AgentsError},
    service::{AgentsService, Result},
    state::AgentState,
};
use actor::{Actor, ActorMessage, Inbox};
use devbox_protocol::Fail;
use restore::Found;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, MutexGuard, OnceLock, Weak},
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
    probes: capabilities::Probes,
    firsts: alone::Firsts,
    /// The conversations in which what waits was stopped, or had nothing to stop, since the
    /// daemon started.
    stopped: Mutex<HashSet<String>>,
    /// The tools that could not go on after a rest: none of their conversations is given one.
    restless: Mutex<HashSet<String>>,
    /// Held while files or rows of images change (see `images`).
    pub(crate) images: tokio::sync::Mutex<()>,
    image_reads: images::Reads,
}

/// Only a conversation that is not closed takes instructions and what belongs to them.
fn takes_input(task: &AgentTask) -> std::result::Result<(), AgentsError> {
    if task.mode != AgentMode::Chat {
        return Err(AgentsError::NotChat {});
    }
    if task.state == AgentState::Closed {
        return Err(AgentsError::BadState {
            state: "closed".into(),
        });
    }
    Ok(())
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Each change is one call on the map, so a panic elsewhere leaves it whole.
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

impl AgentsService {
    pub(crate) async fn launch_prepared(
        &self,
        id: &str,
        once: Option<wire::TrustAnswer>,
        tool: Option<crate::command_path::ResolvedCommand>,
    ) -> Result<()> {
        self.wait_before_launch().await;
        let launched = self
            .chats
            .ask(id, |reply| ActorMessage::Launch { reply, once, tool })
            .await;
        // Closing while this message waited for the actor is an ordinary cancellation.
        if matches!(&launched, Err(Fail::Domain(AgentsError::BadState { state })) if state == "closed")
        {
            tracing::info!(agent = %id, "conversation closed before launch");
            return Ok(());
        }
        launched
    }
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
        let service = self.service()?;
        takes_input(&service.get(id).await?)?;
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
        let gone = |_| Fail::Internal("conversation actor: left without an answer".into());
        answered.await.map_err(gone)?
    }

    fn service(&self) -> Result<Arc<AgentsService>> {
        let service = self.service.get().and_then(Weak::upgrade);
        service.ok_or_else(|| Fail::Internal("conversation actor: no service".into()))
    }

    /// Ends the tool of a conversation, held or not, and stores that it is off. What the tool
    /// started apart stays.
    pub(crate) async fn stop(&self, id: &str) -> Result<()> {
        self.ask(id, |reply| ActorMessage::Stop { reply }).await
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
        let stop_waiting = !locked(&self.stopped).contains(id);
        let actor = Actor::new(service.clone(), id.to_owned(), receiver);
        service.background.spawn(actor.run(found, stop_waiting));
        actors.entry(id.to_owned()).insert_entry(sender).into_mut()
    }

    fn stopped(&self, id: &str) {
        locked(&self.stopped).insert(id.to_owned());
    }

    fn never_rest(&self, tool: &str) {
        if locked(&self.restless).insert(tool.to_owned()) {
            tracing::warn!(
                tool,
                "idle conversations of this tool are not ended any more"
            );
        }
    }

    fn rests(&self, tool: &str) -> bool {
        !locked(&self.restless).contains(tool)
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
    fn leave(&self, id: &str, inbox: &mut Inbox) -> Option<ActorMessage> {
        let mut actors = locked(&self.actors);
        let message = inbox.take();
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
mod claude_card_tests;
#[cfg(test)]
mod command_tests;
#[cfg(test)]
mod compact_tests;
#[cfg(test)]
mod idle_tests;
#[cfg(test)]
mod images_safety_tests;
#[cfg(test)]
mod images_tests;
#[cfg(test)]
mod launch_tests;
#[cfg(test)]
mod next_tests;
#[cfg(test)]
mod probe_past_tests;
#[cfg(test)]
mod probe_tests;
#[cfg(test)]
mod procs_tests;
#[cfg(test)]
mod queue_stop_tests;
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
mod send_images_tests;
#[cfg(test)]
mod settings_folder_tests;
#[cfg(test)]
mod settings_tests;
#[cfg(test)]
mod settings_turn_tests;
#[cfg(test)]
mod state_tests;
#[cfg(test)]
mod store_tests;
#[cfg(test)]
mod terminal_fixture;
#[cfg(test)]
mod terminal_plan_tests;
#[cfg(test)]
pub(crate) mod test_fixture;
#[cfg(test)]
mod timeline_tests;
#[cfg(test)]
mod to_terminal_tests;
#[cfg(test)]
mod trust_registered_tests;
#[cfg(test)]
mod trust_tests;
#[cfg(test)]
mod turn_changes_tests;
#[cfg(test)]
mod wire_tests;
#[cfg(test)]
mod work_tests;
