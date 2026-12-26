//! The host of the stored generation: the first thing an actor looks for, and what it looks for
//! again after it lost the connection. The rows of the table are decided in `restore.rs`.

use super::{
    Actor, After, OPEN, OPEN_WAITING, Watch,
    end_host::{Connection, Ended},
    link::{Link, Replay, process_of},
};
use crate::{
    chat::{
        apply::restarted,
        launch::LaunchError,
        model::*,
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
    adapter::{Adapter, Input, Tool, Write},
    client::{ConnectError, Hello, HostClient, HostTarget},
    wire::{ToHost, WireError},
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
pub(super) const AGAIN: Duration = Duration::from_secs(1);
/// How long a tool left without its host has after SIGTERM.
const LEFT_WAIT: Duration = Duration::from_secs(2);

/// The pid and start time name a process that still runs.
pub(in crate::chat) fn runs(process: (i32, u64)) -> bool {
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
            .chat_write(&self.id, chat.generation, restarted)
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
            if let Err(error) = self.stale(generation, newer, true).await {
                self.log_failure(&error);
                return self.watch_gone_then(newer, After::Stale);
            }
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
        self.svc.at(crate::chat::fault::Fault::HostReattach).await;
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
        let tool = crate::reserve::named_tool(&chat.record.tool);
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
                    // Only a grant read *before* this greeting may use its host cursor.
                    if let Some(crate::delegation::calls::Grant::Waiting(v)) = chat.record.grant {
                        let first = hello.next_seq;
                        let saved = self
                            .svc
                            .chat_write(&self.id, generation, move |_, chat, _| {
                                use crate::delegation::calls::Grant;
                                if chat.record.grant == Some(Grant::Waiting(v)) {
                                    chat.record.grant = Some(Grant::From(first));
                                }
                                Ok(())
                            })
                            .await;
                        if !matches!(saved, Ok(ChatWrite::Done(()))) {
                            return self.again();
                        }
                    }
                    self.go_on((client, process), &hello, chat, &task, tool, adapter)
                        .await;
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
                if let Err(error) = self.stale(generation, generation, true).await {
                    self.log_failure(&error);
                    self.watch_gone_then(generation, After::Stale);
                }
            }
            Then::AwaitStart => self.await_start(&chat, &target, scopes).await,
            Then::SuddenEnd => self.sudden_end(generation, true).await,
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
        connected: Connection,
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
        let mut link = Link::new(
            connected,
            &chat,
            generation,
            task.delegated_by.is_some(),
            tool,
            open,
        );
        link.wake_at = adapter
            .as_ref()
            .and_then(|adapter| adapter.wake())
            .map(|wake| Instant::now() + wake);
        link.adapter = adapter;
        link.preparing = preparing;
        // A failure is stored and the process was not ended: that is still to do.
        link.open_failed = chat.record.failure.is_some();
        if process == ChatProcess::Starting && link.adapter.is_some() {
            let limit = if chat.record.waits_tool {
                OPEN_WAITING
            } else {
                OPEN
            };
            link.open_until = Some(Instant::now() + limit);
        }
        link.replay = Some(Replay {
            next_seq: hello.next_seq,
            last_write: hello.last_write,
            sent: chat.record.sent_write,
            held: Vec::new(),
        });
        // Also after a restart of the daemon.
        self.has_turn(&chat.record.tool, false);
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
        let child = link.child && !link.over;
        let held = link.replay.take().map(|replay| replay.held);
        self.send_writes(held.unwrap_or_default()).await;
        self.tell_calls(None).await;
        if self.holds_back() || (child && self.link.is_some()) {
            self.commit(true).await;
        }
    }

    /// Gives the host what was stored as to be sent and may still go out. A connection that does
    /// not take one is given up before anything later goes out, whose number would hide the gap:
    /// the next greeting says what arrived, and the adapter is told of the rest.
    pub(super) async fn send_writes(&mut self, writes: Vec<Write>) {
        let writes = self.allowed(writes).await;
        let Some(link) = &mut self.link else {
            return;
        };
        if std::mem::take(&mut link.telling) {
            self.svc.at(crate::chat::fault::Fault::TellReady).await;
        }
        if let Some((id, check)) = link.parent_instruction.take()
            && writes.iter().any(|w| link.instructions.contains(&w.id))
        {
            return self.write_parent(id, check, writes).await;
        }
        let taken = writes.into_iter().all(|write| {
            let message = ToHost::Write { id: write.id };
            // One that is gone shows at the next read; the records come again.
            !matches!(
                link.client.send(message, write.bytes),
                Err(WireError::TooLarge)
            )
        });
        if !taken {
            let generation = link.generation;
            tracing::error!(agent = %self.id, generation, "a host was not given a write");
            self.link = None;
            self.again();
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
    pub(super) async fn sudden_end(&mut self, generation: u32, alert: bool) {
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
        self.over(generation, false, alert).await;
    }
}
