//! Project startup and retry scans share a disk sync. Personal consent stays
//! under its own owner lock, and ordinary live ticks need not wait for a batch.
use super::*;
use devbox_core::CoreError;

pub(super) const LIMIT: usize = 32;

#[derive(Clone)]
pub(super) struct Due {
    pub claim: ScheduleClaim,
    pub definition: Definition,
    pub encoded: String,
    pub cursor: i64,
    pub through: i64,
    pub outcome: ScheduleOutcome,
    pub cutoff: i64,
    pub previous: Option<Retry>,
}

impl Due {
    fn retry(&self, timers: &mut Timers) {
        timers.owners.insert(
            RunOwner::of(self.claim.project_id.as_deref()),
            Pending::Retry(Retry::after(self.previous, Some(self.cutoff))),
        );
    }

    /// A failed insert must also undo its cursor update. If even rollback
    /// fails, abort the entire transaction and publish none of its results.
    fn save(&self, tx: &rusqlite::Transaction<'_>) -> rusqlite::Result<rusqlite::Result<bool>> {
        tx.execute_batch("SAVEPOINT occurrence")?;
        let result = schedule_store::claim(
            tx,
            &self.claim,
            &self.encoded,
            self.cursor,
            self.through,
            self.outcome,
        );
        if result.is_err() {
            tx.execute_batch("ROLLBACK TO occurrence")?;
        }
        tx.execute_batch("RELEASE occurrence")?;
        Ok(result)
    }
}

impl Batch {
    pub(super) fn result(self) -> R<()> {
        self.failure.map_or(Ok(()), Err)
    }

    pub(super) async fn flush(&mut self, scheduler: &Scheduler, timers: &mut Timers) {
        for rows in std::mem::take(&mut self.recovery).chunks(LIMIT) {
            if scheduler.service.stopping.is_cancelled() {
                return;
            }
            if self.writer_busy {
                for row in rows {
                    row.retry(timers);
                }
                continue;
            }
            let pending = rows.to_vec();
            let written = scheduler
                .service
                .db
                .write_durable(move |tx| {
                    pending
                        .iter()
                        .map(|row| row.save(tx))
                        .collect::<rusqlite::Result<Vec<_>>>()
                })
                .await;
            let (results, rev) = match written {
                Ok(committed) => committed,
                Err(error) => {
                    self.failed(ScheduleFailure::Write("commit recovered schedules", error));
                    for row in rows {
                        row.retry(timers);
                    }
                    continue;
                }
            };
            // Only committed claims can reach authorization or a runner.
            for (row, result) in rows.iter().zip(results) {
                let owner = RunOwner::of(row.claim.project_id.as_deref());
                let error = match result {
                    Ok(false) => continue,
                    Ok(true) => {
                        scheduler.service.changed(&owner, rev);
                        if row.outcome != ScheduleOutcome::Claimed {
                            continue;
                        }
                        match scheduler
                            .start_project(&owner, &row.definition, row.claim.clone())
                            .await
                        {
                            Ok(()) => continue,
                            Err(error) => error,
                        }
                    }
                    Err(error) => {
                        ScheduleFailure::Write("claim schedule occurrence", CoreError::Db(error))
                    }
                };
                self.failed(error);
                row.retry(timers);
            }
        }
    }

    pub(super) fn failed(&mut self, error: ScheduleFailure) {
        self.writer_busy |= error.writer_busy();
        self.failure.get_or_insert(error.into());
    }
}

impl Scheduler {
    /// Keep the next read alive when the first buffered claim reaches its
    /// deadline. Neither a slow mount nor a trickle of projects can extend it.
    pub(super) async fn measure(
        &self,
        timers: &mut Timers,
        owners: Vec<RunOwner>,
        (now, instant): (i64, Instant),
        startup: Option<i64>,
        batch: &mut Batch,
    ) {
        let mut deadline = None;
        for owner in owners {
            let waited = timers.owners.get(&owner).copied();
            let previous = match waited {
                // A watcher event can reveal a repair before the next probe.
                Some(Pending::Retry(retry)) if !retry.unread && retry.at > instant => continue,
                Some(Pending::Retry(retry)) => Some(retry),
                _ => None,
            };
            let cutoff = waited.and_then(|p| p.startup(now)).max(startup);
            if !batch.writer_busy {
                let mut due = Vec::new();
                let result = {
                    let read = self.tick_owner(&owner, now, cutoff, previous, &mut due);
                    tokio::pin!(read);
                    if let Some(at) = deadline {
                        tokio::select! {
                            biased;
                            _ = tokio::time::sleep_until(at) => {
                                batch.flush(self,timers).await;
                                deadline=None;
                                if batch.writer_busy {
                                    timers.owners.insert(owner.clone(),Pending::Retry(Retry::after(previous,cutoff)));
                                    continue;
                                }
                                read.await
                            }
                            result=&mut read => result,
                        }
                    } else {
                        read.await
                    }
                };
                if !due.is_empty() {
                    deadline.get_or_insert_with(|| {
                        Instant::now() + std::time::Duration::from_millis(100)
                    });
                    batch.recovery.append(&mut due);
                }
                match result {
                    Ok(Some(pending)) => {
                        timers.owners.insert(owner, pending);
                    }
                    Ok(None) => {
                        timers.owners.remove(&owner);
                    }
                    Err(error) => {
                        batch.failed(error);
                        timers
                            .owners
                            .insert(owner, Pending::Retry(Retry::after(previous, cutoff)));
                    }
                }
                if batch.recovery.len() >= LIMIT {
                    batch.flush(self, timers).await;
                    deadline = None;
                }
            } else {
                timers
                    .owners
                    .insert(owner, Pending::Retry(Retry::after(previous, cutoff)));
            }
        }
        batch.flush(self, timers).await;
    }

    pub(super) async fn start_project(
        &self,
        owner: &RunOwner,
        definition: &Definition,
        claim: ScheduleClaim,
    ) -> Result<(), ScheduleFailure> {
        let service = self.service.clone();
        let runner = self.runner.clone();
        match service.authorize_schedule(owner, definition).await {
            Ok(graph) => {
                self.workers.lock().await.spawn(async move {
                    if worker::finish(&service, runner, claim, Ok(graph))
                        .await
                        .is_err()
                    {
                        tracing::warn!("schedule completion record failed");
                    }
                });
            }
            Err(error) => worker::finish(&service, runner, claim, Err(error)).await?,
        }
        Ok(())
    }
}
