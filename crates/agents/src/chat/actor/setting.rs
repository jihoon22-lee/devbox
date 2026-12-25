//! A changed setting that the tool has to be opened again for.

use super::{Actor, Ask, trust::needs_answer};
use crate::{
    chat::{
        apply::apply,
        conversation::permissions,
        fault::Fault,
        model::{ChatProcess, PauseReason},
        queue::{pause, stop},
        reopen::ReopenFor,
        settings,
        store::ChatRow,
        trust::{hold_for_trust, tell_question},
        wire::{ConfigureChat, SettingChange},
    },
    model::{AgentTask, AgentsError},
    service::{Result, now_ms},
};
use devbox_harness::model::SettingKey;
use devbox_protocol::{Fail, Internal};
use rusqlite::Transaction;

impl Actor {
    /// Whether whoever asks has to hold the conversation and have it opened again. For anyone
    /// else (`held`) such a change is not stored.
    pub(super) async fn configure(
        &mut self,
        mut request: ConfigureChat,
        held: bool,
    ) -> Result<bool> {
        let (chat, task) = self.row().await?;
        let offered = permissions(
            &Some(self.svc.chat_profile(&task, &chat.record.tool)?),
            &chat.record,
        );
        let answer = request.trust.take();
        let permission = match &request.change {
            SettingChange::Set {
                key: SettingKey::Permission,
                value,
            } => value.clone(),
            // Taking the permission back opens nothing.
            _ => chat.record.chosen.permission,
        };
        // The user may lose the seat while the old host is ending. Validate as
        // usual, but keep the change with the holder until raise can commit it.
        if held && task.delegated_by.is_some() {
            let reopens = self
                .asked(Ask::configure(request.clone(), offered, false))
                .await?;
            self.staged = reopens.then_some(request);
            return Ok(reopens);
        }
        let reopens = self.asked(Ask::configure(request, offered, held)).await?;
        if reopens && !held {
            // The question about the folder comes first, as in every other request that opens.
            self.trusted_with(permission.as_deref(), answer, false)
                .await?;
        }
        Ok(reopens)
    }

    /// The change waited for the end of a turn. Where nobody has answered for the folder the user
    /// is asked first, and so with anything the tool left running: it was named to nobody. `ends`:
    /// it was, and the user has confirmed its end right now. That is looked at last, because the
    /// tool can begin something while the folder is read.
    pub(super) async fn open_for_setting(&mut self, ends: bool) {
        let mut pending = Vec::new();
        // Continue may just have answered for this change. Check its digest again before
        // ending the old host. A successful check keeps it only for the last look.
        let answer = self.once.take();
        let raised = match self.trusted(answer, false).await {
            Ok(_) => match self.row().await {
                Ok((chat, task)) => {
                    pending = chat.record.pending;
                    if !ends && !self.svc.still_running(&task).await.none() {
                        return self.put_off().await;
                    }
                    self.reopen_as(ReopenFor::Setting, ends).await
                }
                Err(error) => Err(error),
            },
            Err(error) if needs_answer(&error) => return self.ask_first().await,
            Err(error) => Err(error),
        };
        match raised {
            Ok((chat, task)) => {
                self.svc.at(Fault::ReopenStored).await;
                self.host(chat, task).await;
            }
            Err(Fail::Domain(
                error @ (AgentsError::SeatsFull { .. } | AgentsError::FolderShared { .. }),
            )) => {
                // The old host may have ended while another child took this seat.
                // Its end clears pending settings, but this one is still waiting.
                self.wait_for_the_user(move |tx, chat, task| {
                    chat.record.pending = pending;
                    let reason = if matches!(error, AgentsError::SeatsFull { .. }) {
                        PauseReason::Seats
                    } else {
                        PauseReason::Folder
                    };
                    pause(tx, chat, reason).internal("pause instructions")?;
                    stop(&mut chat.record, reason);
                    apply(tx, chat, task, Vec::new())
                })
                .await;
            }
            Err(error) => {
                self.log_failure(&error);
                self.put_off().await;
            }
        }
    }

    /// The change waits for the user, or it would be tried again with every write. With the tool
    /// gone meanwhile the reservations stop as after any end of it.
    pub(super) async fn put_off(&mut self) {
        self.wait_for_the_user(|tx, chat, task| {
            let at_ms = now_ms();
            settings::put_off(&mut chat.record, at_ms);
            if chat.record.process == ChatProcess::Off {
                pause(tx, chat, PauseReason::Ended).internal("pause instructions")?;
            }
            let folder = std::mem::take(&mut chat.record.folder_changed);
            // What waited behind the change does not go on.
            apply(tx, chat, task, Vec::new())?;
            if folder {
                stop(&mut chat.record, PauseReason::Trust);
                tell_question(chat, task, at_ms);
            }
            Ok(())
        })
        .await;
    }

    /// The change waits for the user's answer about the folder.
    async fn ask_first(&mut self) {
        self.wait_for_the_user(|tx, chat, task| hold_for_trust(tx, chat, task, now_ms()))
            .await;
    }

    async fn wait_for_the_user(
        &mut self,
        stores: impl FnOnce(&Transaction<'_>, &mut ChatRow, &mut AgentTask) -> Result<()>
        + Send
        + 'static,
    ) {
        // The next daemon goes on with it.
        if self.svc.stop.is_cancelled() {
            return;
        }
        let Ok((chat, _)) = self.row().await else {
            return;
        };
        let stored = self.svc.chat_write(&self.id, chat.generation, stores).await;
        if let Err(error) = stored {
            self.log_failure(&error);
        }
    }
}
