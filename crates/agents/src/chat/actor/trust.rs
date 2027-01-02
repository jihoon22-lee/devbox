//! The question about the folder's settings files, where a conversation would open its tool again.
//! What is asked and which answer counts is in `chat/trust.rs`.

use super::{Actor, Ask, Sends, folder};
use crate::{
    chat::{
        model::{PauseReason, UsedTrust},
        queue::pause,
        reopen::ReopenFor,
        settings,
        trust::{end_question, stop_for_trust},
        wire::TrustAnswer,
    },
    model::{AgentTask, AgentsError},
    service::{Result, now_ms},
};
use devbox_protocol::Fail;
use std::path::Path;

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

/// Whether [`Actor::trusted`] was refused with something that only the user can answer.
pub(super) fn needs_answer(error: &Fail<AgentsError>) -> bool {
    matches!(
        error,
        Fail::Domain(AgentsError::FolderTrust { .. } | AgentsError::SettingUnknown { .. })
    )
}

impl<T> Ask<T> {
    /// Whether the user confirmed the end of what runs. With an ask that sends nothing nobody
    /// compared the yes to it ([`Actor::way_for`]), so it is none.
    pub(super) fn ends_what_runs(&self) -> bool {
        self.sends != Sends::Nothing && self.ends.is_some()
    }
}

impl Actor {
    /// How the tool may be opened with the settings files of its folder as they are. Refused
    /// unless this `answer` or the stored one allows it.
    pub(super) async fn trusted(
        &mut self,
        answer: Option<TrustAnswer>,
        ask_again: bool,
    ) -> Result<UsedTrust> {
        let chosen = self.row().await?.0.record.chosen.permission;
        self.trusted_with(chosen.as_deref(), answer, ask_again)
            .await
    }

    /// The same where the tool would be opened with `permission`.
    pub(super) async fn trusted_with(
        &mut self,
        permission: Option<&str>,
        answer: Option<TrustAnswer>,
        ask_again: bool,
    ) -> Result<UsedTrust> {
        let (chat, task) = self.row().await?;
        let ask_again = ask_again || chat.record.child_trust;
        let work = work_folder(&task).await?;
        let trust = self
            .svc
            .task_trust(
                (&task, &chat.record.tool),
                Path::new(&work),
                permission,
                answer,
                ask_again,
                false,
            )
            .await?;
        let (used, once) = trust.used()?;
        self.once = once;
        Ok(used)
    }

    /// Clears the way for the tool `ask` would open. What stands in it is told before anything is
    /// stored.
    pub(super) async fn way_for<T>(&mut self, mut ask: Ask<T>) -> Result<Ask<T>> {
        let yes = ask.ends.take();
        let (record, child) = {
            let (chat, task) = self.row().await?;
            if chat.generation != ask.generation {
                // Its own check refuses it, or answers what the same request stored before.
                // Nobody is asked and nothing is opened for a window that saw another tool.
                ask.sends = Sends::Nothing;
                return Ok(ask);
            }
            (chat.record, task.delegated_by.is_some())
        };
        let opens = self.off().await && self.opens(ask.sends).await;
        if opens {
            record.check_reopen()?;
        }
        if ask.sends == Sends::Settled {
            if opens {
                return Ok(self.by_itself(ask, child).await);
            }
            ask.sends = Sends::Nothing;
            return Ok(ask);
        }
        // A plain resume of this live generation can reuse the one-time
        // answer. An actual opening always asks for its own decision.
        if !opens
            && !record.child_trust
            && record.paused == Some(PauseReason::User)
            && ask.trust.is_none()
            && record.generation_trust.is_some()
            && Self::looks_first(ask.sends, &record)
            && !settings::asks_trust(&record)
            && let Some(open) = &record.open
            && self.finds_the_same(open).await
        {
            return Ok(ask);
        }
        let stopped = record.child_trust
            || record.paused == Some(PauseReason::Trust)
            || settings::asks_trust(&record)
            || folder::keeps(&record)
            || Self::looks_first(ask.sends, &record);
        let mut changed = false;
        if opens || stopped {
            // A delegated content check can reject files whose names still
            // match an older answer. The child must ask the user again.
            let ask_again = child && record.paused == Some(PauseReason::Trust);
            let used = match self.trusted(ask.trust.take(), ask_again).await {
                Ok(used) => used,
                Err(error) => {
                    if needs_answer(&error)
                        && let Some(guard) = ask.delegated.take()
                    {
                        self.svc
                            .chat_write(&self.id, ask.generation, move |tx, chat, task| {
                                let changed = Err(crate::delegation::seats::No::ChildSettings);
                                let _ = guard.check(tx, chat, task, changed);
                                Ok(())
                            })
                            .await?;
                    }
                    return Err(error);
                }
            };
            changed = folder::changed(&record, &used);
            if changed {
                let task = self.svc.get(&self.id).await?;
                let ends = self.svc.may_end(&task, yes.as_deref()).await?;
                // It names what runs now.
                ask.ends = yes.filter(|_| ends);
            }
        }
        // A child clears the way only after its opening is admitted.
        if opens && !child {
            self.clear_way(ReopenFor::Instruction).await?;
        }
        if stopped && child && ask.sends == Sends::Waiting {
            // Continue must see the state after consent. A refusal commits no
            // part of that transition, including the question's alert.
            let act = ask.act;
            ask.act = Box::new(move |tx, chat, task, linked| {
                let before = chat.record.clone();
                chat.record.child_trust = false;
                settings::trusted(&mut chat.record);
                chat.record.folder_changed = changed;
                let result = act(tx, chat, task, linked);
                if result.is_err() {
                    chat.record = before;
                } else {
                    end_question(task);
                }
                result
            });
        } else if stopped {
            // It has its answer now. A stop for another reason is not lifted by that.
            ask = ask.and(move |_, chat, task| {
                chat.record.lift_trust();
                chat.record.child_trust = false;
                settings::trusted(&mut chat.record);
                chat.record.folder_changed = changed;
                end_question(task);
                Ok(())
            });
        }
        Ok(ask)
    }

    /// The daemon opens the tool by itself, so there is nobody to ask. The user's decision that
    /// led here is stored whatever becomes of the tool.
    async fn by_itself<T>(&mut self, mut ask: Ask<T>, child: bool) -> Ask<T> {
        let way = match self.trusted(ask.trust.take(), false).await {
            Ok(_) if child => Ok(()),
            Ok(_) => self.clear_way(ReopenFor::Instruction).await,
            Err(error) => Err(error),
        };
        let Err(error) = way else {
            return ask;
        };
        ask.sends = Sends::Nothing;
        let asks = needs_answer(&error);
        ask.and(move |tx, chat, task| {
            if asks {
                stop_for_trust(chat, task, now_ms());
                Ok(())
            } else {
                pause(tx, chat, PauseReason::Ended)
            }
        })
    }
}
