use crate::*;
use devbox_protocol::Internal;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunLogMetadata {
    pub run_id: String,
    pub project_id: Option<String>,
    pub attempt_id: Option<String>,
    pub started_ms: u64,
    pub path: PathBuf,
    pub source_cwd: Option<PathBuf>,
    pub windows_directory: Option<String>,
    pub live: bool,
}
pub struct RunLogPage {
    pub items: Vec<RunLogMetadata>,
    pub truncated: bool,
}
impl RuntimeService {
    /// Bounded observation history; no SQL or runtime storage layout escapes to observe.
    pub async fn problem_runs(&self, project_id: &str) -> R<RunLogPage> {
        let owner = RunOwner::Project {
            id: project_id.to_owned(),
        };
        let mut runs = self
            .db
            .read(move |tx| crate::run_store::problem_history(tx, &owner))
            .await
            .internal("read problem run metadata")?;
        let truncated = runs.len() > 128;
        runs.truncate(128);
        // Live invocations never disappear behind the completed-history page.
        let live = self.live_unit_runs().await?;
        for row in live
            .into_iter()
            .filter(|r| r.project_id.as_deref() == Some(project_id))
        {
            if !runs.iter().any(|r| r.run.id == row.run_id) {
                runs.push(self.stored(&row.run_id).await?);
            }
        }
        let mut items = Vec::with_capacity(runs.len());
        for run in runs {
            items.push(self.log_metadata(run)?);
        }
        Ok(RunLogPage { items, truncated })
    }
    pub async fn run_log_metadata(&self, id: &str) -> R<RunLogMetadata> {
        self.log_metadata(self.stored(id).await?)
    }
    fn log_metadata(&self, stored: crate::run_store::StoredRun) -> R<RunLogMetadata> {
        let run = stored.run;
        let store = crate::exit_record::ExitStore::new(
            &self.execution()?.paths.data_dir.join("runs"),
            &run.id,
        )
        .internal("resolve observed invocation")?;
        // Durable wrapper identity is authoritative, even before runtime reconciliation.
        let attempt_id = if run.state == RunState::Starting && run.attempt_id.is_none() {
            // Manual restart stores the new generation before the wrapper replaces
            // its durable attempt file. Never attach the previous file to it.
            None
        } else {
            store
                .current_attempt()
                .internal("read observed invocation")?
        };
        Ok(RunLogMetadata {
            source_cwd: stored.source_cwd.map(PathBuf::from),
            windows_directory: run.windows.as_ref().map(|w| w.directory.clone()),
            run_id: run.id,
            project_id: run.project_id,
            attempt_id,
            started_ms: run.started_ms,
            path: store.log_path(),
            live: run.state.is_live(),
        })
    }
}

/// Original resolved working directory, retained across definition edits.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct RunLocationContext {
    pub project_id: Option<String>,
    pub cwd: Option<String>,
    pub windows: Option<WindowsRun>,
}
impl RuntimeService {
    pub async fn attempt_location(&self, id: &str, attempt: Option<&str>) -> R<RunLocationContext> {
        let _guard = self.run_lock(id).await;
        let current = self.location_context(id).await?;
        let store = exit_record::ExitStore::new(&self.execution()?.paths.data_dir.join("runs"), id)
            .internal("resolve run location")?;
        let attempt = attempt.map(str::to_owned);
        let original = tokio::task::spawn_blocking(move || store.location(attempt.as_deref()))
            .await
            .internal("join location read")?
            .internal("read run location")?;
        match original {
            Some(location) if location.project_id != current.project_id => {
                Err(RuntimeError::OwnerConflict.into())
            }
            other => Ok(other.unwrap_or(current)),
        }
    }
    pub async fn location_context(&self, id: &str) -> R<RunLocationContext> {
        let value = self.stored(id).await?;
        Ok(RunLocationContext {
            project_id: value.run.project_id,
            cwd: value.source_cwd,
            windows: value.run.windows,
        })
    }
}
