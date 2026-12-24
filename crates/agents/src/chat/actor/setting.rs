//! A changed setting that the tool has to be opened again for.

use super::{Actor, Ask};
use crate::{
    chat::{
        apply::apply,
        conversation::permissions,
        fault::Fault,
        model::{ChatProcess, PauseReason},
        queue::pause,
        reopen::ReopenFor,
        settings,
        wire::ConfigureChat,
    },
    service::{Result, now_ms},
};
use devbox_protocol::Internal;

impl Actor {
    /// Whether whoever asks has to hold the conversation and have it opened again. For anyone
    /// else (`held`) such a change is not stored.
    pub(super) async fn configure(&mut self, request: ConfigureChat, held: bool) -> Result<bool> {
        let (chat, task) = self.row().await?;
        let offered = permissions(&self.svc.chat_profile(&task).ok(), &chat.record);
        self.asked(Ask::configure(request, offered, held)).await
    }

    /// The change waited for the end of a turn. What the tool started meanwhile was named to
    /// nobody, so with anything left the user is asked first.
    pub(super) async fn open_for_setting(&mut self) {
        let raised = match self.svc.get(&self.id).await {
            Ok(task) if !self.svc.still_running(&task).await.none() => {
                return self.put_off().await;
            }
            Ok(_) => self.reopen_as(ReopenFor::Setting, false).await,
            Err(error) => Err(error),
        };
        match raised {
            Ok((chat, task)) => {
                self.svc.reached(Fault::ReopenStored);
                self.host(chat, task).await;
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
        // The next daemon goes on with it.
        if self.svc.stop.is_cancelled() {
            return;
        }
        let Ok((chat, _)) = self.row().await else {
            return;
        };
        let stored = self
            .svc
            .chat_write(&self.id, chat.generation, |tx, chat, task| {
                settings::put_off(&mut chat.record, now_ms());
                if chat.record.process == ChatProcess::Off {
                    pause(tx, chat, PauseReason::Ended).internal("pause instructions")?;
                }
                // What waited behind the change does not go on.
                apply(tx, chat, task, Vec::new())
            })
            .await;
        if let Err(error) = stored {
            self.log_failure(&error);
        }
    }
}
