use crate::{R, RuntimeService, run_index};
use devbox_protocol::Internal;

/// Live execution identity for observers, independent of paginated history queries.
#[derive(Debug, Clone)]
pub struct LiveUnitRun {
    pub unit: String,
    pub run_id: String,
    pub project_id: Option<String>,
    pub def_id: String,
}
impl RuntimeService {
    pub async fn live_unit_runs(&self) -> R<Vec<LiveUnitRun>> {
        let paths = self.execution()?.paths.clone();
        self.db
            .read(move |tx| {
                tx.prepare(run_index::LIVE_UNIT_RUNS)?
                    .query_map([], |row| {
                        let run_id: String = row.get(1)?;
                        let (Ok(unit), Ok(def_id)) = (row.get::<_, String>(0), row.get(3)) else {
                            tracing::warn!(%run_id, unreadable=1,"unreadable run unit skipped");
                            return Ok(None);
                        };
                        if crate::exit_record::validate_identity(&run_id).is_err()
                            || crate::launch::unit_name(&run_id, &paths) != unit
                        {
                            tracing::warn!(%run_id, "mismatched run unit skipped");
                            return Ok(None);
                        }
                        Ok(Some(LiveUnitRun {
                            unit,
                            run_id,
                            project_id: row.get(2)?,
                            def_id,
                        }))
                    })?
                    .filter_map(Result::transpose)
                    .collect()
            })
            .await
            .internal("read live execution units")
    }
}

pub(crate) fn snapshot(tx: &rusqlite::Transaction<'_>) -> rusqlite::Result<crate::RunSummary> {
    let (active, active_services) =
        tx.query_row(run_index::SUMMARY, [], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(crate::RunSummary {
        rev: devbox_core::current_rev(tx)?.to_string(),
        active,
        active_services,
        storage: None,
    })
}

impl RuntimeService {
    pub async fn summary(&self, query: crate::RunSummaryQuery) -> R<crate::RunSummary> {
        if query.storage {
            return self
                .measure_storage(self.execution()?.paths.data_dir.join("runs"))
                .await;
        }
        self.db
            .read(snapshot)
            .await
            .internal("read live execution summary")
    }
}
#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn summary_reports_zero_services_without_live_runs() {
        let f = crate::service_tests::Fixture::new().await;
        let summary = f
            .runs
            .summary(crate::RunSummaryQuery::default())
            .await
            .expect("summary");
        assert_eq!((summary.active, summary.active_services), (0, 0));
    }

    #[tokio::test]
    async fn summary_counts_all_live_runs_beyond_recent_history_at_one_revision() {
        let f = crate::service_tests::Fixture::new().await;
        let other_path = f.root.path().join("other");
        std::fs::create_dir(&other_path).expect("fixture result");
        let other = f
            .projects
            .add(devbox_projects::AddProject {
                path: other_path.display().to_string(),
            })
            .await
            .expect("fixture result")
            .id;
        let project = f.project.clone();
        let (_, rev) = f.db.write(move |tx| {
            for n in 0..303 {
                let state = match n { 0 => "starting", 1 => "running", 2 => "restarting", _ => "exited" };
                let kind = if n % 2 == 0 { "service" } else { "task" };
                let body = serde_json::json!({"run":{"state":state,"kind":kind,"defId":"same-definition"}}).to_string();
                tx.execute("INSERT INTO runtime_runs(id,owner,project_id,started_ms,body) VALUES(?1,'project:'||?2,?2,?3,?4)", (format!("summary-{n}"), if n == 2 {&other} else {&project}, n, body))?;
            }
            Ok(())
        }).await.expect("fixture result");
        let summary = f
            .runs
            .summary(crate::RunSummaryQuery::default())
            .await
            .expect("fixture result");
        assert_eq!(summary.active, 3);
        assert_eq!(
            serde_json::to_value(&summary).expect("summary json")["activeServices"],
            2
        );
        assert_eq!(summary.rev, rev.to_string());
    }
}
