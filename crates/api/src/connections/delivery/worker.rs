use super::*;
use tokio::sync::mpsc;

type Outcome = Result<ExternalSnapshot, ExternalFault>;

impl Connections {
    async fn persist(&self, task: &ExternalTask, terminal: bool) -> R<()> {
        let snapshot = task.clone();
        self.change(
            task.header.connection.clone(),
            Some(task.header.id.clone()),
            terminal,
            move |tx| {
                let h = &snapshot.header;
                let Some(current) = store::read_task(tx, &h.connection, &h.id)? else {
                    return Ok(Err(ExternalFault::NotFound));
                };
                if current.header.delivery != ExternalDelivery::Pending
                    || current.header.version != h.version
                    || current.header.update >= h.update
                {
                    return Ok(Err(ExternalFault::Changed));
                }
                store::update(tx, &snapshot)?;
                Ok(Ok(()))
            },
        )
        .await?;
        Ok(())
    }

    // Mask against the credentials used for this dispatch as well as currently stored values.
    async fn safe(&self, job: &Exchange, raw: ExternalSnapshot) -> Outcome {
        let old = job.filter.work(move |filter| filter.snapshot(raw)).await?;
        self.filter()
            .await
            .map_err(|_| ExternalFault::Secrets)?
            .work(move |filter| filter.snapshot(old))
            .await
    }

    async fn progress(
        &self,
        job: &Exchange,
        task: &mut ExternalTask,
        mut raw: ExternalSnapshot,
    ) -> Result<(), ExternalFault> {
        raw.state = ExternalState::Working;
        raw.interrupts.clear();
        let masked = self.safe(job, raw).await?;
        task.observe(masked);
        self.persist(task, false)
            .await
            .map_err(|_| ExternalFault::Unavailable)
    }

    async fn stream(&self, job: &Exchange, task: &mut ExternalTask) -> Outcome {
        let (tx, mut rx) = mpsc::channel(2);
        let input = job.request.input.as_ref().ok_or(ExternalFault::Invalid)?;
        let pending = agui::run(
            &job.transport,
            input,
            job.previous.as_ref().map(|t| &t.snapshot),
            task.snapshot.clone(),
            tx,
            job.slot.cancel.clone(),
        );
        tokio::pin!(pending);
        let mut open = true;
        let result = loop {
            tokio::select! {
                biased;
                result=&mut pending=>break result,
                sample=rx.recv(),if open=>{
                    let Some(mut sample)=sample else {open=false;continue;};
                    while let Ok(next)=rx.try_recv(){sample=next;}
                    self.progress(job,task,sample).await?;
                }
            }
        };
        if result.is_err() {
            let mut last = None;
            while let Ok(next) = rx.try_recv() {
                last = Some(next);
            }
            if let Some(last) = last {
                self.progress(job, task, last).await?;
            }
        }
        result
    }

    pub(super) async fn drive(&self, job: Exchange, mut task: ExternalTask) -> R<()> {
        // Check once again after queueing COMMIT. No already sent operation reaches this branch.
        if self.filter().await.is_err() || self.sealed().await.ok() != Some(job.sealed) {
            store::recover(&mut task);
            task.header.delivery = ExternalDelivery::Rejected;
            task.header.state = ExternalState::Rejected;
            task.snapshot.state = ExternalState::Rejected;
            task.header.fault = Some(ExternalFault::Secrets);
            return self.persist(&task, true).await;
        }
        let stream = job.info.binding == AgentBinding::Sse;
        let result = if stream {
            self.stream(&job, &mut task).await
        } else if let Some(input) = &job.request.input {
            a2a::send(
                &job.transport,
                &job.info,
                input,
                job.previous.as_ref().map(|t| &t.snapshot),
                &task.header.id,
            )
            .await
        } else if let Some(remote) = &task.header.remote_id {
            a2a::cancel(&job.transport, &job.info, remote).await
        } else {
            Err(ExternalFault::Invalid)
        };

        let result = match result {
            Ok(data) if task.same_context(&data) => self.safe(&job, data).await,
            Ok(_) => Err(ExternalFault::Protocol),
            Err(fault) => Err(fault),
        };
        match result {
            Ok(data) => {
                task.header.delivery = ExternalDelivery::Observed;
                task.observe(data);
            }
            Err(reason) => {
                store::recover(&mut task);
                task.header.fault = Some(reason);
                match reason {
                    ExternalFault::Canceled if stream => {
                        task.header.delivery = ExternalDelivery::Stopped
                    }
                    ExternalFault::Invalid
                    | ExternalFault::Expired
                    | ExternalFault::Auth
                    | ExternalFault::Rejected
                    | ExternalFault::ReadOnly
                    | ExternalFault::NotFound
                    | ExternalFault::Unsupported => {
                        task.header.delivery = ExternalDelivery::Rejected;
                        task.header.state = if reason == ExternalFault::Auth {
                            ExternalState::AuthRequired
                        } else {
                            ExternalState::Rejected
                        };
                        task.snapshot.state = task.header.state;
                    }
                    _ if !stream => {
                        // At most one read of a known ID. Never repeat the message or cancel request.
                        if self.sealed().await.ok() == Some(job.sealed)
                            && let Some(id) = &task.header.remote_id
                            && let Ok(data) = a2a::get(&job.transport, &job.info, id).await
                            && task.same_context(&data)
                            && let Ok(clean) = self.safe(&job, data).await
                        {
                            task.observe(clean);
                        }
                    }
                    _ => {}
                }
            }
        }
        self.persist(&task, true).await
    }
}
