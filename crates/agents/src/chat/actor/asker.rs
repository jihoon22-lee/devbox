//! A worker can outlive a connection. The database decides what can still go out.
use super::Actor;
use crate::{
    chat::asker::Action,
    delegation::{calls, seats::Caller},
};
use devbox_harness::{
    adapter::{Command, Input},
    delegate::DelegateWay,
    wire::ToHost,
};
use rusqlite::{Transaction, params};

// Rebuild the handoff even when a previous connection was lost just
// after committing the last batch. Claim checks the same conditions.
fn unclaimed(tx: &Transaction<'_>, parent: &str, generation: u32) -> rusqlite::Result<Vec<Action>> {
    let sql = "SELECT call,turn FROM agents_calls
        WHERE parent=?1 AND generation=?2 AND state='asked'
        AND json_extract(body,'$.claimed') IS NULL AND json_extract(body,'$.deferred') IS NULL";
    tx.prepare(sql)?
        .query_map(params![parent, generation], |r| {
            Ok(Action::Run(Caller {
                parent: parent.into(),
                generation,
                call: r.get(0)?,
                turn: r.get::<_, Option<_>>(1)?.unwrap_or_default(),
            }))
        })?
        .collect()
}

impl Actor {
    // Reconnect the daemon to the same live host for its next sequence number.
    pub(super) async fn refresh_grant(&mut self, version: u32) {
        if self.link.is_none()
            || self
                .row()
                .await
                .is_ok_and(|(chat, _)| chat.record.grant != Some(calls::Grant::Waiting(version)))
        {
            return;
        }
        self.release().await;
        self.attach(&crate::chat::restore::Scopes::NotAsked).await;
    }

    pub(super) fn dispatch(&mut self, actions: Vec<Action>) -> bool {
        let mut acted = false;
        for action in actions {
            match action {
                Action::Run(from) => {
                    let Some(link) = self.link.as_ref().filter(|link| {
                        link.generation == from.generation && !link.over && link.replay.is_none()
                    }) else {
                        continue;
                    };
                    self.svc.background.spawn(
                        self.svc
                            .clone()
                            .run_connected(from, link.client.connected()),
                    );
                }
                Action::Refuse(call, text) => self.reply_call(call, true, text.as_bytes().to_vec()),
            }
            acted = true;
        }
        acted
    }

    fn reply_call(&mut self, call: String, error: bool, body: Vec<u8>) {
        if let Some(link) = &self.link
            && !link.over
            && link
                .client
                .send(ToHost::Answer { call, error }, body)
                .is_err()
        {
            self.link = None;
            self.again();
        }
    }

    /// On reconnection, wait for all buffered AskOver and Told records before
    /// resending. The host accepts just one answer per outstanding call.
    pub(super) async fn tell_calls(&mut self, call: Option<String>) {
        let Some(link) = &self.link else { return };
        if link.replay.is_some() || link.over || link.open.delegate.is_none() {
            return;
        }
        let generation = link.generation;
        let parent = self.id.clone();
        let pending = self.svc.db.write(move |tx| {
            let mut resume = Vec::new();
            let mut answers = Vec::new();
            let ids = if let Some(call) = call {
                vec![call]
            } else {
                resume = unclaimed(tx,&parent,generation)?;
                tx.prepare("SELECT call FROM agents_calls WHERE parent=?1 AND generation=?2 AND state='answered'")?
                    .query_map(params![parent, generation], |r| r.get::<_,String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?
            };
            for id in ids {
                if let Some(reply) = calls::pending(tx, &parent, generation, &id)? {
                    answers.push((id, reply));
                }
            }
            Ok((answers, resume))
        }).await;
        match pending {
            Ok(((answers, resume), _)) => {
                self.dispatch(resume);
                if let Some(link) = &mut self.link
                    && link.tool.delegates() == DelegateWay::OwnLine
                {
                    let before = link.writes.len();
                    for (call, reply) in answers {
                        let tell = Command::Tell {
                            call,
                            error: reply.error,
                            text: reply.text,
                        };
                        if self
                            .svc
                            .step(&self.id, link, Input::Do(tell), crate::service::now_ms())
                            .is_err()
                        {
                            return self.panicked().await;
                        }
                    }
                    if link.writes.len() != before {
                        link.telling = true;
                        self.commit(true).await;
                        self.svc.at(crate::chat::fault::Fault::TellSent).await;
                    }
                } else {
                    for (id, reply) in answers {
                        self.reply_call(id, reply.error, reply.text.into_bytes());
                    }
                }
            }
            Err(_) => {
                self.link = None;
                self.again();
            }
        }
    }
}

impl crate::AgentsService {
    pub(super) fn refuse_on_pipe(
        &self,
        id: &str,
        link: &mut super::link::Link,
        chat: &mut crate::chat::store::ChatRow,
    ) {
        if link.tool.delegates() != DelegateWay::OwnLine {
            return;
        }
        chat.record.dispatch.retain(|action| {
            let Action::Refuse(call, text) = action else {
                return true;
            };
            self.give(
                id,
                link,
                Command::Tell {
                    call: call.clone(),
                    error: true,
                    text: (*text).into(),
                },
            );
            false
        });
    }
}
