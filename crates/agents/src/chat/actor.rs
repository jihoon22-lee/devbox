//! The actor of one conversation: the only writer of its rows and the only holder of its
//! connection to the host. Each step that sends something is stored with its number first, so that
//! after a crash the numbers tell what happened.

mod attach;
mod end_host;
mod link;
mod records;
mod reopen;
#[cfg(test)]
mod retry_tests;

pub(super) use records::Ask;

use super::{
    apply::{Change, apply},
    launch::{LaunchError, TAKE_OVER, end_process},
    model::*,
    restore::Found,
    store::{self as chats, ChatRow, ReadChat},
};
use crate::{
    model::{AgentTask, AgentsError},
    service::{AgentsService, Result, now_ms},
};
use devbox_harness::{
    adapter::{self, ChatFeatures, Input},
    client::{HostClient, HostTarget},
};
use devbox_protocol::{Fail, Internal};
use link::Link;
use std::{path::PathBuf, sync::Arc};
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
/// How long an ending tool has before its generation is taken back.
const END: Duration = Duration::from_secs(10);

pub(crate) enum ActorMessage {
    Launch {
        reply: oneshot::Sender<Result<()>>,
    },
    Reopen {
        request: ReopenChat,
        reply: oneshot::Sender<Result<AgentTask>>,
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
}

/// Answers a message that nothing is done for.
fn refuse(message: ActorMessage, error: Fail<AgentsError>) {
    match message {
        ActorMessage::Launch { reply }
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
    }
}

/// A step of the adapter, or a write of what it said, panicked.
struct Panicked;

/// What a conversation without a connection waits for.
enum Watch {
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
    link: Option<Box<Link>>,
    watch: Option<Watch>,
    /// An ask of this actor stored an instruction that a tool which is off has to get.
    open_wanted: bool,
    /// What waits is not stopped yet after a restart: nothing is done before it is.
    unstopped: bool,
}

impl Actor {
    pub(super) fn new(svc: Arc<AgentsService>, id: String) -> Self {
        Self {
            svc,
            id,
            link: None,
            watch: None,
            open_wanted: false,
            unstopped: false,
        }
    }

    /// `found`: what the daemon's start saw of this task's hosts. `stop_waiting`: that start
    /// did not stop what waits here.
    pub(super) async fn run(
        mut self,
        mut messages: mpsc::UnboundedReceiver<ActorMessage>,
        found: Option<Found>,
        stop_waiting: bool,
    ) {
        let stop = self.svc.stop.clone();
        self.unstopped = stop_waiting;
        if let Err(error) = self.begin(found).await {
            self.log_failure(&error);
        }
        loop {
            let wanted = self.link.as_ref().is_some_and(|link| link.open_failed);
            if wanted && let Err(error) = self.end_tool().await {
                self.log_failure(&error);
            }
            let Some(link) = &mut self.link else {
                if let Some(watch) = &self.watch {
                    let at = match watch {
                        Watch::Again(at) | Watch::Arrive(at, _) | Watch::Gone { at, .. } => *at,
                    };
                    tokio::select! {
                        biased;
                        _ = stop.cancelled() => self.watch = None,
                        Some(message) = messages.recv() => self.handle(message).await,
                        _ = sleep_until(at) => self.look().await,
                    }
                    continue;
                }
                match self.svc.chats.leave(&self.id, &mut messages) {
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
                Some(message) = messages.recv() => self.handle(message).await,
                () = async {
                    match deadline {
                        Some(at) => sleep_until(at).await,
                        None => std::future::pending().await,
                    }
                } => self.due().await,
                entry = link.client.next() => self.records(entry).await,
            }
        }
    }

    /// What the tool of this task's profile can do, as known before it is asked.
    async fn features(&mut self) -> Result<ChatFeatures> {
        let task = self.svc.get(&self.id).await?;
        let family = crate::profile::resolve(&self.svc.profiles, &task.profile)
            .and_then(|profile| crate::profile::chat_family(&profile));
        // Without its profile nothing is taken for harmless.
        Ok(family.map_or(
            ChatFeatures {
                slash_text: true,
                ..Default::default()
            },
            |family| adapter::tool(family).features(),
        ))
    }

    /// While a process of before is out of reach nothing is opened, sent or set.
    async fn refuse_old(&mut self, message: ActorMessage) -> Option<ActorMessage> {
        let task = self.svc.get(&self.id).await;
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
            // It is what ends a process of before.
            message @ ActorMessage::Reopen { .. } => Some(message),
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
            ActorMessage::Launch { reply } => self.start(reply).await,
            ActorMessage::Reopen { request, reply } => self.reopen(request, reply).await,
            ActorMessage::Submit { request, reply } => match self.features().await {
                Ok(features) => {
                    self.ask_to_send(Ask::submit(request, features), reply)
                        .await
                }
                Err(error) => {
                    let _ = reply.send(Err(error));
                }
            },
            ActorMessage::Queue { request, reply } => match self.features().await {
                Ok(features) => {
                    self.ask_to_send(Ask::change(request, features), reply)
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
                Ok(Ok(connected)) => break Some(connected),
                Ok(Err(_)) if Instant::now() < deadline => {
                    sleep(Duration::from_millis(100)).await;
                }
                _ => break None,
            }
        };
        let Some((client, hello)) = connected else {
            return self
                .start_failed(target.generation, LaunchError::NoAnswer)
                .await;
        };
        let (chat, task) = match self.row().await {
            Ok(row) => row,
            Err(error) => return self.log_failure(&error),
        };
        let family = crate::profile::resolve(&self.svc.profiles, &task.profile)
            .and_then(|profile| crate::profile::chat_family(&profile));
        let (Some(family), Some(_)) = (family, &chat.record.open) else {
            // Nothing could speak to this host, so the start is taken back.
            return self
                .start_failed(target.generation, LaunchError::NoAnswer)
                .await;
        };
        let tool = adapter::tool(family);
        self.go_on(client, &hello, chat, &task, tool, None).await;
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

    /// Ends the tool: a failed start, and later a reopening, an ending and an idle tool.
    pub(super) async fn end_tool(&mut self) -> Result<()> {
        let Some(link) = &mut self.link else {
            return Ok(());
        };
        link.open_failed = false;
        link.open_until = None;
        if link.ending || link.over {
            return Ok(());
        }
        link.ending = true;
        let (generation, host_pid) = (link.generation, link.host_pid);
        if self
            .svc
            .step(&self.id, link, Input::Close, now_ms())
            .is_err()
        {
            self.panicked().await;
            return Ok(());
        }
        self.commit(true).await;
        let stop = self.svc.stop.clone();
        let deadline = Instant::now() + END;
        while let Some(link) = &mut self.link {
            let due = link.deadline();
            tokio::select! {
                biased;
                _ = stop.cancelled() => {
                    self.release().await;
                    return Ok(());
                }
                _ = sleep_until(deadline) => break,
                () = async {
                    match due {
                        Some(at) => sleep_until(at).await,
                        None => std::future::pending().await,
                    }
                } => self.due().await,
                entry = link.client.next() => match entry {
                    Some(entry) => self.records(Some(entry)).await,
                    None => break,
                },
            }
        }
        // The host may still be starting. Scopes of earlier generations stay: they can hold the
        // user's servers.
        let Some(mut link) = self.link.take() else {
            return Ok(());
        };
        if let Err(error) = self.svc.withdraw_start(&self.id, generation).await {
            // What was taken in is stored; the generation is not over.
            self.link = Some(link);
            self.release().await;
            let failure = ChatFailure::Start {
                text: String::new(),
            };
            self.not_taken_back(generation, failure).await;
            return Err(error);
        }
        if !self.svc.use_scope
            && let Ok(pid) = i32::try_from(host_pid)
        {
            end_process(pid);
        }
        link.changes.push(Change::Over {
            at_ms: now_ms(),
            asked: true,
        });
        link.over = true;
        self.link = Some(link);
        self.commit(false).await;
        self.link = None;
        Ok(())
    }
}
