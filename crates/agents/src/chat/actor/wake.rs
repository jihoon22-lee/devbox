//! A claim spans the gap between a committed decision and the next generation.
//! Only the claiming attempt can give it back, even if cancellation races a retry.
use super::{Actor, Sends};
use crate::{
    AgentsError, AgentsService,
    chat::{
        apply::abandoned, fault::Fault, model::PauseReason, queue, reopen::ReopenFor,
        store::ChatRow, write::ChatWrite,
    },
    delegation::again,
    model::AgentTask,
    service::Result,
};
use devbox_protocol::{Fail, Internal};
use rusqlite::{Transaction, params};
use std::sync::Arc;
use tokio::{runtime::Handle, task::JoinHandle};

#[derive(Default)]
pub(super) struct Resume {
    pub(super) trust: Option<crate::TrustAnswer>,
    pub(super) confirmed: Option<String>,
}

pub(super) struct Wake {
    svc: Arc<AgentsService>,
    runtime: Handle,
    generation: u32,
    pub(super) resume: Option<Resume>,
    pub(super) ticket: Option<String>,
    task: String,
}

impl Wake {
    /// Called in the write that checked room, also for a queued opening.
    pub(super) fn mark(
        tx: &Transaction<'_>,
        svc: &Arc<AgentsService>,
        chat: &ChatRow,
        runtime: Handle,
    ) -> rusqlite::Result<Self> {
        let ticket = uuid::Uuid::new_v4().to_string();
        let marked = tx.execute(
            "UPDATE agents_children SET waking=?2 WHERE task=?1 AND state='bound'",
            params![chat.id, ticket],
        )?;
        if marked != 1 {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        Ok(Self {
            svc: svc.clone(),
            runtime,
            generation: chat.generation,
            resume: None,
            ticket: Some(ticket),
            task: chat.id.clone(),
        })
    }

    /// The ask checked room in this write. Only its ticket can pass the block.
    /// Continue also lifts the capacity pause when the generation commits.
    pub(super) fn retry(
        tx: &Transaction<'_>,
        svc: &Arc<AgentsService>,
        chat: &ChatRow,
        task: &AgentTask,
        sends: Sends,
        runtime: &Handle,
    ) -> Result<Option<Self>> {
        if chat.record.blocked_reopen.is_none()
            || !matches!(sends, Sends::Now | Sends::Waiting)
            || (sends == Sends::Now && chat.record.direct.is_none())
            || !queue::retry(tx, chat, task).internal("read reopening")?
        {
            return Ok(None);
        }
        let mut wake = Self::mark(tx, svc, chat, runtime.clone()).internal("claim retry")?;
        wake.resume = (sends == Sends::Waiting).then(Resume::default);
        Ok(Some(wake))
    }

    fn clear(tx: &Transaction<'_>, id: &str, ticket: &str) -> rusqlite::Result<bool> {
        Ok(tx.execute(
            "UPDATE agents_children SET waking=NULL WHERE task=?1 AND waking=?2",
            [id, ticket],
        )? == 1)
    }

    /// Starting takes over in this same write. A lost claim cannot start a tool.
    pub(super) fn finish(tx: &Transaction<'_>, id: &str, ticket: &str) -> rusqlite::Result<()> {
        if !Self::clear(tx, id, ticket)? {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        Ok(())
    }

    async fn release_once(
        svc: &AgentsService,
        id: &str,
        generation: u32,
        ticket: String,
    ) -> Result<()> {
        let result = svc
            .chat_write(id, generation, move |tx, chat, task| {
                if Self::clear(tx, &chat.id, &ticket).internal("release reopening")? {
                    abandoned(tx, chat, task, PauseReason::Ended)?;
                }
                Ok(())
            })
            .await?;
        match result {
            ChatWrite::Done(()) | ChatWrite::Over => Ok(()),
            _ => Err(Fail::Internal("release reopening".into())),
        }
    }

    fn release(&mut self) -> Option<JoinHandle<Result<()>>> {
        let ticket = self.ticket.take()?;
        let svc = self.svc.clone();
        let id = self.task.clone();
        let generation = self.generation;
        // If the actor disappears while awaiting cancellation, the tracked task
        // still observes both attempts. A stale ticket cannot touch a later retry.
        Some(self.svc.background.spawn_on(
            async move {
                let attempt = || Self::release_once(&svc, &id, generation, ticket.clone());
                if attempt().await.is_err()
                    && let Err(error) = attempt().await
                {
                    let code = match &error {
                        Fail::Domain(code) => code.to_string(),
                        Fail::Internal(_) => "internal".to_owned(),
                    };
                    tracing::error!(%code, "could not release reopening");
                    return Err(error);
                }
                Ok(())
            },
            &self.runtime,
        ))
    }

    pub(super) async fn cancel(mut self) -> Result<()> {
        if let Some(release) = self.release() {
            release.await.internal("join reopening release")??;
        }
        Ok(())
    }
}

impl Drop for Wake {
    fn drop(&mut self) {
        drop(self.release());
    }
}

impl Actor {
    /// For user reopenings the old tool and its work must still be intact here.
    async fn claim(&mut self) -> Result<Option<Wake>> {
        let (chat, task) = self.row().await?;
        if task.delegated_by.is_none() {
            return Ok(None);
        }
        let version = self.staged.as_ref().map(|request| request.version);
        let runtime = Handle::current();
        let svc = self.svc.clone();
        let claimed = self
            .svc
            .chat_write(&self.id, chat.generation, move |tx, chat, _| {
                if version.is_some_and(|seen| seen != chat.record.settings_version) {
                    return Err(AgentsError::SettingsChanged {
                        version: chat.record.settings_version,
                    }
                    .into());
                }
                again::room(tx, &chat.id)
                    .internal("check delegated task")?
                    .map_err(AgentsError::from)?;
                Wake::mark(tx, &svc, chat, runtime).internal("claim reopening")
            })
            .await?;
        match claimed {
            ChatWrite::Done(wake) => Ok(Some(wake)),
            _ => Err(AgentsError::ChatOff {}.into()),
        }
    }

    /// Send and Continue have already checked and claimed in their own writes.
    pub(super) async fn reopen_as(
        &mut self,
        why: ReopenFor,
        stop_running: bool,
    ) -> Result<(ChatRow, AgentTask)> {
        let wake = match self.wake.take() {
            Some(wake) => Some(wake),
            None if why == ReopenFor::Instruction => None,
            None => self.claim().await?,
        };
        let result = if wake.is_some() && self.svc.stop.is_cancelled() {
            Err(AgentsError::ChatOff {}.into())
        } else {
            self.open_claimed(why, stop_running, wake.as_ref()).await
        };
        if let Some(mut wake) = wake {
            if result.is_ok() {
                wake.ticket = None;
            } else {
                wake.cancel().await?;
            }
        }
        result
    }

    async fn open_claimed(
        &mut self,
        why: ReopenFor,
        stop_running: bool,
        wake: Option<&Wake>,
    ) -> Result<(ChatRow, AgentTask)> {
        let retry = wake
            .and_then(|wake| wake.resume.as_ref())
            .filter(|_| why == ReopenFor::Setting);
        let stop_running = if let Some(retry) = retry {
            self.trusted(retry.trust.clone(), false).await?;
            let (_, task) = self.row().await?;
            self.svc.may_end(&task, retry.confirmed.as_deref()).await?
        } else {
            stop_running
        };
        // Ordinary off submissions have already cleared the way before storing.
        if why != ReopenFor::Instruction || wake.is_some() {
            let cleared = self.clear_for(why, retry).await;
            let stays = matches!(cleared, Err(Fail::Domain(AgentsError::OldProcess {})));
            if !(stays && stop_running) {
                cleared?;
            }
            if stop_running {
                self.svc.end_processes(&self.id).await?;
            }
            if stays {
                self.clear_way(why).await?;
            }
            self.svc.at(Fault::ReopenCleared).await;
        }
        if wake.is_some() && self.svc.stop.is_cancelled() {
            return Err(AgentsError::ChatOff {}.into());
        }
        self.raise(Some(why), wake).await
    }
}
