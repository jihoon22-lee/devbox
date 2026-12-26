//! The actor records a call, then a worker runs it without holding up that actor.
use super::{
    RefusedStart, RefusedWhy,
    calls::{self, Claim, Reply},
    result,
    seats::{self, Caller, No},
    start::framed,
    stop,
    store::delegation,
    text::{self, Args},
};
use crate::{
    AgentsService,
    chat::{ChatWrite, fault::Fault, store::ChatRow},
    service::now_ms,
};
use devbox_harness::delegate::Asked;
use devbox_protocol::Internal;
use rusqlite::Transaction;
use std::{sync::Arc, time::Duration};

const ATTEMPTS: usize = 3;

pub(super) fn failed() -> No {
    No::Failed(text::NOT_STARTED.into())
}

fn ok(text: String) -> Reply {
    Reply {
        text,
        error: false,
        gave: None,
        status: None,
    }
}

impl AgentsService {
    #[cfg(test)]
    pub(crate) async fn run_call(self: Arc<Self>, from: Caller) {
        self.run_connected(from, || true).await;
    }

    pub(crate) async fn run_connected(
        self: Arc<Self>,
        mut from: Caller,
        connected: impl Fn() -> bool + Clone + Send + 'static,
    ) {
        let Some(asked) = self.take_call(&mut from, connected).await else {
            return;
        };
        let mut args = Args::default();
        let result = match text::parse(&asked.name, &asked.arguments) {
            Ok(parsed) => {
                args = parsed;
                self.perform(&from, &asked.name, &mut args).await
            }
            Err(reason) => Err(No::Failed(reason)),
        };
        // The effect happens once. Only the conditional write is retried.
        let saved = self
            .write_call(&from, move |tx, chat, caller| {
                finish(tx, chat, caller, &asked, &args, result.clone())
            })
            .await;
        match saved {
            Ok(true) => self.chats.tell(&from.parent, vec![from.call]),
            Ok(false) | Err(No::NoTurn) => {}
            Err(_) => self.defer_call(&from, true).await,
        }
    }

    // The closure may only make a conditional database change. Queue messages
    // after it succeeds, so a rollback can never issue a second command.
    async fn write_call<T: Send + 'static>(
        &self,
        from: &Caller,
        write: impl Fn(&Transaction<'_>, &mut ChatRow, &Caller) -> rusqlite::Result<T>
        + Send
        + Sync
        + 'static,
    ) -> Result<T, No> {
        let write = Arc::new(write);
        for attempt in 0..ATTEMPTS {
            if attempt > 0 {
                self.at(Fault::CallRetry).await;
            }
            let caller = from.clone();
            let write = write.clone();
            let saved = self
                .chat_write(&from.parent, from.generation, move |tx, chat, _| {
                    write(tx, chat, &caller).internal("store delegation call")
                })
                .await;
            match saved {
                Ok(ChatWrite::Done(value)) => return Ok(value),
                Ok(ChatWrite::Over) => return Err(No::NoTurn),
                _ => continue,
            }
        }
        Err(failed())
    }

    async fn defer_call(&self, from: &Caller, claimed: bool) {
        // Keep the original worker. A duplicate cannot acquire a claimed call,
        // and retrying the effect itself would risk starting a second child.
        tracing::warn!(call = %from.call, "delegation call left for recovery");
        let mut delay = Duration::from_millis(100);
        while !self.stop.is_cancelled() {
            let caller = from.clone();
            if self
                .db
                .write(move |tx| calls::defer(tx, &caller, claimed))
                .await
                .is_ok()
            {
                self.chats.call_signal(&from.parent).notify_waiters();
                return;
            }
            tokio::select! {
                _ = self.stop.cancelled() => return,
                _ = async {
                    self.at(Fault::DeferRetry).await;
                    tokio::time::sleep(delay).await;
                } => {}
            }
            delay = (delay * 2).min(Duration::from_secs(5));
        }
    }

    async fn take_call(
        &self,
        from: &mut Caller,
        connected: impl Fn() -> bool + Clone + Send + 'static,
    ) -> Option<Asked> {
        let signal = self.chats.call_signal(&from.parent);
        let mut failures = 0;
        loop {
            let notified = signal.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let mut read = from.clone();
            let live = connected.clone();
            let Ok(((claim, turn), _)) = self
                .db
                .write(move |tx| {
                    // A partial replay can wake a waiter from an older connection.
                    // Retire it here in the writer, leaving the row for catch-up.
                    let claim = if live() {
                        calls::claim(tx, &mut read)?
                    } else {
                        Claim::Done
                    };
                    Ok((claim, read.turn))
                })
                .await
            else {
                failures += 1;
                if failures == ATTEMPTS {
                    match self
                        .write_call(from, |tx, _, caller| calls::fail_unclaimed(tx, caller))
                        .await
                    {
                        Ok(true) => self.chats.tell(&from.parent, vec![from.call.clone()]),
                        Ok(false) | Err(No::NoTurn) => {}
                        Err(_) => self.defer_call(from, false).await,
                    }
                    return None;
                }
                self.at(Fault::CallRetry).await;
                continue;
            };
            failures = 0;
            match claim {
                Claim::Expired => {
                    self.chats.tell(&from.parent, vec![from.call.clone()]);
                    return None;
                }
                Claim::WaitTurn(left) => {
                    tokio::select! {_=tokio::time::sleep(left)=>{},_=notified=>{},_=self.stop.cancelled()=>return None}
                }
                Claim::Done => return None,
                Claim::Ready(asked) => {
                    from.turn = turn;
                    return Some(asked);
                }
                Claim::Wait => {
                    #[cfg(test)]
                    self.at(Fault::CallWaiting).await;
                    tokio::select! {_=notified=>{},_=self.stop.cancelled()=>return None}
                }
            }
        }
    }

    async fn perform(
        self: &Arc<Self>,
        from: &Caller,
        name: &str,
        args: &mut Args,
    ) -> Result<Reply, No> {
        if name == "list_targets" {
            let list = text::list(self, from.parent.clone())
                .await
                .ok_or_else(failed)?;
            return Ok(ok(list));
        }
        let number = || text::number(&args.child).ok_or(No::UnknownChild);
        if name == "child_status" {
            return result::status(self, from, number()?).await;
        }
        let caller = from.clone();
        self.db
            .read(move |tx| seats::may(tx, &caller))
            .await
            .map_err(|_| failed())??;
        let reply = match name {
            "start_child" => {
                let started = self
                    .start_child(from, &args.target, &args.instruction)
                    .await
                    .map_err(|_| failed())??;
                started.reply
            }
            "send_child" => {
                let instruction = framed(&args.instruction)?;
                self.send_child(from, number()?, instruction, &mut args.target)
                    .await?;
                "Sent.".to_owned()
            }
            "stop_child" => self.stop_child(from, number()?).await?,
            _ => return Err(No::Failed(text::UNREADABLE.into())),
        };
        Ok(ok(reply))
    }

    async fn stop_child(self: &Arc<Self>, from: &Caller, n: u32) -> Result<String, No> {
        let marked = self
            .write_call(from, move |tx, _, caller| stop::halt_from(tx, caller, n))
            .await??;
        if let Some(child) = marked {
            self.chats.send_halts(self, vec![child]);
            self.chats.tell(&from.parent, vec![from.call.clone()]);
            Ok("Stopping.".into())
        } else {
            Ok(format!("child-{n} is not doing anything."))
        }
    }
}

type Outcome = Result<Reply, No>;

fn finish(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    from: &Caller,
    asked: &Asked,
    args: &Args,
    result: Outcome,
) -> rusqlite::Result<bool> {
    if !calls::waiting(tx, from)? {
        return Ok(false);
    }
    let name = asked.name.as_str();
    // A lost acknowledgement from the child cannot undo its committed instruction or seat.
    let result = if result.is_err() && matches!(name, "start_child" | "send_child") {
        match calls::effect(tx, from, name, &asked.arguments)? {
            Some(text) => Ok(ok(text)),
            None => result,
        }
    } else {
        result
    };
    let mut row = delegation(tx, &chat.id)?;
    let target = row
        .as_ref()
        .and_then(|r| r.stored.pairs.iter().find(|p| p.pair.id == args.target));
    let label = target.map_or(args.target.as_str(), |p| &p.pair.name);
    let child = text::number(&args.child);
    let (reply, refused) = match result {
        Ok(reply) => (reply, None),
        Err(no) => {
            let text = text::refused(tx, &chat.id, &no, args, label)?;
            let why = match no {
                No::Confirm(recheck) => Some(RefusedWhy::Confirm { recheck }),
                No::Permission => Some(RefusedWhy::Permission {}),
                No::Shared(task) => Some(RefusedWhy::Shared { task }),
                _ => None,
            };
            (
                Reply {
                    text,
                    error: true,
                    gave: None,
                    status: None,
                },
                why.map(|why| RefusedStart {
                    child,
                    name: label.into(),
                    why,
                    at_ms: now_ms(),
                }),
            )
        }
    };
    let retried = !reply.error
        && matches!(name, "start_child" | "send_child")
        && row
            .as_ref()
            .and_then(|r| r.stored.refused.as_ref())
            .is_some_and(|last| last.child == child && (child.is_some() || last.name == label));
    if (refused.is_some() || retried)
        && let Some(row) = row.as_mut()
        && row.enabled
        && row.stored.refused != refused
    {
        let body = serde_json::to_string(&refused)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        tx.execute(
            "UPDATE agents_delegation SET body=json_set(body,'$.refused',json(?2)) WHERE parent=?1",
            [&chat.id, &body],
        )?;
        chat.record.announce = true;
    }
    calls::answered(tx, from, reply)
}
