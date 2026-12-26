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
