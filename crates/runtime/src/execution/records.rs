use super::*;

impl RuntimeService {
    /// Resolve only a recorded run; callers cannot turn an arbitrary ID into a path.
    pub async fn log_path(&self, id: &str) -> R<std::path::PathBuf> {
        let run = self.stored(id).await?;
        Ok(crate::exit_record::ExitStore::new(
            &self.execution()?.paths.data_dir.join("runs"),
            &run.run.id,
        )
        .internal("resolve recorded run log")?
        .log_path())
    }
    pub(crate) async fn stored(&self, id: &str) -> R<StoredRun> {
        let id = id.to_owned();
        let missing = id.clone();
        self.db
            .read(move |tx| run_store::get(tx, &id))
            .await
            .internal("read execution")?
            .ok_or_else(|| RuntimeError::RunNotFound { id: missing }.into())
    }
    pub(crate) async fn save_run(&self, value: &StoredRun) -> R<u64> {
        let outcome = ScheduleOutcome::from_run_state(value.run.state);
        self.save_run_as(value, outcome).await
    }
    /// `outcome` is what a scheduled run's claim becomes.
    pub(crate) async fn save_run_as(&self, value: &StoredRun, outcome: ScheduleOutcome) -> R<u64> {
        let observation = self.finish_proof(value).await;
        self.save_run_observed(value, outcome, observation).await
    }
    async fn save_run_observed(
        &self,
        value: &StoredRun,
        outcome: ScheduleOutcome,
        observation: Option<crate::evidence::Observation>,
    ) -> R<u64> {
        let outcome = if value
            .schedule
            .as_ref()
            .is_some_and(|claim| self.schedule_results.queued_unknown(claim, &value.run.id))
        {
            ScheduleOutcome::Unknown
        } else {
            outcome
        };
        let result = self.persist_observed(value, outcome, observation).await;
        if result.is_err()
            && !value.run.state.is_live()
            && let Some(claim) = &value.schedule
        {
            self.schedule_results.defer(
                claim.clone(),
                crate::schedule_results::ResultWrite::Ended(Box::new(value.run.clone()), outcome),
            );
        }
        result
    }

    pub(crate) async fn persist_run(&self, value: &StoredRun, outcome: ScheduleOutcome) -> R<u64> {
        let observation = self.finish_proof(value).await;
        self.persist_observed(value, outcome, observation).await
    }
    async fn persist_observed(
        &self,
        value: &StoredRun,
        outcome: ScheduleOutcome,
        observation: Option<crate::evidence::Observation>,
    ) -> R<u64> {
        let value = value.clone();
        let owner = RunOwner::of(value.run.project_id.as_deref());
        let hub = self.hub.clone();
        let area = self.area_rev.clone();
        let notification = value
            .schedule
            .clone()
            .map(|claim| (claim, value.run.clone()));
        let (_, rev) = self
            .db
            .write_checked_with_commit(
                move |tx| {
                    if let Some(permit) = observation.as_ref().and_then(|obs| obs.delivery.as_ref())
                        && !permit.permits(tx)?
                    {
                        return Ok(Err(RuntimeError::StateChanged));
                    }
                    if value.run.state == RunState::Starting
                        && value.schedule.is_none()
                        && let Some(displaced) =
                            run_store::get(tx, &value.run.id)?.and_then(|r| r.schedule)
                    {
                        schedule_store::finish(
                            tx,
                            &displaced,
                            ScheduleOutcome::Unknown,
                            Some(&value.run.id),
                        )?;
                    }
                    run_store::put(tx, &value)?;
                    if let Some(observed) = observation {
                        observed.store(tx, &value)?;
                    }
                    let alert = if let Some(claim) = &value.schedule {
                        schedule_store::finish(tx, claim, outcome, Some(&value.run.id))?.1
                    } else {
                        false
                    };
                    Ok(Ok::<_, RuntimeError>(alert))
                },
                move |alert, rev| {
                    if *alert && let Some((claim, run)) = notification {
                        crate::schedule_service::schedule_alert(
                            &hub,
                            rev,
                            &claim,
                            ScheduleOutcome::Failed,
                            Some(run.id),
                        );
                    }
                    crate::service::publish_changed(&hub, &area, &owner, rev);
                },
            )
            .await
            .internal("save execution state")??;
        Ok(rev)
    }
    #[cfg(test)]
    pub(crate) async fn save_starting_run(&self, value: &StoredRun) -> R<u64> {
        self.save_start_with_proof(value, None).await
    }
    pub(super) async fn save_start_with_proof(
        &self,
        value: &StoredRun,
        observation: Option<crate::evidence::Observation>,
    ) -> R<u64> {
        let dir = self.execution()?.paths.data_dir.join("runs");
        let store = crate::exit_record::ExitStore::new(&dir, &value.run.id)
            .internal("resolve starting run log")?;
        std::fs::create_dir_all(&dir).internal("create run log directory")?;
        if !std::fs::symlink_metadata(&dir)
            .internal("inspect run log directory")?
            .file_type()
            .is_dir()
        {
            return Err(Fail::Internal(
                "run log directory is not a directory".into(),
            ));
        }
        // Publish only after the source exists. The wrapper may start later;
        // create_new never follows a replacement symlink or truncates old output.
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(store.log_path())
        {
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                if !std::fs::symlink_metadata(store.log_path())
                    .internal("inspect existing run log")?
                    .file_type()
                    .is_file()
                {
                    return Err(Fail::Internal("run log is not a regular file".into()));
                }
            }
            Err(error) => return Err(Fail::Internal(format!("prepare run log: {error}"))),
        }
        let location = crate::log_observation::RunLocationContext {
            project_id: value.run.project_id.clone(),
            cwd: value.source_cwd.clone(),
            windows: value.run.windows.clone(),
        };
        tokio::task::spawn_blocking(move || store.prepare_location(&location))
            .await
            .internal("join run location publication")?
            .internal("publish run location")?;
        if let Some(delivery) = observation.as_ref().and_then(|obs| obs.delivery.as_ref()) {
            delivery.check_file(self).await?;
        }
        self.save_run_observed(
            value,
            ScheduleOutcome::from_run_state(value.run.state),
            observation,
        )
        .await
    }
    pub async fn get(&self, p: RunId) -> R<RunDetail> {
        let id = p.run_id.clone();
        let (run, rev) = self
            .db
            .read(move |tx| Ok((run_store::get(tx, &id)?, devbox_core::current_rev(tx)?)))
            .await
            .internal("read execution detail snapshot")?;
        let run = run.ok_or(RuntimeError::RunNotFound { id: p.run_id })?;
        let windows = run.windows.is_some() || run.run.windows.is_some();
        Ok(RunDetail {
            rev: rev.to_string(),
            cwd: run.source_cwd.filter(|_| !windows),
            run: run.run,
        })
    }
    pub async fn runs(&self, p: RunsQuery) -> R<RunsResult> {
        self.list_runs(p, false).await
    }
    /// Old clients require a project on every row, before applying the limit.
    pub async fn project_runs(&self, p: RunsQuery) -> R<RunsResult> {
        self.list_runs(p, true).await
    }
    async fn list_runs(&self, p: RunsQuery, projects_only: bool) -> R<RunsResult> {
        let owner = crate::owner::requested(p.owner, p.project_id)?;
        if p.def_id.is_some() && owner.is_none() {
            return Err(RuntimeError::OwnerRequired.into());
        }
        let limit = p.limit.clamp(1, 256);
        let filter = run_index::Filters {
            owner: owner.as_ref(),
            agent: p.agent_id.as_deref(),
            definition: p.def_id.as_deref(),
        }
        .key();
        let paged = p.cursor.is_some();
        let after = match p.cursor {
            None | Some(RunsCursor::Newest) => None,
            Some(RunsCursor::After {
                started_ms,
                id,
                filter: of,
            }) => {
                if of != filter || id.is_empty() || id.len() > 128 || id.contains('\0') {
                    return Err(RuntimeError::InvalidCursor.into());
                }
                Some((started_ms, id))
            }
        };
        let (page, rev) = self
            .db
            .read(move |tx| {
                let filters = run_index::Filters {
                    owner: owner.as_ref(),
                    agent: p.agent_id.as_deref(),
                    definition: p.def_id.as_deref(),
                };
                Ok((
                    run_index::page(tx, filters, after, limit, paged, projects_only)?,
                    devbox_core::current_rev(tx)?,
                ))
            })
            .await
            .internal("list executions")?;
        // The callers already display a read failure and keep their prior list.
        let (items, next) = page
            .ok_or_else(|| Fail::Internal("incomplete run history: scan limit reached".into()))?;
        let next_cursor = next.map(|(started_ms, id)| RunsCursor::After {
            started_ms,
            id,
            filter,
        });
        Ok(RunsResult {
            rev: rev.to_string(),
            items,
            next_cursor,
        })
    }
}
