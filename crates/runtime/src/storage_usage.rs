//! Opt-in measurements. No background walks, file contents or retention changes.
use crate::{R, RunStorage, RunSummary, RuntimeService, exit_record, unit_lookup};
use devbox_protocol::Internal;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

type Last = Option<(Instant, RunSummary)>;
#[derive(Default)]
pub(crate) struct Meter(Arc<Mutex<Last>>);

const WALK_BUDGET: Duration = Duration::from_secs(3);

fn logs(path: &Path, usage: &mut RunStorage) {
    let start = Instant::now();
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Ok(meta) if meta.file_type().is_dir() => {}
        _ => {
            usage.partial = true;
            return;
        }
    }
    let Ok(files) = fs::read_dir(path) else {
        usage.partial = true;
        return;
    };
    for file in files {
        if start.elapsed() >= WALK_BUDGET {
            usage.partial = true;
            break;
        }
        let Ok(file) = file else {
            usage.partial = true;
            continue;
        };
        let name = file.file_name();
        let Some(id) = name.to_str().and_then(|name| name.strip_suffix(".log")) else {
            continue;
        };
        if exit_record::validate_identity(id).is_err() {
            continue;
        }
        match file.metadata() {
            Ok(meta) if meta.is_file() => {
                usage.log_files += 1;
                usage.log_bytes = usage.log_bytes.saturating_add(meta.len());
            }
            Ok(_) => {}
            Err(_) => usage.partial = true,
        }
    }
}

impl RuntimeService {
    pub(crate) async fn measure_storage(&self, path: PathBuf) -> R<RunSummary> {
        // Each service has one run directory. Concurrent windows share a
        // completed scan, while an explicit later sample always reads again.
        let requested = Instant::now();
        let last = self.storage.0.clone().lock_owned().await;
        if let Some((at, value)) = last.as_ref()
            && *at > requested
        {
            return Ok(value.clone());
        }
        // Keep the permit inside the blocking read even if its caller leaves.
        // All database values describe one revision. Never hold a transaction
        // open while walking a directory that can be changing independently.
        let (mut last, mut summary, rows, record_bytes) = self
            .db
            .read(move |tx| {
                let summary = unit_lookup::snapshot(tx)?;
                let (rows, record_bytes) = tx.query_row(
                    "SELECT count(*),ifnull(sum(octet_length(body)),0) FROM runtime_runs",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?;
                Ok((last, summary, rows, record_bytes))
            })
            .await
            .internal("measure execution history")?;
        tokio::task::spawn_blocking(move || {
            let mut usage = RunStorage {
                rows,
                record_bytes,
                ..Default::default()
            };
            logs(&path, &mut usage);
            summary.storage = Some(usage);
            *last = Some((Instant::now(), summary.clone()));
            summary
        })
        .await
        .internal("measure execution logs")
    }
}
