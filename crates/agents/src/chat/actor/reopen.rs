//! The steps of opening a generation: the first one of a conversation and every later one. Why it
//! is opened again is in `chat/reopen.rs`.

use super::{
    Actor, Ask, END, Watch,
    attach::runs,
    end_host::{Ended, gone},
};
use crate::{
    chat::{
        apply::{Change, apply},
        fault::Fault,
        launch::raise_generation,
        model::*,
        queue::pause,
        reopen::{ReopenFor, Standing, may_open},
        restore::Scopes,
        store::{self as chats, ChatRow, ReadChat},
        write::ChatWrite,
    },
    model::{AgentTask, AgentsError},
    service::{Result, now_ms},
    state::AgentState,
};
use devbox_protocol::{Fail, Internal};
use std::collections::BTreeSet;
use tokio::sync::oneshot;

async fn work_folder(task: &AgentTask) -> Result<String> {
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

impl Actor {
    /// (1): a new generation with its folder and its new id, stored before anything starts. A
    /// reopening first closes what the generation before left open.
    async fn raise(&mut self, why: Option<ReopenFor>) -> Result<(ChatRow, AgentTask)> {
        let (chat, task) = self.row().await?;
        let folder = work_folder(&task).await?;
        let fresh = uuid::Uuid::new_v4().hyphenated().to_string();
        let raised = self
            .svc
            .chat_write(&self.id, chat.generation, move |tx, chat, task| {
                if why.is_some() {
                    let over = Change::Over {
                        at_ms: now_ms(),
                        asked: true,
                    };
                    apply(tx, chat, task, vec![over])?;
                }
                raise_generation(chat, folder, fresh);
                // What the user opens again sends nothing by itself.
                if why == Some(ReopenFor::User) {
                    pause(tx, chat, PauseReason::Ended).internal("pause instructions")?;
                }
                // The task is preparing again.
                if why.is_some() {
                    apply(tx, chat, task, Vec::new())?;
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
    async fn host(&mut self, chat: ChatRow, task: AgentTask) {
        match self.svc.launch(&chat, &task).await {
            // A stopping daemon leaves the host for the next one.
            Ok(_) if self.svc.stop.is_cancelled() => {}
            Ok(target) => self.connect(target).await,
            Err(error) => self.start_failed(chat.generation, error).await,
        }
    }

    /// Answers once the generation is stored; what fails later shows as the task's state.
    pub(super) async fn start(&mut self, reply: oneshot::Sender<Result<()>>) {
        // A host that is still looked for would be a second one.
        if self.link.is_some() || self.watch.is_some() {
            let _ = reply.send(Ok(()));
            return;
        }
        let (chat, task) = match self.raise(None).await {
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

    /// `agents.reopen`.
    pub(super) async fn reopen(
        &mut self,
        request: ReopenChat,
        reply: oneshot::Sender<Result<AgentTask>>,
    ) {
        match self.reopen_for_user(request).await {
            Ok((chat, task)) => {
                let _ = reply.send(self.svc.get(&self.id).await);
                self.svc.reached(Fault::ReopenStored);
                self.host(chat, task).await;
            }
            Err(error) => {
                let _ = reply.send(Err(error));
            }
        }
    }

    /// Every refusal comes before the new generation.
    async fn reopen_for_user(&mut self, request: ReopenChat) -> Result<(ChatRow, AgentTask)> {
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
        if request.generation != chat.generation {
            let generation = chat.generation;
            return Err(AgentsError::ChatChanged { generation }.into());
        }
        let standing = self.standing(&chat, &task).await?;
        may_open(ReopenFor::User, &standing, now_ms())?;
        self.clear_way().await?;
        self.raise(Some(ReopenFor::User)).await
    }

    async fn standing(&mut self, chat: &ChatRow, task: &AgentTask) -> Result<Standing> {
        let id = self.id.clone();
        let (rows, requests) = self
            .svc
            .db
            .read(move |tx| Ok((chats::unfinished(tx, &id)?, chats::open_requests(tx, &id)?)))
            .await
            .internal("read instructions")?;
        let record = &chat.record;
        Ok(Standing {
            generation: chat.generation,
            process: record.process,
            failed: task.state == AgentState::Failed,
            turn: record.turn.is_some(),
            requests: !requests.is_empty(),
            awaiting_turn: record.awaiting_turn.is_some(),
            sending_since: rows
                .iter()
                .filter(|row| row.state == InstructionState::Sending)
                .map(|row| row.stored.as_ref().map_or(0, |stored| stored.at_ms))
                .min(),
            unknown: rows
                .iter()
                .any(|row| row.state == InstructionState::Unknown),
            stopping: record.stopping,
        })
    }

    /// The work folder is there, and the tool and the host of before are not. What else an
    /// earlier generation left running is the user's and is not looked at.
    async fn clear_way(&mut self) -> Result<()> {
        let (_, task) = self.row().await?;
        work_folder(&task).await?;
        // A connection that is only lost is taken up first, so that what its host still holds
        // is stored.
        if self.link.is_none() && matches!(self.watch, Some(Watch::Again(_))) {
            self.attach(&Scopes::NotAsked).await;
        }
        if let Err(error) = self.end_tool().await {
            self.log_failure(&error);
            return Err(AgentsError::OldProcess {}.into());
        }
        let watched = match self.watch.take() {
            Some(Watch::Gone {
                generation, scope, ..
            }) => Some((generation, scope)),
            _ => None,
        };
        let stored = self.row().await?.0.generation;
        // A start that was not taken back may have no socket yet.
        if let Some((of, true)) = watched
            && (self.svc.withdraw_start(&self.id, of).await.is_err() || self.scope(of).await)
        {
            self.watch_start(of);
            return Err(AgentsError::OldProcess {}.into());
        }
        let mut generations: BTreeSet<u32> = self.svc.sockets_of(&self.id).into_iter().collect();
        generations.insert(stored);
        generations.extend(watched.map(|(of, _)| of));
        let mut newer = None;
        for of in generations {
            let ended = self.end_host(of, None).await;
            if matches!(ended, Ended::Unspeakable | Ended::NotYet) {
                // Its scope is all there is to reach a host that cannot be spoken to.
                if self.svc.stop_scope(&self.id, of).await.is_err() {
                    tracing::warn!(agent = %self.id, generation = of, "a scope was not stopped");
                }
                if !gone(&self.target(of).socket, END).await {
                    self.unspeakable(stored).await;
                    self.watch_gone(of);
                    return Err(AgentsError::OldProcess {}.into());
                }
            }
            let was_there = ended != Ended::Nobody || watched.is_some_and(|(seen, _)| seen == of);
            if of > stored && was_there {
                newer = Some(of);
            }
        }
        if let Some(newer) = newer {
            self.stale(stored, newer).await;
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

    /// Whether the tool is off and an instruction would have it opened again.
    async fn off(&mut self) -> bool {
        let Ok((ReadChat::Found(chat), task)) = self.stored_chat().await else {
            return false;
        };
        chat.generation > 0
            && chat.record.process == ChatProcess::Off
            && task.state != AgentState::Failed
    }

    /// An ask that may make an instruction go out. With the tool off it is opened again for it,
    /// and what stands in the way is told before anything is stored.
    pub(super) async fn ask_to_send<T: Send + 'static>(
        &mut self,
        ask: Ask<T>,
        reply: oneshot::Sender<Result<T>>,
    ) {
        if ask.sends
            && self.off().await
            && let Err(error) = self.clear_way().await
        {
            let _ = reply.send(Err(error));
            return;
        }
        let answer = self.asked(ask).await;
        if !std::mem::take(&mut self.open_wanted) {
            let _ = reply.send(answer);
            return;
        }
        match self.raise(Some(ReopenFor::Instruction)).await {
            Ok((chat, task)) => {
                let _ = reply.send(answer);
                self.svc.reached(Fault::ReopenStored);
                self.host(chat, task).await;
            }
            Err(error) => {
                self.hold_back().await;
                let _ = reply.send(Err(error));
            }
        }
    }

    /// What was stored for a tool that could not be opened waits with the reservations.
    async fn hold_back(&mut self) {
        let Ok((chat, _)) = self.row().await else {
            return;
        };
        let stored: std::result::Result<_, Fail<AgentsError>> = self
            .svc
            .chat_write(&self.id, chat.generation, |tx, chat, _| {
                pause(tx, chat, PauseReason::Ended).internal("pause instructions")
            })
            .await;
        if let Err(error) = stored {
            self.log_failure(&error);
        }
    }
}
