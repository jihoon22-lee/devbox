//! A workflow asks the existing actor; it never creates or reopens one.
//! This route cannot go through a request that offers to restart, change
//! settings, or keep a reservation without an immediate handoff.
use super::{Actor, Ask, Sends};
use crate::{
    AgentsError, QueuedInstruction, SubmitHow, SubmitInstruction,
    chat::{
        conversation::features_of,
        store as chats,
        workflow::{Delivery, Guard, Request, WorkTarget},
    },
    service::Result,
};
use devbox_harness::adapter::ChatContent;
use rusqlite::params;
use tokio::{sync::oneshot, time::Instant};

impl Actor {
    fn live_workflow(&self, generation: u32) -> bool {
        !self.svc.stop.is_cancelled()
            && !self.unstopped
            && self.watch.is_none()
            && self.wake.is_none()
            && !self.inbox.held()
            && !self.open_wanted
            && self.reopen_wanted.is_none()
            && self.staged.is_none()
            && self.link.as_ref().is_some_and(|link| {
                link.generation == generation
                    && link.takes_instructions()
                    && !link.child
                    && !link.rests
                    && !link.held_back
                    && link.halt.is_none()
                    && link.replay.is_none()
                    && link.open_until.is_none()
                    && link.changes.is_empty()
                    && link.writes.is_empty()
                    && link.steps.is_empty()
                    && link.unsent.is_empty()
                    && link.client.queued() == Some(0)
                    && (link.client.connected())()
            })
    }

    pub(super) async fn workflow(&mut self, request: Request) {
        let Request { delivery, reply } = request;
        if !reply.is_closed() {
            let result = self.workflow_checked(delivery, &reply).await;
            let _ = reply.send(result);
        }
    }

    async fn workflow_checked(
        &mut self,
        delivery: Option<Delivery>,
        reply: &oneshot::Sender<Result<WorkTarget>>,
    ) -> Result<WorkTarget> {
        let (chat, task) = self.row().await?;
        if !self.live_workflow(chat.generation) {
            return Err(AgentsError::ChatOff {}.into());
        }
        let guard = Guard::preview(&self.svc, &chat, &task).await?;
        if !self.live_workflow(chat.generation) || reply.is_closed() {
            return Err(AgentsError::ChatOff {}.into());
        }
        let Some(delivery) = delivery else {
            return Ok(guard.target);
        };
        if self.inbox.pending() || delivery.marker != guard.target.marker {
            return Err(AgentsError::ChatChanged {
                generation: chat.generation,
            }
            .into());
        }
        let connected = self
            .link
            .as_ref()
            .ok_or(AgentsError::ChatOff {})?
            .client
            .connected();
        let permit = delivery.permit;
        let submit = SubmitInstruction {
            id: self.id.clone(),
            request_id: delivery.request_id,
            generation: chat.generation,
            content: ChatContent::Text {
                text: delivery.text,
                images: Vec::new(),
            },
            how: SubmitHow::Queue,
            trust: None,
            stop_running: false,
            confirmed: None,
        };
        let target = guard.target.clone();
        let id = submit.request_id.clone();
        let mut ask = Ask::<QueuedInstruction>::submit(
            submit,
            features_of(&chat.record),
            self.svc.paths.clone(),
        );
        let stop = self.svc.stop.clone();
        let act = ask.act;
        ask.sends = Sends::Workflow;
        ask.act = Box::new(move |tx, chat, task, linked| {
            let condition = permit.condition(tx)?.ok_or(AgentsError::ChatChanged {
                generation: chat.generation,
            })?;
            if !linked
                || !connected()
                || stop.is_cancelled()
                || id != permit.request().to_string()
                || !guard.agrees(tx, chat, task)?
                || (permit.automatic() && !crate::chat::workflow::admit(tx, chat, task, condition)?)
            {
                return Err(AgentsError::ChatChanged {
                    generation: chat.generation,
                }
                .into());
            }
            // A lost reply is reconciled by status. It is never a new enqueue,
            // even if an ordinary submit with the same content got here first.
            if chats::instruction(tx, &id)?.is_some() {
                return Err(AgentsError::InstructionReused {}.into());
            }
            let command = act(tx, chat, task, linked)?;
            let rows = tx.execute(
                "INSERT INTO agents_workflow_receipts(instruction,generation,content_hash)
                 SELECT id,?3,hash FROM agents_instructions WHERE id=?1 AND chat=?2",
                params![id, chat.id, chat.generation],
            )?;
            if rows != 1 {
                return Err(rusqlite::Error::StatementChangedRows(rows).into());
            }
            Ok(command)
        });
        // No preliminary commit or automatic opening. The write rolls back
        // if send_next cannot consume this one reservation in the same turn.
        self.transact(true, Some(ask)).await?;
        self.rest.used = Instant::now();
        Ok(target)
    }
}
