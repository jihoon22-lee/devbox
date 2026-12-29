//! Opt-in measurements. No background walks, file contents or retention changes.
use crate::{R, RunStorage, RunSummary, RuntimeService, exit_record, unit_lookup};
use devbox_protocol::Internal;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::RwLock;
use tokio_util::sync::CancellationToken;

type Last = Option<(Instant, RunSummary)>;
#[derive(Default)]
pub(crate) struct Meter(Arc<RwLock<Last>>);

const WALK_BUDGET: Duration = Duration::from_secs(3);

fn logs(path: &Path, usage: &mut RunStorage, mut cancelled: impl FnMut(&RunStorage) -> bool) {
    if cancelled(usage) {
        return;
    }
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
        if cancelled(usage) {
            return;
        }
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
    /// Samples can run together. Each excludes history counts and log walks.
    pub async fn sample_process<T>(&self, sample: impl Future<Output = T>) -> T {
        let _guard = self.storage.0.read().await;
        sample.await
    }

    pub(crate) async fn measure_storage(&self, path: PathBuf) -> R<RunSummary> {
        self.measure_with(move |usage, cancel| logs(&path, usage, |_| cancel.is_cancelled()))
            .await
    }

    async fn measure_with(
        &self,
        scan: impl FnOnce(&mut RunStorage, &CancellationToken) + Send + 'static,
    ) -> R<RunSummary> {
        // Each service has one run directory. Concurrent windows share a
        // completed scan, while an explicit later sample always reads again.
        let requested = Instant::now();
        let last = self.storage.0.clone().write_owned().await;
        if let Some((at, value)) = last.as_ref()
            && *at > requested
        {
            return Ok(value.clone());
        }
        // Keep the permit inside the blocking read even if its caller leaves.
        // All database values describe one revision. Never hold a transaction
        // open while walking a directory that can be changing independently.
        let (last, mut summary, rows, record_bytes) = self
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
        // A detached blocking task keeps the permit until it stops. Only a
        // caller that is still waiting can publish the completed measurement.
        let cancel = CancellationToken::new();
        let _cancel_on_drop = cancel.clone().drop_guard();
        let (mut last, usage) = tokio::task::spawn_blocking(move || {
            let mut usage = RunStorage {
                rows,
                record_bytes,
                ..Default::default()
            };
            scan(&mut usage, &cancel);
            (last, usage)
        })
        .await
        .internal("measure execution logs")?;
        summary.storage = Some(usage);
        *last = Some((Instant::now(), summary.clone()));
        Ok(summary)
    }
}

#[cfg(test)]
#[tokio::test]
async fn process_samples_can_overlap_but_exclude_storage_until_cancelled() {
    let f = crate::service_tests::Fixture::new().await;
    let mut first = Box::pin(f.runs.sample_process(std::future::pending::<()>()));
    tokio::select! {
        biased;
        () = &mut first => unreachable!(),
        () = f.runs.sample_process(async {}) => {}
        () = std::future::ready(()) => panic!("another window should be able to sample"),
    }
    assert!(f.runs.storage.0.try_write().is_err(), "storage must wait");
    drop(first);
    f.runs
        .measure_storage(f.root.path().join("runs"))
        .await
        .expect("storage resumes after cancellation");
}

#[cfg(test)]
#[test]
fn process_sample_waits_for_a_dropped_storage_requests_database_read() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(1)
        .build()
        .expect("runtime");
    runtime.block_on(async {
        let f = crate::service_tests::Fixture::new().await;
        // Hold the sole blocking worker so the dropped request leaves Db::read queued.
        let (release, wait) = std::sync::mpsc::channel();
        let barrier = tokio::task::spawn_blocking(move || wait.recv().expect("released"));
        tokio::select! {
            biased;
            _ = f.runs.measure_storage(f.root.path().join("runs")) => panic!("read is queued"),
            () = std::future::ready(()) => {}
        }
        let mut sample = std::pin::pin!(f.runs.sample_process(async {}));
        let blocked = tokio::select! {
            biased;
            () = &mut sample => false,
            () = std::future::ready(()) => true,
        };
        release.send(()).expect("release");
        barrier.await.expect("barrier");
        assert!(blocked, "sample started before the detached database read");
        sample.await;
    });
}

#[cfg(test)]
#[test]
fn cancelled_log_walk_skips_even_the_directory_probe() {
    let file = tempfile::NamedTempFile::new().expect("owned file");
    let mut usage = RunStorage::default();
    logs(file.path(), &mut usage, |_| true);
    assert!(
        !usage.partial,
        "probing a regular file would mark it partial"
    );
}

#[cfg(test)]
#[tokio::test]
async fn dropped_storage_request_stops_log_walk_without_caching_partial_usage() {
    use tokio::sync::oneshot;

    let f = crate::service_tests::Fixture::new().await;
    let runs = f.root.path().join("runs");
    fs::create_dir(&runs).expect("runs");
    for name in ["one.log", "two.log"] {
        fs::write(runs.join(name), "data").expect("owned log");
    }
    let path = runs.clone();
    let (paused, waiting) = oneshot::channel();
    let (release, resume) = std::sync::mpsc::channel();
    let (report, mut observed) = oneshot::channel();
    let request = f.runs.measure_with(move |usage, cancel| {
        let mut paused = Some(paused);
        logs(&path, usage, |progress| {
            if progress.log_files == 1
                && let Some(paused) = paused.take()
            {
                paused.send(()).expect("signal first log");
                resume.recv().expect("release walk");
            }
            cancel.is_cancelled()
        });
        report.send(*usage).expect("report walk");
    });

    // Drop the RPC while the blocking worker still owns the permit.
    tokio::select! {
        _ = request => panic!("walk completed without checking cancellation between logs"),
        ready = waiting => ready.expect("paused between logs"),
    }
    assert!(f.runs.storage.0.try_read().is_err());

    // The CPU sample must not start until the detached worker has reported its result.
    let (stopped, (), next, ()) = tokio::join!(biased;
        f.runs.sample_process(async { observed.try_recv() }),
        async { assert!(f.runs.storage.0.read().await.is_none()) },
        f.runs.measure_storage(runs),
        async { release.send(()).expect("resume walk") },
    );
    let stopped = stopped.expect("walk completed before sampling");
    assert_eq!((stopped.log_files, stopped.partial), (1, false));
    let next = next.expect("fresh sample").storage.expect("logs");
    assert_eq!((next.log_files, next.partial), (2, false));
}
