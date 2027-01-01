//! The commit rechecks the same input, connection, remote task and capabilities as
//! the preview. A network failure does not give permission to send a second time.
use super::*;
use mask::Filter;
use sha2::{Digest, Sha256};

struct Dispatch {
    sealed: [u8; 32],
    preview: ConnectionPreview,
    connection: AgentConnection,
    previous: Option<ExternalTask>,
    filter: Option<Filter>,
}
struct Exchange {
    sealed: [u8; 32],
    slot: Flight,
    transport: Transport,
    info: ConnectionInfo,
    filter: Filter,
    request: ConnectionIntent,
    previous: Option<ExternalTask>,
}

fn marker(
    intent: &ConnectionIntent,
    c: &AgentConnection,
    previous: Option<&ExternalTask>,
    sealed: [u8; 32],
) -> Result<String, ExternalFault> {
    let stream_stop = intent.input.is_none() && c.config.protocol == ExternalProtocol::AgUi;
    // The local stop targets the exact run, not its changing text delta.
    let prior = previous.map(|t| {
        (
            &t.header.id,
            &t.snapshot.remote_id,
            &t.snapshot.thread_id,
            &t.snapshot.run_id,
            if stream_stop { 0 } else { t.header.update },
        )
    });
    let content =
        serde_json::to_vec(&(intent, c, prior, sealed)).map_err(|_| ExternalFault::Invalid)?;
    Ok(format!("{:x}", Sha256::digest(content)))
}

// Multiple local lookups may represent the very same remote question. Claim
// that question across windows, independent of the local receipt and UI nonce.
fn cause(c: &AgentConnection, prior: &ExternalTask) -> Result<String, ExternalFault> {
    let s = &prior.snapshot;
    // A settings edit revokes previews, but must not release a claim at the
    // same destination. Do not rely on history, which can be abbreviated.
    // A question without a message ID is still distinct from a running task.
    let question = s.state == ExternalState::InputRequired;
    let subject = serde_json::to_vec(&(
        c.config.protocol,
        &c.config.endpoint,
        &s.remote_id,
        &s.context_id,
        &s.thread_id,
        &s.run_id,
        question,
        s.status_id.as_deref().filter(|_| question),
    ))
    .map_err(|_| ExternalFault::Invalid)?;
    Ok(format!("{:x}", Sha256::digest(subject)))
}

fn prepare_input(
    c: &AgentConnection,
    info: &ConnectionInfo,
    input: &ExternalInput,
    prior: Option<&ExternalTask>,
) -> Result<ExternalOperation, ExternalFault> {
    if !c.config.write || !info.can_send {
        return Err(ExternalFault::ReadOnly);
    }
    if prior.is_some_and(|task| {
        task.header.state != ExternalState::InputRequired
            || task.header.delivery != ExternalDelivery::Observed
    }) {
        return Err(ExternalFault::Changed);
    }
    match c.config.protocol {
        ExternalProtocol::AgUi => agui::validate(input, prior.map(|t| &t.snapshot), now())?,
        ExternalProtocol::A2a => {
            if !input.answers.is_empty()
                || input.message.trim().is_empty()
                || prior.is_some_and(|t| t.header.remote_id.is_none())
            {
                return Err(ExternalFault::Invalid);
            }
        }
    }
    Ok(if prior.is_some() {
        ExternalOperation::Resume
    } else {
        ExternalOperation::Send
    })
}

impl Connections {
    pub(super) async fn sealed(&self) -> R<[u8; 32]> {
        self.db
            .read(devbox_secrets::sealed_revision)
            .await
            .internal("check sealed credential set")
    }
    pub(super) fn live(&self, link: &str, key: &str) -> R<bool> {
        let slots = self.slots.lock().map_err(|_| ExternalFault::Unavailable)?;
        Ok(slots.get(key).is_some_and(|h| h.link == link))
    }
    async fn prepare(&self, mut intent: ConnectionIntent) -> R<Dispatch> {
        local_id(&intent.nonce)?;
        if intent.origin.as_deref().is_some_and(|id| !valid_id(id)) {
            return Err(ExternalFault::Invalid.into());
        }
        let c = self.lookup(&intent.connection, intent.version).await?;
        let info = c.info.as_ref().ok_or(ExternalFault::Changed)?;
        let prior = if let Some(key) = &intent.previous {
            if key == &intent.nonce {
                return Err(ExternalFault::Invalid.into());
            }
            let task = self.stored(&intent.connection, key).await?;
            if task.header.version != c.version || intent.origin != task.header.origin {
                return Err(ExternalFault::Changed.into());
            }
            Some(task)
        } else {
            None
        };
        let stream_stop = c.config.protocol == ExternalProtocol::AgUi && intent.input.is_none();
        if intent.previous_update
            != prior
                .as_ref()
                .filter(|_| !stream_stop)
                .map(|row| row.header.update)
        {
            return Err(ExternalFault::Changed.into());
        }
        let sealed = if stream_stop {
            [0; 32]
        } else {
            self.sealed().await?
        };
        let filter = if stream_stop {
            None
        } else {
            let filter = self.filter().await?;
            filter.config(&c.config)?;
            if let Some(snapshot) = prior.as_ref().map(|task| task.snapshot.clone()) {
                filter.work(move |f| f.snapshot(snapshot)).await?;
            }
            Some(filter)
        };
        let (operation, masked) = if let Some(mut input) = intent.input.take() {
            let (input, count) = filter
                .as_ref()
                .ok_or(ExternalFault::Invalid)?
                .work(move |f| {
                    let count = f.input(&mut input)?;
                    Ok((input, count))
                })
                .await?;
            let op = prepare_input(&c, info, &input, prior.as_ref())?;
            intent.input = Some(input);
            (op, count)
        } else {
            let task = prior.as_ref().ok_or(ExternalFault::Invalid)?;
            if stream_stop {
                if task.header.delivery != ExternalDelivery::Pending
                    || !self.live(&c.id, &task.header.id)?
                {
                    return Err(ExternalFault::Changed.into());
                }
            } else {
                if !c.config.write || !info.can_cancel {
                    return Err(ExternalFault::ReadOnly.into());
                }
                if task.header.delivery != ExternalDelivery::Observed
                    || task.header.remote_id.is_none()
                    || !matches!(
                        task.header.state,
                        ExternalState::Working
                            | ExternalState::Submitted
                            | ExternalState::InputRequired
                            | ExternalState::AuthRequired
                    )
                {
                    return Err(ExternalFault::Changed.into());
                }
            }
            (ExternalOperation::Cancel, 0)
        };
        let expect = marker(&intent, &c, prior.as_ref(), sealed)?;
        let preview = ConnectionPreview {
            intent,
            expect,
            operation,
            protocol: c.config.protocol,
            endpoint: if stream_stop {
                String::new()
            } else {
                c.config.endpoint.clone()
            },
            masked,
            remote_id: prior.as_ref().and_then(|t| t.header.remote_id.clone()),
            thread_id: prior.as_ref().and_then(|t| t.snapshot.thread_id.clone()),
        };
        Ok(Dispatch {
            sealed,
            preview,
            connection: c,
            previous: prior,
            filter,
        })
    }

    pub async fn preview(&self, intent: ConnectionIntent) -> R<ConnectionPreview> {
        self.prepare(intent).await.map(|plan| plan.preview)
    }

    fn stop(&self, mut task: ExternalTask) -> R<ExternalTask> {
        let slots = self.slots.lock().map_err(|_| ExternalFault::Unavailable)?;
        let slot = slots
            .get(&task.header.id)
            .filter(|slot| slot.link == task.header.connection)
            .ok_or(ExternalFault::Changed)?;
        slot.cancel.cancel();
        // The terminal result arrives through the stream owner. No claim of a remote cancellation.
        // Stopping must still work while locked, without returning a previously masked body.
        task.snapshot = ExternalSnapshot {
            state: task.header.state,
            ..Default::default()
        };
        task.header.remote_id = None;
        task.header.origin = None;
        Ok(task)
    }

    async fn receipt(&self, p: &ConnectionCommit) -> R<Option<ExternalTask>> {
        let id = p.intent.connection.clone();
        let key = p.intent.nonce.clone();
        let found = self
            .db
            .read(move |tx| store::prior_receipt(tx, &id, &key))
            .await
            .internal("check delivery")?;
        let Some(stored) = found else {
            return Ok(None);
        };
        if stored != p.expect || stored.len() != 64 {
            return Err(ExternalFault::Changed.into());
        }
        self.task(ExternalKey {
            connection: p.intent.connection.clone(),
            task: p.intent.nonce.clone(),
        })
        .await
        .map(Some)
    }

    pub async fn commit(self: &Arc<Self>, p: ConnectionCommit, cancel: bool) -> R<ExternalTask> {
        if cancel != p.intent.input.is_none() || p.expect.len() != 64 {
            return Err(ExternalFault::Invalid.into());
        }
        self.recover().await?;
        if let Some(task) = self.receipt(&p).await? {
            return Ok(task);
        }
        let Dispatch {
            sealed,
            connection: c,
            preview,
            previous,
            filter,
        } = self.prepare(p.intent).await?;
        if p.expect != preview.expect || preview.masked != 0 {
            return Err(ExternalFault::Changed.into());
        }
        if cancel && c.config.protocol == ExternalProtocol::AgUi {
            return self.stop(previous.ok_or(ExternalFault::Invalid)?);
        }
        let slot = self.hold(&c.id, Some(&preview.intent.nonce), false)?;
        if self.lookup(&c.id, c.version).await? != c {
            return Err(ExternalFault::Changed.into());
        }
        let filter = filter.ok_or(ExternalFault::Secrets)?;
        let transport = Transport::open(&c.config, &self.secrets, &filter).await?;
        if self.sealed().await? != sealed {
            return Err(ExternalFault::Changed.into());
        }
        let info = c.info.clone().ok_or(ExternalFault::Changed)?;
        if c.config.protocol == ExternalProtocol::A2a {
            // A new card can remove operations or change bindings while a dialog is open.
            if self.probe_info(&c, &transport, &filter).await? != info {
                return Err(ExternalFault::Changed.into());
            }
            if let Some(prior) = &previous {
                let id = prior
                    .header
                    .remote_id
                    .as_deref()
                    .ok_or(ExternalFault::Changed)?;
                let current = a2a::get(&transport, &info, id).await?;
                let checked = filter.work(move |f| f.snapshot(current)).await?;
                if checked != prior.snapshot {
                    return Err(ExternalFault::Changed.into());
                }
            }
        }
        let initial = initial(&preview, previous.as_ref());
        let original = initial.clone();
        let claim = previous.as_ref().map(|t| cause(&c, t)).transpose()?;
        let prior = previous.as_ref().map(|t| t.header.clone());
        self.change(
            c.id.clone(),
            Some(initial.header.id.clone()),
            true,
            move |tx| {
                if devbox_secrets::sealed_revision(tx)? != sealed
                    || store::connection(tx, &c.id)?.as_ref() != Some(&c)
                    || store::prior_receipt(tx, &c.id, &original.header.id)?.is_some()
                {
                    return Ok(Err(ExternalFault::Changed));
                }
                if let Some(before) = prior
                    && (store::consumed(
                        tx,
                        &c.id,
                        claim.as_deref().ok_or(rusqlite::Error::InvalidQuery)?,
                    )? || store::read_task(tx, &c.id, &before.id)?
                        .as_ref()
                        .map(|t| &t.header)
                        != Some(&before))
                {
                    return Ok(Err(ExternalFault::Changed));
                }
                let count = store::task_count(tx, &c.id)?;
                if (original.header.operation == ExternalOperation::Send
                    && count >= store::MAX_TASKS)
                    || (original.header.operation == ExternalOperation::Resume
                        && count >= store::MAX_TASKS + 512)
                {
                    return Ok(Err(ExternalFault::TooLarge));
                }
                store::insert(tx, &original, &p.expect, claim.as_deref())?;
                Ok(Ok(()))
            },
        )
        .await?;
        let job = Exchange {
            sealed,
            slot,
            transport,
            info,
            filter,
            request: preview.intent,
            previous,
        };
        let owner = self.clone();
        let task = initial.clone();
        tokio::spawn(async move {
            if owner.drive(job, task).await.is_err() {
                tracing::warn!("external delivery needs reconciliation");
            }
        });
        Ok(initial)
    }
}

fn initial(preview: &ConnectionPreview, prior: Option<&ExternalTask>) -> ExternalTask {
    let p = &preview.intent;
    let stamp = now();
    let remote_id = preview.remote_id.clone();
    let mut snapshot = ExternalSnapshot {
        state: ExternalState::Submitted,
        remote_id: remote_id.clone(),
        context_id: prior.and_then(|t| t.snapshot.context_id.clone()),
        ..Default::default()
    };
    if preview.protocol == ExternalProtocol::AgUi {
        snapshot.thread_id = Some(
            preview
                .thread_id
                .clone()
                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
        );
        snapshot.run_id = Some(p.nonce.clone());
    }
    let header = ExternalHeader {
        id: p.nonce.clone(),
        connection: p.connection.clone(),
        version: p.version,
        origin: p.origin.clone(),
        previous: p.previous.clone(),
        operation: preview.operation,
        delivery: ExternalDelivery::Pending,
        state: snapshot.state,
        remote_id,
        started_ms: stamp,
        updated_ms: stamp,
        update: 1,
        fault: None,
    };
    ExternalTask { header, snapshot }
}

mod worker;
