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
        let value = value.clone();
        let project = value.run.project_id.clone();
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
                    run_store::put(tx, &value)?;
                    let alert = if let Some(claim) = &value.schedule {
                        let outcome = ScheduleOutcome::from_run_state(value.run.state);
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
                    crate::service::publish_changed(&hub, &area, &project, rev);
                },
            )
            .await
            .internal("save execution state")??;
        Ok(rev)
    }
    pub(crate) async fn save_starting_run(&self, value: &StoredRun) -> R<u64> {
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
        self.save_run(value).await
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
        if p.def_id.is_some() && p.project_id.is_none() {
            return Err(RuntimeError::OwnerRequired.into());
        }
        let limit = p.limit.clamp(1, 256);
        let filter = run_index::Filters {
            project: p.project_id.as_deref(),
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
        // Rows that cannot be read are passed over, at most a page of them. One row more tells whether
        // another page exists.
        let read = 2 * limit + u32::from(paged);
        let (mut rows, rev) = self
            .db
            .read(move |tx| {
                let filters = run_index::Filters {
                    project: p.project_id.as_deref(),
                    agent: p.agent_id.as_deref(),
                    definition: p.def_id.as_deref(),
                };
                let after = after.as_ref().map(|(at, id)| (*at, id.as_str()));
                Ok((
                    run_index::list(tx, filters, after, read)?,
                    devbox_core::current_rev(tx)?,
                ))
            })
            .await
            .internal("list executions")?;
        let page = limit as usize;
        let mut items = Vec::new();
        let mut looked = 0;
        for row in rows.iter_mut().take(2 * page) {
            if items.len() == page {
                break;
            }
            looked += 1;
            items.extend(row.run.take().map(|row| row.run));
        }
        // From the sorted columns, so an unreadable row can end a page too.
        let next_cursor = (paged && looked < rows.len()).then(|| {
            let last = &rows[looked - 1];
            RunsCursor::After {
                started_ms: last.started_ms,
                id: last.id.clone(),
                filter,
            }
        });
        let unreadable = looked - items.len();
        if unreadable > 0 {
            tracing::warn!(unreadable, "runs with an unreadable record are not listed");
        }
        Ok(RunsResult {
            rev: rev.to_string(),
            items,
            next_cursor,
        })
    }
}
