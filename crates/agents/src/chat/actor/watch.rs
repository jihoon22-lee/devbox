//! What a conversation without a connection waits for, and what it does once that came.

use super::{Actor, After, Watch, attach::AGAIN, end_host::gone};
use crate::{
    chat::{
        alone::LOOK,
        apply::{Change, apply},
        launch::LaunchError,
        model::*,
        restore::Scopes,
        store::{ChatRow, ReadChat},
        write::ChatWrite,
    },
    model::AgentTask,
    reserve::named_tool,
    service::{Result, now_ms},
};
use devbox_harness::{client::Received, wire::Entry};
use devbox_protocol::{Fail, Internal};
use rusqlite::Transaction;
use tokio::time::{Duration, Instant};

/// [`apply`] for the end of a process that nobody saw end.
fn apply_loss(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    task: &mut AgentTask,
    changes: Vec<Change>,
    alert: bool,
) -> Result<()> {
    let seq = |task: &AgentTask| task.attention.as_ref().map(|told| told.seq);
    let before = seq(task);
    apply(tx, chat, task, changes)?;
    if !alert && seq(task) != before {
        task.attention = None;
    }
    Ok(())
}

impl Actor {
    /// Whether the tool may be started now, which takes the turn, also from another conversation
    /// if it is to be started `anyway`.
    pub(super) fn has_turn(&mut self, tool: &str, anyway: bool) -> bool {
        let alone = named_tool(tool).is_some_and(|tool| tool.opens_alone());
        let firsts = &self.svc.chats.firsts;
        // What the others let go of when the daemon stops is not free: their tools go on opening.
        let free = !self.svc.stop.is_cancelled() || firsts.over(tool);
        if alone && self.turn.is_none() && free {
            self.turn = firsts.turn(tool, self.svc.turn_limit(), anyway);
        }
        !alone || self.turn.is_some()
    }

    /// The generation is stored and its tool is started later, but no later than `until`.
    pub(super) fn watch_turn(&mut self, tool: String, until: Instant) {
        let at = Instant::now() + LOOK;
        self.watch = Some(Watch::Turn { at, until, tool });
    }

    /// The others may start the tool once it has opened here or said that it cannot. Without
    /// either it is the next one's turn, and so it is once the time for this one is over.
    pub(super) fn pass_turn(&mut self) {
        match (&self.link, &self.watch) {
            (Some(link), _) => {
                let said = link.reached.started && link.open_until.is_none() && !link.over;
                if let Some(turn) = self.turn.take_if(|_| said) {
                    turn.over();
                }
            }
            (None, Some(Watch::Again(_))) => {}
            (None, _) => self.turn = None,
        }
    }

    /// Starts the tool if it is its turn or it has waited until then, unless the conversation is
    /// being ended.
    async fn look_for_turn(&mut self, tool: String, until: Instant) {
        if self.inbox.held() || !self.has_turn(&tool, Instant::now() >= until) {
            return self.watch_turn(tool, until);
        }
        match self.row().await {
            Ok((chat, task)) if chat.record.process == ChatProcess::Starting => {
                self.host(chat, task).await;
            }
            Ok(_) => {}
            Err(error) => {
                self.log_failure(&error);
                self.watch_turn(tool, until);
            }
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

    pub(super) fn watch_gone_then(&mut self, generation: u32, then: After) {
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

    pub(super) async fn start_failed(&mut self, generation: u32, error: LaunchError) {
        if matches!(error, LaunchError::NoAnswer)
            && let Err(stuck) = self.svc.withdraw_start(&self.id, generation).await
        {
            self.log_failure(&stuck);
            return self.not_taken_back(generation, error.failure()).await;
        }
        self.svc.clean_asker(&self.id, generation).await;
        // A changed file can stop an automatic opening before the adapter
        // ever asks for the queued instruction.
        let refused = if matches!(error, LaunchError::Refused { .. }) {
            self.svc.inspect_queued(self.id.clone()).await.err()
        } else {
            None
        };
        let failure = error.failure();
        let at_ms = now_ms();
        let changes = vec![
            Change::Failed { at_ms, failure },
            Change::Over { at_ms, asked: true },
        ];
        let stored = self
            .svc
            .chat_write(&self.id, generation, move |tx, chat, task| {
                if let Some(no) = refused
                    && let Some(id) = &chat.record.direct
                    && let Some((owner, row)) = crate::chat::store::instruction(tx, id)
                        .internal("read refused instruction")?
                    && owner == chat.id
                    && row.stored.as_ref().is_some_and(|s| s.by_parent)
                {
                    crate::delegation::send::not_sent(tx, chat, task, row, no)
                        .internal("refuse delegated opening")?;
                }
                apply(tx, chat, task, changes)
            })
            .await;
        if let Err(error) = stored {
            self.log_failure(&error);
            self.again();
        }
    }

    /// `alert`: what was lost is told as an alert too, not only in the conversation.
    pub(super) async fn over(&mut self, generation: u32, asked: bool, alert: bool) {
        self.svc.clean_asker(&self.id, generation).await;
        let over = Change::Over {
            at_ms: now_ms(),
            asked,
        };
        let stored = self
            .svc
            .chat_write(&self.id, generation, move |tx, chat, task| {
                apply_loss(tx, chat, task, vec![over], alert)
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
    pub(super) async fn stale(&mut self, generation: u32, used: u32, alert: bool) -> Result<()> {
        self.svc.clean_asker(&self.id, used).await;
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
                apply_loss(tx, chat, task, changes, alert)?;
                if task.delegated_by.is_some() && chat.record.failure.is_some() {
                    chat.record.child_loss_generation.get_or_insert(generation);
                }
                chat.generation = used;
                Ok(())
            })
            .await?;
        match stored {
            ChatWrite::Panicked => Err(Fail::Internal("a lost output was not stored".into())),
            // Nothing can be told in one that cannot be read, now or later.
            _ => Ok(()),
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
            Some(Watch::Turn { tool, until, .. }) => self.look_for_turn(tool, until).await,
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
                let lost = match stored {
                    ReadChat::Found(chat) if chat.generation < generation => {
                        let lost = self.stale(chat.generation, generation, true).await;
                        // The stored generation may have a host of its own.
                        if lost.is_ok() {
                            self.arrive(None).await;
                        }
                        lost
                    }
                    ReadChat::Found(chat) if chat.generation > generation => {
                        self.svc.remove_asker(&self.id, generation);
                        self.attach(&Scopes::NotAsked).await;
                        Ok(())
                    }
                    _ => self.settle(generation, then, true).await,
                };
                // What was lost is said before anything else: waited on until it is stored.
                if let Err(error) = lost {
                    self.log_failure(&error);
                    self.watch = Some(Watch::Gone {
                        at: Instant::now() + AGAIN,
                        socket,
                        generation,
                        scope,
                        then,
                    });
                }
            }
            None => {}
        }
    }

    /// Whether the scope of `generation` runs, or nobody can tell.
    pub(super) async fn scope(&mut self, generation: u32) -> bool {
        self.svc.use_scope && self.svc.scopes(&self.id).await.may_run(generation)
    }

    /// What `then` says, once the host of the stored generation is gone.
    pub(super) async fn settle(&mut self, generation: u32, then: After, alert: bool) -> Result<()> {
        match then {
            After::End => self.sudden_end(generation, alert).await,
            After::Stale => return self.stale(generation, generation, alert).await,
            After::Quiet => self.over(generation, true, alert).await,
        }
        Ok(())
    }

    /// Takes the first step, if the store did not answer it before.
    pub(super) async fn arrived(&mut self) -> Result<()> {
        if matches!(self.watch, Some(Watch::Arrive(..)))
            && let Some(Watch::Arrive(_, found)) = self.watch.take()
        {
            self.begin(found).await?;
        }
        if matches!(self.watch, Some(Watch::Arrive(..))) {
            return Err(Fail::Internal("a conversation was not read".into()));
        }
        Ok(())
    }
}
