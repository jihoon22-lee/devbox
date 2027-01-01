use super::*;
use mask::Filter;

impl Connections {
    pub async fn list(&self, p: ListConnections) -> R<ConnectionList> {
        self.recover().await?;
        if let Some(key) = &p.after {
            local_id(key)?;
        }
        let mut result = self
            .db
            .read(move |tx| store::list(tx, p.after))
            .await
            .internal("list agent connections")?;
        let filter = self.filter().await.ok();
        tokio::task::spawn_blocking(move || {
            for entry in &mut result.items {
                if let Some(filter) = &filter
                    && filter.config(&entry.config).is_ok()
                {
                    entry.info = entry.info.take().and_then(|info| filter.info(info).ok());
                } else {
                    // A redacted endpoint must never be offered as an editable or runnable address.
                    entry.config.name = "정보 확인 필요".into();
                    entry.config.endpoint.clear();
                    entry.config.secret_ref = None;
                    entry.config.card_url = None;
                    entry.config.write = false;
                    entry.info = None;
                    entry.checked_ms = None;
                }
            }
            result
        })
        .await
        .internal("redact external connection list")
    }

    pub async fn save(&self, p: SaveConnection) -> R<AgentConnection> {
        self.recover().await?;
        let _hold = self.hold(&p.id, None, true)?;
        let config = validated(p.config)?;
        let sealed = self.sealed().await?;
        let check = self.filter().await?;
        let config = check
            .work(move |filter| {
                filter.config(&config)?;
                Ok(config)
            })
            .await?;
        self.change(p.id.clone(), None, true, move |tx| {
            if devbox_secrets::sealed_revision(tx)? != sealed {
                return Ok(Err(ExternalFault::Secrets));
            }
            let current = store::connection(tx, &p.id)?;
            if current.as_ref().is_some_and(|old| old.archived)
                || current.as_ref().map_or(0, |c| c.version) != p.expect
            {
                return Ok(Err(ExternalFault::Changed));
            }
            if current.is_none() && store::connection_count(tx)? >= store::MAX_CONNECTIONS {
                return Ok(Err(ExternalFault::TooLarge));
            }
            let Some(version) = p.expect.checked_add(1) else {
                return Ok(Err(ExternalFault::Changed));
            };
            let next = AgentConnection {
                id: p.id,
                version,
                config,
                info: None,
                checked_ms: None,
                archived: false,
            };
            store::put_connection(tx, &next)?;
            Ok(Ok(next))
        })
        .await
        .map(|(item, _)| item)
    }

    pub async fn remove(&self, p: ConnectionKey) -> R<Done> {
        self.recover().await?;
        let _hold = self.hold(&p.id, None, true)?;
        let (_, rev) = self
            .change(p.id.clone(), None, true, move |tx| {
                let Some(mut item) = store::connection(tx, &p.id)? else {
                    return Ok(Err(ExternalFault::NotFound));
                };
                if item.archived || item.version != p.version {
                    return Ok(Err(ExternalFault::Changed));
                }
                if store::task_count(tx, &p.id)? == 0 {
                    store::forget(tx, &p.id)?;
                } else {
                    // Retain local task history. Archived connections have no usable target or credential.
                    item.archived = true;
                    item.config.secret_ref = None;
                    item.config.card_url = None;
                    item.config.endpoint.clear();
                    item.config.write = false;
                    item.info = None;
                    item.checked_ms = None;
                    item.version = item.version.saturating_add(1);
                    store::put_connection(tx, &item)?;
                }
                Ok(Ok(()))
            })
            .await?;
        Ok(Done {
            rev: rev.to_string(),
        })
    }
    pub(super) async fn lookup(&self, id: &str, version: u32) -> R<AgentConnection> {
        self.recover().await?;
        local_id(id)?;
        let id = id.to_owned();
        let c = self
            .db
            .read(move |tx| store::connection(tx, &id))
            .await
            .internal("read agent connection")?
            .ok_or(ExternalFault::NotFound)?;
        if c.archived || c.version != version || validated(c.config.clone())? != c.config {
            return Err(ExternalFault::Changed.into());
        }
        Ok(c)
    }
    pub(super) async fn probe_info(
        &self,
        c: &AgentConnection,
        t: &Transport,
        filter: &Filter,
    ) -> R<ConnectionInfo> {
        let info = match c.config.protocol {
            ExternalProtocol::A2a => a2a::probe(t).await?,
            ExternalProtocol::AgUi => {
                // AG-UI has no Agent Card. Check the registered endpoint without a model run.
                // OPTIONS may be unsupported; a 405 is reachability, not protocol proof.
                let status = t
                    .response(t.request(reqwest::Method::OPTIONS, &t.endpoint)?, None)
                    .await?
                    .status();
                let description = match status.as_u16() {
                    200..=299 => "OPTIONS 응답 수신 · 실행할 때 AG-UI 1.0 이벤트를 확인합니다.",
                    405 => {
                        "OPTIONS 미지원 · 주소에 연결했고 실행 지원 여부는 아직 확인하지 못했습니다."
                    }
                    401 | 403 => return Err(ExternalFault::Auth.into()),
                    _ => return Err(ExternalFault::Unavailable.into()),
                };
                ConnectionInfo {
                    name: c.config.name.clone(),
                    description: description.into(),
                    skills: vec![],
                    binding: AgentBinding::Sse,
                    can_send: true,
                    can_cancel: false,
                    streaming: true,
                }
            }
        };
        Ok(filter.work(move |f| f.info(info)).await?)
    }

    pub async fn probe(&self, key: ConnectionKey) -> R<AgentConnection> {
        let _hold = self.hold(&key.id, None, true)?;
        let mut c = self.lookup(&key.id, key.version).await?;
        let sealed = self.sealed().await?;
        let filter = self.filter().await?;
        filter.config(&c.config)?;
        let t = Transport::open(&c.config, &self.secrets, &filter).await?;
        self.require_current(sealed).await?;
        let info = self.probe_info(&c, &t, &filter).await?;
        self.require_current(sealed).await?;
        self.change(key.id.clone(), None, true, move |tx| {
            if devbox_secrets::sealed_revision(tx)? != sealed {
                return Ok(Err(ExternalFault::Secrets));
            }
            if store::connection(tx, &key.id)?.as_ref() != Some(&c) {
                return Ok(Err(ExternalFault::Changed));
            }
            c.info = Some(info);
            c.checked_ms = Some(now());
            store::put_connection(tx, &c)?;
            Ok(Ok(c))
        })
        .await
        .map(|(item, _)| item)
    }

    pub async fn history(&self, p: ConnectionHistory) -> R<ExternalHistory> {
        self.recover().await?;
        local_id(&p.id)?;
        if let Some(id) = &p.before {
            local_id(id)?;
        }
        if p.origin.as_deref().is_some_and(|id| !valid_id(id)) {
            return Err(ExternalFault::Invalid.into());
        }
        let mut result = self
            .db
            .read(move |tx| store::history(tx, &p))
            .await
            .internal("read external history")?;
        let filter = self.filter().await.ok();
        tokio::task::spawn_blocking(move || {
            for header in &mut result.items {
                header.remote_id = header
                    .remote_id
                    .take()
                    .filter(|id| filter.as_ref().is_some_and(|f| f.literal(id).is_ok()));
            }
            result
        })
        .await
        .internal("redact external history")
    }

    pub(super) async fn stored(&self, link: &str, key: &str) -> R<ExternalTask> {
        self.recover().await?;
        local_id(link)?;
        local_id(key)?;
        let (link, key) = (link.to_owned(), key.to_owned());
        let task = self
            .db
            .read(move |tx| store::read_task(tx, &link, &key))
            .await
            .internal("read external task")?
            .ok_or(ExternalFault::NotFound)?;
        if task.header.delivery == ExternalDelivery::Pending
            && !self.live(&task.header.connection, &task.header.id)?
        {
            // The dispatch future can be dropped after the writer commits. Never retry its payload.
            self.recover().await?;
            return self
                .db
                .read(move |tx| store::read_task(tx, &task.header.connection, &task.header.id))
                .await
                .internal("re-read external receipt")?
                .ok_or_else(|| ExternalFault::NotFound.into());
        }
        Ok(task)
    }

    pub async fn task(&self, key: ExternalKey) -> R<ExternalTask> {
        let mut task = self.stored(&key.connection, &key.task).await?;
        task.snapshot = self
            .filter()
            .await?
            .work(move |f| f.snapshot(task.snapshot))
            .await?;
        Ok(task)
    }

    // Reads carry the configured bearer too. Discard replies if a credential
    // or a masking value changed while we were waiting for the peer.
    async fn require_current(&self, sealed: [u8; 32]) -> R<()> {
        self.filter().await?;
        if self.sealed().await? != sealed {
            return Err(ExternalFault::Secrets.into());
        }
        Ok(())
    }

    async fn a2a_link(&self, id: &str, version: u32) -> R<(Transport, ConnectionInfo, Filter)> {
        let c = self.lookup(id, version).await?;
        if c.config.protocol != ExternalProtocol::A2a {
            return Err(ExternalFault::Unsupported.into());
        }
        let info = c.info.ok_or(ExternalFault::Changed)?;
        let filter = self.filter().await?;
        filter.config(&c.config)?;
        let t = Transport::open(&c.config, &self.secrets, &filter).await?;
        Ok((t, info, filter))
    }

    pub async fn remote(&self, p: ConnectionRead) -> R<RemotePage> {
        let _hold = self.hold(&p.id, None, false)?;
        let sealed = self.sealed().await?;
        let (t, info, filter) = self.a2a_link(&p.id, p.version).await?;
        if let Some(token) = &p.page {
            if token.len() > 4096 {
                return Err(ExternalFault::Invalid.into());
            }
            filter.literal(token)?;
        }
        self.require_current(sealed).await?;
        let page = a2a::list(&t, &info, p.page.as_deref()).await?;
        let safe = filter.work(move |f| f.page(page)).await?;
        self.require_current(sealed).await?;
        Ok(safe)
    }

    pub async fn fetch(&self, p: ExternalFetch) -> R<ExternalTask> {
        let _hold = self.hold(&p.id, None, false)?;
        let sealed = self.sealed().await?;
        let (t, info, filter) = self.a2a_link(&p.id, p.version).await?;
        if !valid_id(&p.remote_id) {
            return Err(ExternalFault::Invalid.into());
        }
        filter.literal(&p.remote_id)?;
        let old = if let Some(key) = &p.previous {
            let task = self.stored(&p.id, key).await?;
            if task.header.version != p.version
                || task.header.delivery == ExternalDelivery::Pending
                || task.header.remote_id.as_ref() != Some(&p.remote_id)
            {
                return Err(ExternalFault::Changed.into());
            }
            Some(task)
        } else {
            None
        };
        self.require_current(sealed).await?;
        let next = a2a::get(&t, &info, &p.remote_id).await?;
        self.require_current(sealed).await?;
        let data = filter.work(move |f| f.snapshot(next)).await?;
        if data.remote_id.as_ref() != Some(&p.remote_id)
            || old.as_ref().is_some_and(|old| !old.same_context(&data))
        {
            return Err(ExternalFault::Changed.into());
        }
        let mut task = match old.as_ref() {
            Some(original) => original.clone(),
            None => ExternalTask {
                header: ExternalHeader {
                    id: uuid::Uuid::new_v4().to_string(),
                    connection: p.id.clone(),
                    version: p.version,
                    origin: None,
                    previous: None,
                    operation: ExternalOperation::Lookup,
                    delivery: ExternalDelivery::Observed,
                    state: data.state,
                    remote_id: Some(p.remote_id),
                    started_ms: now(),
                    updated_ms: now(),
                    update: 0,
                    fault: None,
                },
                snapshot: ExternalSnapshot::default(),
            },
        };
        task.observe(data);
        self.change(
            p.id.clone(),
            Some(task.header.id.clone()),
            true,
            move |tx| {
                if devbox_secrets::sealed_revision(tx)? != sealed {
                    return Ok(Err(ExternalFault::Secrets));
                }
                match old {
                    Some(previous) => {
                        if store::read_task(tx, &p.id, &task.header.id)?.as_ref() != Some(&previous)
                        {
                            return Ok(Err(ExternalFault::Changed));
                        }
                        store::update(tx, &task)?;
                    }
                    None => {
                        if store::task_count(tx, &p.id)? >= store::MAX_TASKS {
                            return Ok(Err(ExternalFault::TooLarge));
                        }
                        store::insert(tx, &task, "read", None)?;
                    }
                }
                Ok(Ok(task))
            },
        )
        .await
        .map(|(task, _)| task)
    }
}
impl ExternalTask {
    pub(super) fn same_context(&self, next: &ExternalSnapshot) -> bool {
        self.snapshot
            .context_id
            .as_ref()
            .is_none_or(|prior| Some(prior) == next.context_id.as_ref())
    }
    pub(super) fn observe(&mut self, data: ExternalSnapshot) {
        // Knowing the state of a pre-existing remote task does not by itself prove delivery.
        if self.header.delivery == ExternalDelivery::Unconfirmed
            && ((self.header.operation == ExternalOperation::Cancel
                && data.state == ExternalState::Canceled)
                || (self.header.operation != ExternalOperation::Cancel
                    && data.events.iter().any(|e| {
                        e.kind == ExternalEventKind::User && e.id.as_ref() == Some(&self.header.id)
                    })))
        {
            self.header.delivery = ExternalDelivery::Observed;
            self.header.fault = None;
        }
        self.header.state = data.state;
        self.header.remote_id.clone_from(&data.remote_id);
        self.header.updated_ms = now();
        self.header.update = self.header.update.saturating_add(1);
        self.snapshot = data;
    }
}
