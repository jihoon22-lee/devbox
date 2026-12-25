//! A claim spans the gap between a committed decision and the next generation.
//! Only the claiming attempt can give it back, even if cancellation races a retry.
use super::Actor;
use crate::{
    AgentsError, AgentsService,
    chat::{fault::Fault, reopen::ReopenFor, store::ChatRow, write::ChatWrite},
    delegation::again,
    model::AgentTask,
    service::Result,
};
use devbox_core::Db;
use devbox_protocol::{Fail, Internal};
use rusqlite::{Transaction, params};
use tokio::runtime::Handle;

pub(super) struct Wake {
    db: Db,
    runtime: Handle,
    background: tokio_util::task::TaskTracker,
    ticket: Option<String>,
    task: String,
}

impl Wake {
    /// Called in the write that checked room, also for a queued opening.
    pub(super) fn mark(
        tx: &Transaction<'_>,
        svc: &AgentsService,
        task: &str,
        runtime: Handle,
    ) -> rusqlite::Result<Self> {
        let ticket = uuid::Uuid::new_v4().to_string();
        let marked = tx.execute(
            "UPDATE agents_children SET waking=?2 WHERE task=?1 AND state='bound'",
            params![task, ticket],
        )?;
        if marked != 1 {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        Ok(Self {
            db: svc.db.clone(),
            runtime,
            background: svc.background.clone(),
            ticket: Some(ticket),
            task: task.into(),
        })
    }

    pub(super) fn ticket(&self) -> Option<String> {
        self.ticket.clone()
    }

    /// Starting takes over in this same write. A lost claim cannot start a tool.
    pub(super) fn finish(tx: &Transaction<'_>, id: &str, ticket: &str) -> rusqlite::Result<()> {
        if tx.execute(
            "UPDATE agents_children SET waking=NULL WHERE task=?1 AND waking=?2",
            [id, ticket],
        )? != 1
        {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        Ok(())
    }

    async fn release(db: Db, id: String, ticket: String) -> Result<()> {
        db.write(move |tx| {
            tx.execute(
                "UPDATE agents_children SET waking=NULL WHERE task=?1 AND waking=?2",
                [id, ticket],
            )
        })
        .await
        .internal("release reopening")?;
        Ok(())
    }

    pub(super) async fn cancel(mut self) -> Result<()> {
        if let Some(ticket) = self.ticket() {
            Self::release(self.db.clone(), self.task.clone(), ticket).await?;
            self.ticket = None;
        }
        Ok(())
    }
}

impl Drop for Wake {
    fn drop(&mut self) {
        // The actor or even the receiver of a committed write can be dropped.
        if let Some(ticket) = self.ticket.take() {
            self.background.spawn_on(
                Self::release(self.db.clone(), self.task.clone(), ticket),
                &self.runtime,
            );
        }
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
                Wake::mark(tx, &svc, &chat.id, runtime).internal("claim reopening")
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
        // Ordinary off submissions have already cleared the way before storing.
        if why != ReopenFor::Instruction || wake.is_some() {
            let cleared = self.clear_way(why).await;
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
        self.raise(Some(why), wake.and_then(Wake::ticket)).await
    }
}
