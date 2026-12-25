//! The steps of opening a generation: the first one of a conversation and every later one. Why it
//! is opened again is in `chat/reopen.rs`.

use super::{
    Actor, Ask, END, Sends, Watch,
    attach::runs,
    end_host::{Ended, gone},
    records::Answered,
    wake::Wake,
};
use crate::{
    chat::{
        apply::{Change, apply},
        fault::Fault,
        launch::raise_generation,
        model::*,
        next::{Next, Snapshot, next_step},
        queue::{pause, view},
        reopen::{ReopenFor, Standing, may_open},
        restore::Scopes,
        settings,
        store::{self as chats, ChatRow, ReadChat},
        wire::SettingChange,
        write::ChatWrite,
    },
    model::{AgentTask, AgentsError, Attention},
    past::free,
    service::{Result, now_ms},
    state::AgentState,
};
use devbox_harness::adapter::ChatContent;
use devbox_protocol::{Fail, Internal};
use rusqlite::Transaction;
use std::{collections::BTreeSet, sync::Arc};
use tokio::{
    sync::oneshot,
    time::{Duration, Instant},
};

pub(super) async fn work_folder(task: &AgentTask) -> Result<String> {
    tokio::fs::canonicalize(&task.workdir)
        .await
        .ok()
        .and_then(|folder| folder.into_os_string().into_string().ok())
        .ok_or_else(|| {
            AgentsError::FolderInvalid {
                path: task.workdir.clone(),
            }
            .into()
        })
}

/// Whether the tool may be opened on the stored conversation: no other task that is open has it.
fn unheld(tx: &Transaction<'_>, chat: &ChatRow) -> Result<()> {
    if let Some(conversation) = &chat.record.conversation {
        let (tool, id) = (&chat.record.tool, &conversation.id);
        free(tx, tool, id, Some(&chat.id)).internal("read who has the conversation")??;
    }
    Ok(())
}

impl Actor {
    /// (1): a new generation with its folder and its new id, stored before anything starts. A
    /// reopening first closes what the generation before left open.
    pub(super) async fn raise(
        &mut self,
        why: Option<ReopenFor>,
        wake: Option<&Wake>,
    ) -> Result<(ChatRow, AgentTask)> {
        let (chat, task) = self.row().await?;
        let folder = work_folder(&task).await?;
        let ticket = wake.and_then(|wake| wake.ticket.clone());
        let resume = wake.is_some_and(|wake| wake.resume);
        let fresh = uuid::Uuid::new_v4().hyphenated().to_string();
        let staged = self
            .staged
            .take()
            .filter(|_| why == Some(ReopenFor::Setting) && self.inbox.held());
        let raised = self
            .svc
            .chat_write(&self.id, chat.generation, move |tx, chat, task| {
                // Another task may have come to it since the way was cleared.
                unheld(tx, chat)?;
                if let Some(ticket) = ticket {
                    Wake::finish(tx, &chat.id, &ticket).internal("finish reopening")?;
                } else if why.is_some() && task.delegated_by.is_some() {
                    return Err(AgentsError::ChatOff {}.into());
                }
                if why.is_some() {
                    let over = Change::Over {
                        at_ms: now_ms(),
                        asked: true,
                    };
                    apply(tx, chat, task, vec![over])?;
                }
                if let Some(request) = staged {
                    if request.version != chat.record.settings_version {
                        return Err(AgentsError::SettingsChanged {
                            version: chat.record.settings_version,
                        }
                        .into());
                    }
                    // Cancelling an idle tool's pending change keeps its existing value.
                    let SettingChange::Set { key, value } = request.change else {
                        return Err(AgentsError::InvalidInput.into());
                    };
                    settings::change(&mut chat.record, key, value, now_ms());
                }
                if chat.record.blocked_reopen.take().is_some() {
                    // The previous end kept these changes for this generation.
                    settings::over(&mut chat.record);
                    if resume {
                        chat.record
                            .paused
                            .take_if(|why| matches!(why, PauseReason::Seats | PauseReason::Folder));
                    }
                }
                chat.record.folder_changed = false;
                raise_generation(chat, folder, fresh);
                // Nothing is opened before that question is answered.
                chat.record.paused.take_if(|why| *why == PauseReason::Trust);
                // What the user opens again sends nothing by itself, and tells of nothing before.
                if why.is_some_and(ReopenFor::by_user) {
                    pause(tx, chat, PauseReason::Ended).internal("pause instructions")?;
                    chat.record.untold = None;
                }
                // The answer before a changed setting is news still.
                let news = |told: &Attention| told.kind != "input";
                let kept = why == Some(ReopenFor::Setting);
                let told = task.attention.clone().filter(|told| kept && news(told));
                // The task is preparing again.
                if why.is_some() {
                    apply(tx, chat, task, Vec::new())?;
                    task.attention = task.attention.take().or(told);
                }
                Ok(chat.clone())
            })
            .await?;
        match raised {
            ChatWrite::Done(chat) => Ok((chat, task)),
            _ => Err(AgentsError::BadState {
                state: "closed".into(),
            }
            .into()),
        }
    }

    /// (2) to (4): the host of the raised generation and the connection to it.
    pub(super) async fn host(&mut self, chat: ChatRow, task: AgentTask) {
        if !self.has_turn(&chat.record.tool, false) {
            let until = Instant::now() + self.svc.turn_limit();
            return self.watch_turn(chat.record.tool, until);
        }
        // A delayed first turn still uses the program checked before folder consent.
        let admitted = self.admitted.take().filter(|_| chat.generation == 1);
        match self
            .svc
            .launch(&chat, &task, self.once.take(), admitted)
            .await
        {
            // A stopping daemon leaves the host for the next one.
            Ok(_) if self.svc.stop.is_cancelled() => {}
            Ok(target) => self.connect(target).await,
            Err(error) => self.start_failed(chat.generation, error).await,
        }
    }

    /// Answers once the generation is stored; what fails later shows as the task's state.
    pub(super) async fn start(&mut self, reply: oneshot::Sender<Result<()>>) {
        // What was found of this conversation is taken up first.
        if let Err(error) = self.arrived().await {
            let _ = reply.send(Err(error));
            return;
        }
        // A host that is still looked for would be a second one.
        if self.link.is_some() || self.watch.is_some() {
            let _ = reply.send(Ok(()));
            return;
        }
        let (chat, task) = match self.raise(None, None).await {
            Ok(raised) => raised,
            Err(error) => {
                let _ = reply.send(Err(error));
                return;
            }
        };
        let _ = reply.send(Ok(()));
        self.svc.reached(Fault::StartStored);
        self.host(chat, task).await;
    }

    /// `agents.reopen`. With something to end first it only checks: a tool that is still there, or
    /// what the user has confirmed, which also goes when the tool has ended meanwhile.
    pub(super) async fn reopen(
        &mut self,
        request: ReopenChat,
        reply: oneshot::Sender<Result<Option<AgentTask>>>,
    ) {
        let why = request.why();
        let checked = match self.may_reopen(Some(request.generation), why).await {
            // Before anything is ended.
            Ok(there) => {
                let trusted = self.trusted(request.trust, request.ask_again).await;
                trusted.map(|_| there)
            }
            Err(error) => Err(error),
        };
        let raised = match checked {
            Ok(there) if there || request.stop_running => {
                let _ = reply.send(Ok(None));
                return;
            }
            Ok(_) => self.reopen_as(why, false).await,
            Err(error) => Err(error),
        };
        match raised {
            Ok((chat, task)) => {
                let _ = reply.send(self.svc.get(&self.id).await.map(Some));
                self.svc.at(Fault::ReopenStored).await;
                self.host(chat, task).await;
            }
            Err(error) => {
                let _ = reply.send(Err(error));
            }
        }
    }

    /// The same for whoever holds the conversation: what is there is ended. A setting is stored
    /// before this, so one that cannot be opened for now waits for the user like the daemon's own.
    pub(super) async fn reopen_held(
        &mut self,
        why: ReopenFor,
        stop_running: bool,
        reply: oneshot::Sender<Result<()>>,
    ) {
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
            Err(error) if why == ReopenFor::Setting && !staged => {
                self.log_failure(&error);
                self.put_off().await;
                let _ = reply.send(Ok(()));
            }
            Err(error) => {
                let _ = reply.send(Err(error));
            }
        }
    }

    /// Every refusal but of what still runs, and whether a tool has to be ended first.
    /// `generation` is the one the user saw.
    async fn may_reopen(&mut self, generation: Option<u32>, why: ReopenFor) -> Result<bool> {
        // The table reads what the tool told so far.
        if self.link.is_some() {
            self.commit(true).await;
        }
        let (read, task) = self.stored_chat().await?;
        let chat = match read {
            ReadChat::Found(chat) => *chat,
            ReadChat::Unreadable { .. } => return Err(AgentsError::ResumeUnavailable.into()),
            ReadChat::Absent => return Err(AgentsError::NotChat {}.into()),
        };
        if generation.is_some_and(|generation| generation != chat.generation) {
            let generation = chat.generation;
            return Err(AgentsError::ChatChanged { generation }.into());
        }
        self.svc.chat_profile(&task, &chat.record.tool)?;
        let standing = self.standing(&chat, &task).await?;
        may_open(why, &standing, now_ms())?;
        self.nobody_else(&chat).await?;
        work_folder(&task).await?;
        Ok(self.link.is_some() || chat.record.process != ChatProcess::Off)
    }

    /// [`unheld`], before anything is ended or stored.
    async fn nobody_else(&mut self, chat: &ChatRow) -> Result<()> {
        let chat = chat.clone();
        let read = self.svc.db.read(move |tx| Ok(unheld(tx, &chat))).await;
        read.internal("read who has the conversation")?
    }

    async fn standing(&mut self, chat: &ChatRow, task: &AgentTask) -> Result<Standing> {
        let id = self.id.clone();
        let awaiting = chat.record.awaiting_turn.clone();
        let (rows, requests, awaited) = self
            .svc
            .db
            .read(move |tx| {
                let awaited = match &awaiting {
                    Some(instruction) => Some(chats::instruction(tx, instruction)?),
                    None => None,
                };
                Ok((
                    chats::unfinished(tx, &id)?,
                    chats::open_requests(tx, &id)?,
                    awaited,
                ))
            })
            .await
            .internal("read instructions")?;
        let record = &chat.record;
        Ok(Standing {
            generation: chat.generation,
            process: record.process,
            failed: task.state == AgentState::Failed,
            turn: record.turn.is_some(),
            requests: !requests.is_empty(),
            // One whose time is not known has waited long.
            awaiting_since: awaited.map(|found| {
                found.map_or(0, |(_, row)| {
                    row.stored.map_or(0, |stored| stored.sent_at())
                })
            }),
            sending_since: rows
                .iter()
                .filter(|row| row.state == InstructionState::Sending)
                .map(|row| row.stored.as_ref().map_or(0, StoredInstruction::sent_at))
                .min(),
            unknown: rows
                .iter()
                .any(|row| row.state == InstructionState::Unknown),
            stopping: record.stopping,
            asked_since: record.asked.as_ref().map(|asked| asked.at_ms),
            compacting_since: record.compacting,
        })
    }

    /// The work folder is there, no other task has the conversation, and the tool and the host of
    /// before are gone. What else an earlier generation left running is the user's and is not
    /// looked at.
    pub(super) async fn clear_way(&mut self, why: ReopenFor) -> Result<()> {
        let (chat, task) = self.row().await?;
        work_folder(&task).await?;
        self.nobody_else(&chat).await?;
        // What was not read, or lost its connection, is taken up first, so that what its host
        // still holds is stored.
        if self.link.is_none() {
            self.arrived().await?;
            if matches!(self.watch, Some(Watch::Again(_))) {
                self.attach(&Scopes::NotAsked).await;
            }
        }
        if let Err(error) = self.end_tool().await {
            self.log_failure(&error);
            return Err(AgentsError::OldProcess {}.into());
        }
        // The user looks at the conversation that is opened again: its notice says enough.
        let alert = !why.by_user();
        // The watch stays until what it waits for is settled.
        let watched = match self.watch {
            Some(Watch::Gone {
                generation,
                scope,
                then,
                ..
            }) => Some((generation, scope, then)),
            _ => None,
        };
        let stored = self.row().await?.0.generation;
        // A start that was not taken back may have no socket yet.
        if let Some((of, true, _)) = watched
            && (self.svc.withdraw_start(&self.id, of).await.is_err() || self.scope(of).await)
        {
            return Err(AgentsError::OldProcess {}.into());
        }
        let waited = watched.map(|(of, ..)| of);
        let mut generations: BTreeSet<u32> = self.svc.sockets_of(&self.id).into_iter().collect();
        generations.insert(stored);
        generations.extend(waited);
        let mut newer = None;
        for of in generations {
            let ended = self.end_host(of, None).await;
            if matches!(ended, Ended::Unspeakable | Ended::NotYet) {
                // Only the user's own reopening signals a process that takes no request.
                let signalled = ended == Ended::Unspeakable && why.by_user();
                if signalled {
                    self.signal_host(of).await;
                }
                let within = if signalled { END } else { Duration::ZERO };
                if !gone(&self.target(of).socket, within).await {
                    self.unspeakable(stored).await;
                    if waited != Some(of) {
                        self.watch_gone(of);
                    }
                    return Err(AgentsError::OldProcess {}.into());
                }
            }
            let was_there = ended != Ended::Nobody || waited == Some(of);
            if of > stored && was_there {
                newer = Some(of);
            }
        }
        if let Some(newer) = newer {
            self.stale(stored, newer, alert).await?;
        }
        let kept = self.watch.take();
        if let Some((of, _, then)) = watched
            && newer.is_none()
            && of == stored
        {
            if let Err(error) = self.settle(stored, then, alert).await {
                self.watch = kept;
                return Err(error);
            }
            // It was not stored either, and is looked at again.
            if self.watch.is_some() {
                return Err(Fail::Internal("an end was not stored".into()));
            }
        }
        // A tool whose host is gone.
        let left = self.row().await?.0.record.tool_process;
        if left.is_some_and(runs) {
            self.end_left_tool(left).await;
            if left.is_some_and(runs) {
                return Err(AgentsError::OldProcess {}.into());
            }
        }
        Ok(())
    }

    /// Whether `next_step` would have the tool opened once this ask is stored. What cannot be read
    /// counts as opened: then the way is cleared first, or the ask refused.
    pub(super) async fn opens(&mut self, sends: Sends) -> bool {
        let Ok((chat, _)) = self.row().await else {
            return true;
        };
        let id = self.id.clone();
        let read = self.svc.db.read(move |tx| chats::unfinished(tx, &id)).await;
        let Ok(rows) = read else {
            return true;
        };
        let unconfirmed = rows
            .iter()
            .filter(|row| row.state == InstructionState::Unknown);
        // The user is deciding about one of them.
        let unknown = unconfirmed.count() > usize::from(sends == Sends::Settled);
        let readable = rows.into_iter().filter(|row| row.stored.is_some());
        let mut queue: Vec<_> = readable.map(view).collect();
        let record = &chat.record;
        if sends == Sends::Waiting && record.blocked_reopen.is_some() {
            return true;
        }
        let mut direct = record
            .direct
            .as_deref()
            .filter(|id| queue.iter().any(|row| row.id == *id))
            .map(str::to_owned);
        // A request that is let through answers the folder's question, so that stop is over.
        let lifted = |why: &PauseReason| *why == PauseReason::Trust && sends != Sends::Settled;
        let mut paused = record.paused.filter(|why| !lifted(why));
        match sends {
            Sends::Nothing => return false,
            Sends::Now => direct = Some(String::new()),
            Sends::Reserved => queue.push(QueuedInstruction {
                id: String::new(),
                state: InstructionState::Queued,
                version: 1,
                content: ChatContent::Text {
                    text: String::new(),
                    images: vec![],
                },
                reason: None,
                at_ms: 0,
            }),
            Sends::Waiting => paused = None,
            Sends::Settled => {}
        }
        let next = next_step(&Snapshot {
            process: ChatProcess::Off,
            held: record.failure.is_some(),
            turn: false,
            requests: 0,
            sending: false,
            paused,
            unknown,
            queue: &queue,
            direct: direct.as_deref(),
            setting: None,
        });
        next == Next::Open
    }

    /// Whether the tool is off and an instruction would have it opened again.
    pub(super) async fn off(&mut self) -> bool {
        let (chat, task) = match self.stored_chat().await {
            Ok((ReadChat::Found(chat), task)) => (chat, task),
            Ok(_) => return false,
            Err(error) => {
                self.log_failure(&error);
                return false;
            }
        };
        chat.generation > 0
            && chat.record.process == ChatProcess::Off
            && task.state != AgentState::Failed
    }

    /// An ask that may make an instruction go out. With the tool off it is opened again for it.
    pub(super) async fn ask_to_send<T: Send + 'static>(
        &mut self,
        mut ask: Ask<T>,
        reply: oneshot::Sender<Result<T>>,
    ) {
        if ask.sends != Sends::Nothing {
            ask = match self.way_for(ask).await {
                Ok(ask) => ask,
                Err(error) => {
                    let _ = reply.send(Err(error));
                    return;
                }
            };
        }
        let read = ask.answer.clone();
        let answer = self.asked(ask).await;
        let retry = self.wake.as_ref().is_some_and(|wake| wake.resume);
        let opening = if std::mem::take(&mut self.open_wanted) {
            self.reopen_as(ReopenFor::Instruction, false).await
        } else if retry && let Some(ends) = self.reopen_wanted.take() {
            self.reopen_as(ReopenFor::Setting, ends).await
        } else {
            let _ = reply.send(answer);
            return;
        };
        match opening {
            Ok((chat, task)) => {
                let answer = if retry {
                    self.svc
                        .db
                        .read({
                            let chat = chat.clone();
                            move |tx| read(tx, &chat)
                        })
                        .await
                        .internal("read resumed queue")
                } else {
                    answer
                };
                let _ = reply.send(answer);
                self.svc.at(Fault::ReopenStored).await;
                self.host(chat, task).await;
            }
            Err(error) if retry => {
                let _ = reply.send(Err(error));
            }
            // It is stored: refused, the window would forget its number and send it once more.
            Err(error) => {
                self.log_failure(&error);
                let reason = match error {
                    Fail::Domain(AgentsError::SeatsFull { .. }) => PauseReason::Seats,
                    Fail::Domain(AgentsError::FolderShared { .. }) => PauseReason::Folder,
                    _ => PauseReason::Ended,
                };
                let held = self.hold_back_for(read, reason).await;
                let _ = reply.send(held.map_or(answer, Ok));
            }
        }
    }

    /// What was stored for a tool that could not be opened waits with the reservations. Answers
    /// `read` as it is then, unless that cannot be stored.
    pub(super) async fn hold_back<T: Send + 'static>(
        &mut self,
        read: Arc<Answered<T>>,
    ) -> Option<T> {
        self.hold_back_for(read, PauseReason::Ended).await
    }

    async fn hold_back_for<T: Send + 'static>(
        &mut self,
        read: Arc<Answered<T>>,
        reason: PauseReason,
    ) -> Option<T> {
        let (chat, _) = match self.row().await {
            Ok(row) => row,
            Err(error) => {
                self.log_failure(&error);
                return None;
            }
        };
        let stored = self
            .svc
            .chat_write(&self.id, chat.generation, move |tx, chat, _| {
                pause(tx, chat, reason).internal("pause instructions")?;
                read(tx, chat).internal("read the answer")
            })
            .await;
        match stored {
            Ok(ChatWrite::Done(answer)) => Some(answer),
            Ok(_) => None,
            Err(error) => {
                self.log_failure(&error);
                None
            }
        }
    }
}
