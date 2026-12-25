//! The actor of one conversation: the only writer of its rows and the only holder of its
//! connection to the host. Each step that sends something is stored with its number first, so that
//! after a crash the numbers tell what happened.

mod attach;
mod end_host;
mod folder;
mod hold;
mod idle;
#[cfg(test)]
mod idle_tests;
mod instruct;
mod link;
mod records;
mod reopen;
#[cfg(test)]
mod retry_tests;
mod setting;
mod trust;
#[cfg(test)]
mod waits_tests;
mod watch;

pub(super) use attach::runs;
pub(super) use hold::Inbox;
pub(super) use records::{Ask, Sends};

use super::{
    alone::Turn,
    apply::{Change, apply},
    conversation::features_of,
    launch::{LaunchError, TAKE_OVER},
    model::*,
    reopen::ReopenFor,
    restore::Found,
    store::{self as chats, ChatRow, ReadChat},
    wire::{CompactChat, ConfigureChat},
};
use crate::{
    model::{AgentTask, AgentsError},
    service::{AgentsService, Result, now_ms},
    state::AgentState,
};
use devbox_harness::{
    adapter::{self, ChatFeatures, Input},
    client::{HostClient, HostTarget},
};
use devbox_protocol::{Fail, Internal};
use idle::Rest;
use link::{Link, process_of};
use std::{convert::Infallible, path::PathBuf, sync::Arc};
use tokio::{
    sync::{mpsc, oneshot},
    time::{Duration, Instant, sleep, sleep_until, timeout_at},
};

/// How many records, and bytes of them, are taken in before anything else gets a turn.
const BATCH: usize = 256;
const BATCH_BYTES: usize = 1024 * 1024;
/// How long added text alone may stay unstored.
const SAVE: Duration = Duration::from_secs(5);
/// The least time between two notices of added text.
const PUBLISH: Duration = Duration::from_millis(50);
/// The most text one notice carries.
const NOTICE_BYTES: usize = 32 * 1024;
/// How long a tool has to open after it started.
const OPEN: Duration = Duration::from_secs(90);
/// The same from the moment on when it waits for another program: the adapter asks for 90 seconds.
const OPEN_WAITING: Duration = Duration::from_secs(180);
/// How long an ending tool has before its generation is taken back.
const END: Duration = Duration::from_secs(10);

pub(crate) enum ActorMessage {
    Launch {
        tool: Option<crate::command_path::ResolvedCommand>,
        once: Option<super::wire::TrustAnswer>,
        reply: oneshot::Sender<Result<()>>,
    },
    /// Without a task in its answer there is something to end first, which only `ReopenHeld` does.
    Reopen {
        request: ReopenChat,
        reply: oneshot::Sender<Result<Option<AgentTask>>>,
    },
    /// Everything but the next two waits from now on, until the sender of `until` is gone.
    Hold {
        until: oneshot::Receiver<Infallible>,
        reply: oneshot::Sender<Result<()>>,
    },
    Stop {
        reply: oneshot::Sender<Result<()>>,
    },
    /// `stop_running`: the user confirmed that everything of this task ends.
    ReopenHeld {
        trust: Option<super::wire::TrustAnswer>,
        why: ReopenFor,
        stop_running: bool,
        reply: oneshot::Sender<Result<()>>,
    },
    Submit {
        request: SubmitInstruction,
        reply: oneshot::Sender<Result<QueuedInstruction>>,
    },
    Queue {
        request: ChangeQueue,
        reply: oneshot::Sender<Result<ChatQueue>>,
    },
    Respond {
        request: RespondRequest,
        reply: oneshot::Sender<Result<()>>,
    },
    Interrupt {
        request: InterruptChat,
        reply: oneshot::Sender<Result<()>>,
    },
    /// Answers whether the tool has to be opened again for it first. `held`: asked by whoever
    /// holds the conversation to do that.
    Configure {
        request: ConfigureChat,
        held: bool,
        reply: oneshot::Sender<Result<bool>>,
    },
    Compact {
        request: CompactChat,
        reply: oneshot::Sender<Result<()>>,
    },
}

/// Answers a message that nothing is done for.
fn refuse(message: ActorMessage, error: Fail<AgentsError>) {
    match message {
        ActorMessage::Launch { reply, .. }
        | ActorMessage::Hold { reply, .. }
        | ActorMessage::Stop { reply }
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

async fn until(at: Option<Instant>) {
    match at {
        Some(at) => sleep_until(at).await,
        None => std::future::pending().await,
    }
}

/// A step of the adapter, or a write of what it said, panicked.
struct Panicked;

/// What a conversation without a connection waits for.
enum Watch {
    /// Another conversation opens this tool, which can only be opened alone: nothing is started
    /// before that is over or `until` has come.
    Turn {
        at: Instant,
        until: Instant,
        tool: String,
    },
    /// The host is looked for again.
    Again(Instant),
    /// The store did not answer the first step: it is taken again, with what was found then.
    Arrive(Instant, Option<Found>),
    /// A host that nothing may be written to is waited for until it is gone. Until then nothing
    /// starts a second process for the conversation.
    Gone {
        at: Instant,
        socket: PathBuf,
        generation: u32,
        /// Also until no scope of the generation runs.
        scope: bool,
        then: After,
    },
}

/// What a conversation does once the host it waited for is gone.
#[derive(Clone, Copy)]
enum After {
    /// It ended without saying how.
    End,
    /// It knew more than the database.
    Stale,
    /// The conversation was over before.
    Quiet,
}

pub(super) struct Actor {
    svc: Arc<AgentsService>,
    id: String,
    inbox: Inbox,
    link: Option<Box<Link>>,
    watch: Option<Watch>,
    /// Its tool may be started, and no other's before this one has opened.
    turn: Option<Turn>,
    /// An ask of this actor stored an instruction that a tool which is off has to get.
    open_wanted: bool,
    admitted: Option<crate::command_path::ResolvedCommand>,
    /// An answer for the last look of this opening only. Never read back from storage.
    once: Option<super::wire::TrustAnswer>,
    /// The last write found a setting that needs the tool opened again, and whether that write
    /// came with a yes to the end of what runs.
    reopen_wanted: Option<bool>,
    /// What waits is not stopped yet after a restart: nothing is done before it is.
    unstopped: bool,
    rest: Rest,
}

impl Actor {
    pub(super) fn new(
        svc: Arc<AgentsService>,
        id: String,
        messages: mpsc::UnboundedReceiver<ActorMessage>,
    ) -> Self {
        Self {
            svc,
            id,
            inbox: Inbox::new(messages),
            link: None,
            watch: None,
            turn: None,
            open_wanted: false,
            admitted: None,
            once: None,
            reopen_wanted: None,
            unstopped: false,
            rest: Rest::new(),
        }
    }

    /// `found`: what the daemon's start saw of this task's hosts. `stop_waiting`: that start
    /// did not stop what waits here.
    pub(super) async fn run(mut self, found: Option<Found>, stop_waiting: bool) {
        let stop = self.svc.stop.clone();
        self.unstopped = stop_waiting;
        if let Err(error) = self.begin(found).await {
            self.log_failure(&error);
        }
        loop {
            self.pass_turn();
            let wanted = self.link.as_ref().is_some_and(|link| link.open_failed);
            if wanted && let Err(error) = self.end_tool().await {
                self.log_failure(&error);
            }
            if let Some(ends) = self.reopen_wanted.take()
                && !stop.is_cancelled()
            {
                self.open_for_setting(ends).await;
            }
            // A one-time answer may cross only the immediate dispatch above. A cancelled
            // or deferred opening must not lend it to a later request.
            self.once = None;
            let rests_at = self.rests_at();
            let Some(link) = &mut self.link else {
                let at = self.watch.as_ref().map(|watch| match watch {
                    Watch::Again(at)
                    | Watch::Arrive(at, _)
                    | Watch::Gone { at, .. }
                    | Watch::Turn { at, .. } => *at,
                });
                if at.is_some() || self.inbox.held() {
                    tokio::select! {
                        biased;
                        _ = stop.cancelled() => {
                            self.watch = None;
                            self.inbox.let_go();
                        }
                        Some(taken) = self.inbox.next() => self.take_up(taken).await,
                        () = until(at) => self.look().await,
                    }
                    continue;
                }
                match self.svc.chats.leave(&self.id, &mut self.inbox) {
                    Some(message) => {
                        self.handle(message).await;
                        continue;
                    }
                    None => return,
                }
            };
            self.svc.shorten_open(&mut link.open_until);
            let deadline = link.deadline();
            tokio::select! {
                biased;
                _ = stop.cancelled() => self.release().await,
                Some(taken) = self.inbox.next() => self.take_up(taken).await,
                () = until(deadline) => self.due().await,
                entry = link.client.next() => self.records(entry).await,
                () = until(rests_at) => self.rest().await,
            }
        }
    }

    async fn features(&mut self) -> Result<ChatFeatures> {
        let (chat, task) = self.row().await?;
        self.svc.chat_profile(&task, &chat.record.tool)?;
        Ok(features_of(&chat.record))
    }

    /// A task that closed while its conversation was held takes nothing any more. While a process
    /// of before is out of reach nothing is opened, sent or set.
    async fn refuse_old(&mut self, message: ActorMessage) -> Option<ActorMessage> {
        let task = self.svc.get(&self.id).await;
        if matches!(&task, Ok(task) if task.state == AgentState::Closed) {
            let state = "closed".into();
            refuse(message, AgentsError::BadState { state }.into());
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
            | ActorMessage::Stop { .. }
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

    async fn handle(&mut self, message: ActorMessage) {
        self.rest.used = Instant::now();
        if self.unstopped {
            let found = match self.watch.take() {
                Some(Watch::Arrive(_, found)) => found,
                _ => None,
            };
            if let Err(error) = self.begin(found).await {
                self.log_failure(&error);
                return refuse(message, error);
            }
        }
        let Some(message) = self.refuse_old(message).await else {
            return;
        };
        match message {
            ActorMessage::Launch { reply, once, tool } => {
                self.admitted = tool;
                self.once = once;
                self.start(reply).await;
            }
            ActorMessage::Reopen { request, reply } => self.reopen(request, reply).await,
            ActorMessage::Hold { until, reply } => self.hold(until, reply).await,
            ActorMessage::Stop { reply } => {
                let _ = reply.send(self.stop().await);
            }
            ActorMessage::ReopenHeld {
                trust,
                why,
                stop_running,
                reply,
            } => {
                self.once = trust;
                self.reopen_held(why, stop_running, reply).await;
            }
            ActorMessage::Submit { request, reply } => match self.features().await {
                Ok(features) => {
                    let adapter = self.link.as_ref().and_then(|link| link.adapter.as_deref());
                    let ask = Ask::submit_to(request, features, self.svc.paths.clone(), adapter);
                    self.ask_to_send(ask, reply).await
                }
                Err(error) => {
                    let _ = reply.send(Err(error));
                }
            },
            ActorMessage::Queue { request, reply } => match self.features().await {
                Ok(features) => {
                    self.ask_to_send(
                        Ask::change(request, features, self.svc.paths.clone()),
                        reply,
                    )
                    .await
                }
                Err(error) => {
                    let _ = reply.send(Err(error));
                }
            },
            ActorMessage::Respond { request, reply } => {
                let _ = reply.send(self.asked(Ask::respond(request)).await);
            }
            ActorMessage::Interrupt { request, reply } => {
                let _ = reply.send(self.asked(Ask::interrupt(request)).await);
            }
            ActorMessage::Configure {
                request,
                held,
                reply,
            } => {
                let _ = reply.send(self.configure(request, held).await);
            }
            ActorMessage::Compact { request, reply } => {
                let _ = reply.send(self.compact(request).await);
            }
        }
    }

    fn log_failure(&self, error: &Fail<AgentsError>) {
        // A domain error's detail can name a folder or quote a file: the code alone.
        match error {
            Fail::Domain(code) => {
                tracing::error!(agent = %self.id, %code, "a conversation could not go on")
            }
            Fail::Internal(_) => {
                tracing::error!(agent = %self.id, "a conversation could not go on")
            }
        }
    }

    async fn row(&mut self) -> Result<(ChatRow, AgentTask)> {
        let id = self.id.clone();
        let task = self.svc.get(&self.id).await?;
        let chat = self
            .svc
            .db
            .read(move |tx| chats::read(tx, &id))
            .await
            .internal("read conversation")?;
        match chat {
            ReadChat::Found(chat) => Ok((*chat, task)),
            ReadChat::Unreadable { .. } => Err(AgentsError::ChatUnreadable {}.into()),
            ReadChat::Absent => Err(AgentsError::NotChat {}.into()),
        }
    }

    async fn start_failed(&mut self, generation: u32, error: LaunchError) {
        if matches!(error, LaunchError::NoAnswer)
            && let Err(stuck) = self.svc.withdraw_start(&self.id, generation).await
        {
            self.log_failure(&stuck);
            return self.not_taken_back(generation, error.failure()).await;
        }
        let failure = error.failure();
        let at_ms = now_ms();
        let changes = vec![
            Change::Failed { at_ms, failure },
            Change::Over { at_ms, asked: true },
        ];
        let stored = self
            .svc
            .chat_write(&self.id, generation, move |tx, chat, task| {
                apply(tx, chat, task, changes)
            })
            .await;
        if let Err(error) = stored {
            self.log_failure(&error);
            self.again();
        }
    }

    /// The generation may still run: its failure is stored and its process is not `Off`.
    async fn not_taken_back(&mut self, generation: u32, failure: ChatFailure) {
        tracing::error!(agent = %self.id, generation, "a start was not taken back");
        let at_ms = now_ms();
        let stored = self
            .svc
            .chat_write(&self.id, generation, move |tx, chat, task| {
                chat.record.process = ChatProcess::Unknown;
                apply(tx, chat, task, vec![Change::Failed { at_ms, failure }])
            })
            .await;
        if let Err(error) = stored {
            self.log_failure(&error);
        }
        self.watch_start(generation);
    }

    /// (4): until the host listens.
    async fn connect(&mut self, target: HostTarget) {
        let deadline = Instant::now() + TAKE_OVER;
        let connected = loop {
            if self.svc.stop.is_cancelled() {
                return;
            }
            match timeout_at(deadline, HostClient::connect(&target, 0)).await {
                Ok(Ok((client, hello))) => {
                    // Read at once: a pid read later may be another process's.
                    let host = process_of(hello.host_pid);
                    break Some(((client, host), hello));
                }
                Ok(Err(_)) if Instant::now() < deadline => {
                    sleep(Duration::from_millis(100)).await;
                }
                _ => break None,
            }
        };
        let Some((connected, hello)) = connected else {
            return self
                .start_failed(target.generation, LaunchError::NoAnswer)
                .await;
        };
        let (chat, task) = match self.row().await {
            Ok(row) => row,
            Err(error) => {
                self.log_failure(&error);
                return self.again();
            }
        };
        let tool = crate::reserve::named_tool(&chat.record.tool);
        let (Some(tool), Some(_)) = (tool, &chat.record.open) else {
            // Nothing could speak to this host, so the start is taken back.
            return self
                .start_failed(target.generation, LaunchError::NoAnswer)
                .await;
        };
        self.go_on(connected, &hello, chat, &task, tool, None).await;
    }

    /// What a timer is due for.
    async fn due(&mut self) {
        let Some(link) = &mut self.link else {
            return;
        };
        let now = Instant::now();
        if !link.unsent.is_empty() && now >= link.published + PUBLISH {
            self.svc.publish(&self.id, link);
        }
        if link.wake_at.is_some_and(|at| now >= at) {
            link.wake_at = None;
            if self
                .svc
                .step(&self.id, link, Input::Wake, now_ms())
                .is_err()
            {
                return self.panicked().await;
            }
        }
        if link.open_until.is_some_and(|at| now >= at) {
            link.open_until = None;
            self.svc.forget_tool(&link.named);
            link.changes.push(Change::Failed {
                at_ms: now_ms(),
                failure: ChatFailure::Open {
                    why: adapter::OpenFailure::Tool {
                        message: String::new(),
                    },
                },
            });
            link.open_failed = true;
            link.urgent = true;
        }
        if link.urgent || link.save_at.is_some_and(|at| now >= at) {
            self.commit(true).await;
        }
    }

    /// Lets go of the connection after storing what is here. The host and the tool get nothing.
    async fn release(&mut self) {
        self.commit(false).await;
        self.link = None;
    }

    /// Stops this conversation alone, leaves the host and the tool, and does not try again.
    async fn panicked(&mut self) {
        if let Some(link) = self.link.take() {
            self.broke(link.generation).await;
        }
    }

    async fn broke(&mut self, generation: u32) {
        tracing::error!(agent = %self.id, generation, "a conversation panicked");
        let stored = self
            .svc
            .chat_write(&self.id, generation, |_, chat, _| {
                chat.record.process = ChatProcess::Unknown;
                Ok(())
            })
            .await;
        if let Err(error) = stored {
            self.log_failure(&error);
        }
        self.watch_gone(generation);
    }
}
