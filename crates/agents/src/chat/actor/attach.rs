//! The host of the stored generation: the first thing an actor looks for, and what it looks for
//! again after it lost the connection. The rows of the table are decided in `restore.rs`.

use super::{
    Actor, After, OPEN, Watch,
    end_host::{Ended, gone},
    link::{Link, Replay, process_of},
};
use crate::{
    chat::{
        apply::{Change, apply},
        launch::LaunchError,
        model::*,
        queue::pause,
        restore::{Answers, Found, Scopes, Then, start_wait, then},
        store::{self as chats, ChatRow, ReadChat},
        write::ChatWrite,
    },
    model::AgentTask,
    service::{Result, now_ms},
    state::AgentState,
};
use devbox_core::log::place_only;
use devbox_harness::{
    adapter::{self, Adapter, Input, Tool},
    client::{ConnectError, Hello, HostClient, HostTarget, Received},
    wire::{Entry, ToHost},
};
use devbox_protocol::{Fail, Internal};
use nix::{
    sys::signal::{Signal, killpg},
    unistd::Pid,
};
use std::panic::{AssertUnwindSafe, catch_unwind};
use tokio::{
    net::UnixStream,
    time::{Duration, Instant, sleep, timeout},
};

/// Between two looks for a host that is not connected.
const AGAIN: Duration = Duration::from_secs(1);
/// How long a tool left without its host has after SIGTERM.
const LEFT_WAIT: Duration = Duration::from_secs(2);

/// The pid and start time name a process that still runs.
pub(super) fn runs(process: (i32, u64)) -> bool {
    let zombie = std::fs::read_to_string(format!("/proc/{}/stat", process.0))
        .ok()
        .and_then(|stat| Some(stat.rsplit_once(')')?.1.trim_start().starts_with('Z')));
    zombie == Some(false) && u32::try_from(process.0).ok().and_then(process_of) == Some(process)
}

impl Actor {
    pub(super) fn target(&self, generation: u32) -> HostTarget {
        HostTarget {
            socket: self.svc.paths.agent_socket(&self.id, generation),
            task: self.id.clone(),
            generation,
        }
    }

    /// The connection is to be made again.
    pub(super) fn again(&mut self) {
        if !self.svc.stop.is_cancelled() {
            self.watch = Some(Watch::Again(Instant::now() + AGAIN));
        }
    }

    /// Waits until the host of `generation`, which nothing may be written to, is gone.
    pub(super) fn watch_gone(&mut self, generation: u32) {
        self.watch_gone_then(generation, After::End);
    }

    fn watch_gone_then(&mut self, generation: u32, then: After) {
        self.watch = Some(Watch::Gone {
            at: Instant::now() + AGAIN,
            socket: self.target(generation).socket,
            generation,
            scope: false,
            then,
        });
    }

    /// The same for a start that was not taken back. It may not have a socket yet, so its scope
    /// has to be known to be gone too.
    pub(super) fn watch_start(&mut self, generation: u32) {
        self.watch_gone(generation);
        if let Some(Watch::Gone { scope, .. }) = &mut self.watch {
            *scope = true;
        }
    }

    pub(super) async fn stored_chat(&mut self) -> Result<(ReadChat, AgentTask)> {
        let id = self.id.clone();
        let task = self.svc.get(&self.id).await?;
        let chat = self
            .svc
            .db
            .read(move |tx| chats::read(tx, &id))
            .await
            .internal("read conversation")?;
        Ok((chat, task))
    }

    /// Takes the first step: stops what waits, where the daemon's start did not, and only then
    /// arrives. Nothing of the conversation is done before that is stored.
    pub(super) async fn begin(&mut self, found: Option<Found>) -> Result<()> {
        self.watch = None;
        if self.unstopped {
            if let Err(error) = self.stop_waiting().await {
                self.watch = Some(Watch::Arrive(Instant::now() + AGAIN, found));
                return Err(error);
            }
            self.unstopped = false;
            self.svc.chats.stopped(&self.id);
        }
        self.arrive(found).await;
        Ok(())
    }

    /// Stops what waits, for a conversation that the daemon's start did not reach.
    async fn stop_waiting(&mut self) -> Result<()> {
        let (ReadChat::Found(chat), _) = self.stored_chat().await? else {
            return Ok(());
        };
        if chat.generation == 0 {
            return Ok(());
        }
        let stored = self
            .svc
            .chat_write(&self.id, chat.generation, |tx, chat, _| {
                pause(tx, chat, PauseReason::Restarted).internal("pause instructions")
            })
            .await?;
        match stored {
            ChatWrite::Panicked => Err(Fail::Internal("a conversation panicked".into())),
            _ => Ok(()),
        }
    }

    /// The hosts of other generations, then the stored one's.
    pub(super) async fn arrive(&mut self, found: Option<Found>) {
        let (read, task) = match self.stored_chat().await {
            Ok(stored) => stored,
            Err(error) => {
                self.log_failure(&error);
                self.watch = Some(Watch::Arrive(Instant::now() + AGAIN, found));
                return;
            }
        };
        if task.state == AgentState::Closed {
            return;
        }
        let chat = match read {
            ReadChat::Found(chat) => *chat,
            ReadChat::Unreadable { generation } => {
                if let Err(error) = self
                    .svc
                    .chat_write(&self.id, generation, |_, _, _| Ok(()))
                    .await
                {
                    self.log_failure(&error);
                }
                return;
            }
            ReadChat::Absent => return,
        };
        let found = match found {
            Some(found) => found,
            None if chat.generation == 0 => return,
            None => Found {
                sockets: self.svc.sockets_of(&self.id),
                scopes: Scopes::NotAsked,
            },
        };
        let mut generation = chat.generation;
        let mut foreign = None;
        let mut newer = None;
        for other in found.sockets.iter().copied().filter(|of| *of > generation) {
            match self.end_host(other, None).await {
                Ended::Yes => newer = newer.max(Some(other)),
                Ended::Unspeakable | Ended::NotYet => foreign = Some(other),
                Ended::Nobody => {}
            }
        }
        if let Some(newer) = newer {
            self.stale(generation, newer).await;
            generation = newer;
        }
        for other in found.sockets.iter().copied().filter(|of| *of < generation) {
            let ended = self.end_host(other, None).await;
            if matches!(ended, Ended::Unspeakable | Ended::NotYet) {
                foreign = Some(other);
            }
        }
        if let Some(of) = foreign {
            self.unspeakable(generation).await;
            self.watch_gone(of);
        } else if generation > 0 && newer.is_none() {
            self.attach(&found.scopes).await;
        }
    }

    /// Looks at the host of the stored generation and does what the table says.
    pub(super) async fn attach(&mut self, scopes: &Scopes) {
        self.watch = None;
        let (chat, task) = match self.stored_chat().await {
            Ok((ReadChat::Found(chat), task)) => (*chat, task),
            // Neither read nor gone: looked at again.
            Ok(_) => return self.again(),
            Err(error) => {
                self.log_failure(&error);
                return self.again();
            }
        };
        if task.state == AgentState::Closed || chat.generation == 0 {
            return;
        }
        let generation = chat.generation;
        let target = self.target(generation);
        let connected = HostClient::connect(&target, chat.applied_seq).await;
        // Read at once: a pid read later may be another process's.
        let process = connected
            .as_ref()
            .ok()
            .and_then(|(_, hello)| process_of(hello.host_pid));
        let family = crate::profile::resolve(&self.svc.profiles, &task.profile)
            .and_then(|profile| crate::profile::chat_family(&profile));
        let tool = family.map(adapter::tool);
        let loaded = match (tool, &chat.adapter) {
            (Some(tool), Some(saved)) => {
                let _place = place_only();
                // A panic leaves it unread, like a state of another version.
                catch_unwind(AssertUnwindSafe(|| tool.load(saved)))
                    .ok()
                    .flatten()
                    .map(Some)
            }
            (Some(_), None) => Some(None),
            (None, _) => None,
        };
        let answers = match &connected {
            Ok((_, hello)) => Answers::Hello {
                last_write: hello.last_write,
                readable: loaded.is_some() && chat.record.open.is_some(),
            },
            Err(ConnectError::Absent) => Answers::Nobody,
            Err(ConnectError::Refused { .. }) => Answers::Refused,
            Err(_) => Answers::Silent,
        };
        match then(chat.record.process, chat.record.sent_write, answers) {
            Then::GoOn => {
                if let (Ok((client, hello)), Some(tool), Some(adapter)) = (connected, tool, loaded)
                {
                    self.go_on(client, &hello, chat, &task, tool, adapter).await;
                }
            }
            Then::Confirm => {
                if let Ok((mut client, _)) = connected {
                    // The greeting was the confirmation, and the host leaves on it.
                    let closed = async { while client.next().await.is_some() {} };
                    if timeout(LEFT_WAIT, closed).await.is_err()
                        && self.end_host(generation, Some((client, process))).await == Ended::NotYet
                    {
                        self.unspeakable(generation).await;
                        self.watch_gone_then(generation, After::Quiet);
                    }
                }
            }
            Then::EndAsStale => {
                let connected = connected.ok().map(|(client, _)| (client, process));
                if self.end_host(generation, connected).await == Ended::NotYet {
                    self.unspeakable(generation).await;
                    return self.watch_gone_then(generation, After::Stale);
                }
                self.stale(generation, generation).await;
            }
            Then::AwaitStart => self.await_start(&chat, &target, scopes).await,
            Then::SuddenEnd => self.sudden_end(generation).await,
            Then::Unknown => {
                self.unspeakable(generation).await;
                self.watch_gone(generation);
            }
            Then::Again => self.again(),
            Then::Nothing => {}
        }
    }

    /// Takes the connection up where the store stands.
    pub(super) async fn go_on(
        &mut self,
        client: HostClient,
        hello: &Hello,
        chat: ChatRow,
        task: &AgentTask,
        tool: &'static dyn Tool,
        adapter: Option<Box<dyn Adapter>>,
    ) {
        let Some(open) = chat.record.open.clone() else {
            return;
        };
        let generation = chat.generation;
        let id = format!("g{generation}:prepare");
        let preparing = {
            let chat = self.id.clone();
            self.svc
                .db
                .read(move |tx| Ok(chats::item(tx, &chat, &id)?.is_some()))
                .await
                .unwrap_or_default()
        };
        // It was taken for unreachable, and it is not.
        let mut process = chat.record.process;
        if process == ChatProcess::Unknown {
            process = if task.state == AgentState::Preparing {
                ChatProcess::Starting
            } else {
                ChatProcess::On
            };
            let stored = self
                .svc
                .chat_write(&self.id, generation, move |_, chat, _| {
                    chat.record.process = process;
                    Ok(())
                })
                .await;
            if let Err(error) = stored {
                self.log_failure(&error);
                return self.again();
            }
        }
        // What an earlier connection held would win over the replayed pieces.
        self.svc.live.clear(&self.id);
        let mut link = Link::new(client, hello, &chat, generation, tool, open);
        link.wake_at = adapter
            .as_ref()
            .and_then(|adapter| adapter.wake())
            .map(|wake| Instant::now() + wake);
        link.adapter = adapter;
        link.preparing = preparing;
        // A failure is stored and the process was not ended: that is still to do.
        link.open_failed = chat.record.failure.is_some();
        if process == ChatProcess::Starting && link.adapter.is_some() {
            link.open_until = Some(Instant::now() + OPEN);
        }
        link.replay = Some(Replay {
            next_seq: hello.next_seq,
            last_write: hello.last_write,
            sent: chat.record.sent_write,
            held: Vec::new(),
        });
        self.link = Some(Box::new(link));
        // Where the open items are, for the text that is added to them.
        self.stored().await;
        self.caught_up().await;
    }

    /// Once the records of before the connection are taken: what the host never got is told to
    /// the adapter, and then what was written meanwhile goes out. Only what was stored before
    /// connecting can be lost that way; a later number has not been sent yet.
    pub(super) async fn caught_up(&mut self) {
        let Some(link) = &self.link else {
            return;
        };
        let Some(replay) = &link.replay else {
            return;
        };
        if link.reached.seq + 1 < replay.next_seq {
            return;
        }
        let (last_write, sent) = (replay.last_write, replay.sent);
        // The records first.
        self.commit(true).await;
        let Some(link) = &mut self.link else {
            return;
        };
        if !link.over {
            for id in last_write + 1..=sent {
                if self
                    .svc
                    .step(&self.id, link, Input::NotWritten(id), now_ms())
                    .is_err()
                {
                    return self.panicked().await;
                }
            }
            if last_write < sent {
                link.reached.written = link.reached.written.max(sent);
                self.commit(true).await;
            }
        }
        let Some(link) = &mut self.link else {
            return;
        };
        for write in link
            .replay
            .take()
            .map(|replay| replay.held)
            .unwrap_or_default()
        {
            let _ = link
                .client
                .send(ToHost::Write { id: write.id }, write.bytes);
        }
    }

    /// A host that may still be on its way. One that does not come is taken back.
    async fn await_start(&mut self, chat: &ChatRow, target: &HostTarget, scopes: &Scopes) {
        let generation = chat.generation;
        let scope = match scopes {
            Scopes::NotAsked => self.scope(generation).await,
            listed => self.svc.use_scope && listed.may_run(generation),
        };
        let file = self
            .svc
            .paths
            .host_start_file(&self.id, generation)
            .exists();
        let deadline = Instant::now() + start_wait(scope, file);
        let stop = self.svc.stop.clone();
        while Instant::now() < deadline {
            tokio::select! {
                _ = stop.cancelled() => return,
                _ = sleep(Duration::from_millis(100)) => {}
            }
            if UnixStream::connect(&target.socket).await.is_ok() {
                // Looked at again at once, and then it answers.
                self.watch = Some(Watch::Again(Instant::now()));
                return;
            }
        }
        self.end_left_tool(chat.record.tool_process).await;
        self.start_failed(generation, LaunchError::NoAnswer).await;
    }

    /// A tool whose host is gone is read by nobody, and must not go on writing the
    /// conversation. What it started apart has a group of its own and stays.
    pub(super) async fn end_left_tool(&mut self, process: Option<(i32, u64)>) {
        let Some(process) = process.filter(|process| runs(*process)) else {
            return;
        };
        let group = Pid::from_raw(process.0);
        let _ = killpg(group, Signal::SIGTERM);
        let deadline = Instant::now() + LEFT_WAIT;
        while killpg(group, None).is_ok() && Instant::now() < deadline {
            sleep(Duration::from_millis(20)).await;
        }
        let _ = killpg(group, Signal::SIGKILL);
    }

    /// The host is gone without saying how it ended.
    async fn sudden_end(&mut self, generation: u32) {
        match self.stored_chat().await {
            Ok((ReadChat::Found(chat), _)) => {
                self.end_left_tool(chat.record.tool_process).await;
            }
            Ok(_) => {}
            // Not over while the tool that was left has not been looked at.
            Err(error) => {
                self.log_failure(&error);
                return self.again();
            }
        }
        self.over(generation, false).await;
    }

    async fn over(&mut self, generation: u32, asked: bool) {
        let over = Change::Over {
            at_ms: now_ms(),
            asked,
        };
        let stored = self
            .svc
            .chat_write(&self.id, generation, move |tx, chat, task| {
                apply(tx, chat, task, vec![over])
            })
            .await;
        if let Err(error) = stored {
            self.log_failure(&error);
            self.again();
        }
    }

    /// The database is older than a host: instructions or answers it does not know have gone
    /// out. The conversation does not go on, and says that something is missing. The numbers of
    /// `generation` and the later ones up to `used` are not used again.
    pub(super) async fn stale(&mut self, generation: u32, used: u32) {
        tracing::warn!(agent = %self.id, generation, used, "a host knows more than the database");
        let at_ms = now_ms();
        let lost = Received {
            seq: 0,
            at_ms,
            entry: Entry::Lost { from: 0, to: 0 },
            body: Vec::new(),
        };
        let changes = vec![
            Change::Entry(lost),
            Change::Over {
                at_ms,
                asked: false,
            },
        ];
        let stored = self
            .svc
            .chat_write(&self.id, generation, move |tx, chat, task| {
                apply(tx, chat, task, changes)?;
                chat.generation = used;
                Ok(())
            })
            .await;
        if let Err(error) = stored {
            self.log_failure(&error);
        }
    }

    pub(super) async fn unspeakable(&mut self, generation: u32) {
        // A stopping daemon gave up on the host: that says nothing about it.
        if self.svc.stop.is_cancelled() {
            return;
        }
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
    }

    /// The timer of a conversation without a connection.
    pub(super) async fn look(&mut self) {
        match self.watch.take() {
            Some(Watch::Again(_)) => self.attach(&Scopes::NotAsked).await,
            Some(Watch::Arrive(_, found)) => {
                if let Err(error) = self.begin(found).await {
                    self.log_failure(&error);
                }
            }
            Some(Watch::Gone {
                socket,
                generation,
                scope,
                then,
                ..
            }) => {
                let there =
                    !gone(&socket, Duration::ZERO).await || (scope && self.scope(generation).await);
                let stored = if there {
                    None
                } else {
                    match self.stored_chat().await {
                        Ok((read, _)) => Some(read),
                        Err(error) => {
                            self.log_failure(&error);
                            None
                        }
                    }
                };
                let Some(stored) = stored else {
                    self.watch = Some(Watch::Gone {
                        at: Instant::now() + AGAIN,
                        socket,
                        generation,
                        scope,
                        then,
                    });
                    return;
                };
                // The host that was waited for can be of another generation than the stored one.
                match stored {
                    ReadChat::Found(chat) if chat.generation < generation => {
                        self.stale(chat.generation, generation).await;
                        // The stored generation may have a host of its own.
                        self.arrive(None).await;
                    }
                    ReadChat::Found(chat) if chat.generation > generation => {
                        self.attach(&Scopes::NotAsked).await
                    }
                    _ => match then {
                        After::End => self.sudden_end(generation).await,
                        After::Stale => self.stale(generation, generation).await,
                        After::Quiet => self.over(generation, true).await,
                    },
                }
            }
            None => {}
        }
    }

    /// Whether the scope of `generation` runs, or nobody can tell.
    pub(super) async fn scope(&mut self, generation: u32) -> bool {
        self.svc.use_scope && self.svc.scopes(&self.id).await.may_run(generation)
    }
}
