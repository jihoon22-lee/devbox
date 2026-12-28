use crate::{problems::ProblemParser, sources::FileSource, *};
use devbox_protocol::Internal;
use std::{future::Future, sync::atomic::Ordering};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FileStamp {
    id: String,
    len: u64,
    modified: Option<std::time::SystemTime>,
}
pub(crate) enum Scanned {
    Complete(FileStamp),
    // Resume at offset zero when capacity returns, including lines appended
    // while full. This is never evidence that a file was completely read.
    Limited,
}
async fn stamp(path: &std::path::Path) -> Option<FileStamp> {
    let meta = tokio::fs::metadata(path).await.ok()?;
    Some(FileStamp {
        id: crate::sources::identity(&meta),
        len: meta.len(),
        modified: meta.modified().ok(),
    })
}
pub(crate) struct ProblemReader {
    pub(crate) run: ProblemRun,
    file: FileSource,
    stdout: ProblemParser,
    stderr: ProblemParser,
    active: bool,
}
/// The batch owns its advanced reader until commit. Cancellation or an obsolete
/// invocation drops it, so a later read replays instead of losing diagnostics.
#[derive(Default)]
pub struct ProblemBatch {
    pub problems: Vec<Problem>,
    pub overflow: bool,
    reader: Option<ProblemReader>,
}
impl ObserveService {
    /// Serialize metadata resolution, scanning and validation using
    /// problem_refresh_lock; a changed durable attempt discards the batch.
    pub async fn read_problem_batch(&self, run: &ProblemRun) -> R<ProblemBatch> {
        let tracked = self.has_problem_source(&run.run_id);
        if tracked {
            let current = stamp(&run.path).await;
            let state = self.problems.state.lock().expect("problem state");
            if state.sources.get(&run.run_id) == Some(run)
                && let Some(seen) = state.completed.get(&run.run_id)
                && match seen {
                    Scanned::Complete(saved) => current.as_ref() == Some(saved),
                    Scanned::Limited => state.remaining(&run.project_id) == 0,
                }
            {
                return Ok(ProblemBatch::default());
            }
        }
        self.problems
            .state
            .lock()
            .expect("problem state")
            .completed
            .remove(&run.run_id);
        let previous = self
            .problems
            .readers
            .lock()
            .await
            .remove(&run.run_id)
            .filter(|r| tracked && r.run == *run);
        let mut reader = if let Some(reader) = previous {
            reader
        } else {
            if !tokio::fs::try_exists(&run.path)
                .await
                .internal("check run problem log")?
            {
                return Ok(ProblemBatch::default());
            }
            let file = FileSource::open(
                &ResolvedSource {
                    source: LogSource::Run {
                        attempt_id: None,
                        run_id: run.run_id.clone(),
                    },
                    path: Some(run.path.clone()),
                },
                &[],
                &LogFrom::Offset { offset: 0 },
            )
            .await?;
            ProblemReader {
                run: run.clone(),
                file,
                stdout: ProblemParser::default(),
                stderr: ProblemParser::default(),
                active: false,
            }
        };
        let old_identity = reader.file.file_identity().to_owned();
        let old_offset = reader.file.offset;
        reader.file.refresh_diagnostics().await?;
        if reader.file.file_identity() != old_identity || reader.file.offset < old_offset {
            reader.active = false;
            reader.stdout = ProblemParser::default();
            reader.stderr = ProblemParser::default();
        }
        let mut batch = ProblemBatch::default();
        let start = reader.file.bytes_read;
        while let Some(line) = reader.file.next_complete().await? {
            // A writer cannot keep an RPC scanning forever. Owned logs rotate at 64MiB.
            if reader.file.bytes_read - start > 68 * 1024 * 1024 {
                return Err(ObserveError::LimitExceeded.into());
            }
            if line.stream == LogStream::System {
                if let Some(attempt) = devbox_core::run_log::parse_attempt_marker(&line.text) {
                    reader.active = run.attempt_id.as_deref() == Some(attempt);
                    reader.stdout = ProblemParser::default();
                    reader.stderr = ProblemParser::default();
                }
            } else if reader.active {
                let parser = if line.stream == LogStream::Stderr {
                    &mut reader.stderr
                } else {
                    &mut reader.stdout
                };
                if let Some(problem) = parser.push_source(&line.text, run)
                    && !batch.problems.contains(&problem)
                {
                    if batch.problems.len() < crate::problem_store::MAX_PROBLEMS {
                        batch.problems.push(problem);
                    } else {
                        batch.overflow = true;
                    }
                }
            }
            tokio::task::yield_now().await;
        }
        batch.reader = Some(reader);
        Ok(batch)
    }
    pub async fn commit_problem_batch(
        &self,
        run: ProblemRun,
        batch: ProblemBatch,
        live: bool,
        hub: &devbox_core::Hub,
    ) -> R<()> {
        let complete =
            self.record_problem_batch(run.clone(), batch.problems, batch.overflow, live, hub)?;
        if let Some(reader) = batch.reader {
            if live && complete {
                // Keep a reader only when its offset covers accepted rows.
                let mut readers = self.problems.readers.lock().await;
                if readers.len() < crate::problem_store::MAX_LIVE_READERS {
                    readers.insert(run.run_id.clone(), reader);
                    return Ok(());
                }
            }
            let seen = if !complete {
                // A partial last line or a concurrent append must not cause
                // repeated full-file scans when no rows can be accepted.
                Scanned::Limited
            } else if let Some(stamp) = stamp(&run.path).await
                && !reader.file.has_pending_line()
                && stamp.id == reader.file.file_identity()
                && stamp.len == reader.file.offset
            {
                Scanned::Complete(stamp)
            } else {
                return Ok(());
            };
            let mut state = self.problems.state.lock().expect("problem state");
            if state.sources.get(&run.run_id) == Some(&run) {
                state.completed.insert(run.run_id, seen);
            }
        }
        Ok(())
    }
    pub async fn discard_problem_reader(&self, id: &str) {
        self.problems.readers.lock().await.remove(id);
        self.problems
            .state
            .lock()
            .expect("problem state")
            .completed
            .remove(id);
    }
    /// Registration and selection are a single LRU update. Only eviction
    /// can invalidate an in-flight batch, so only that case waits for a scan.
    pub async fn register_problem_project(
        &self,
        project: &str,
        selected: Option<&str>,
    ) -> Option<String> {
        {
            let mut state = self.problems.state.lock().expect("problem state");
            if !state.needs_eviction(project) {
                let evicted = state.register(project, selected);
                self.problems.wake.notify_one();
                return evicted;
            }
        }
        let _guard = self.problem_refresh_lock().await;
        self.register_problem_project_locked(project, selected)
            .await
    }
    /// Caller holds the refresh gate. Recheck the LRU after waiting and
    /// acquire readers before changing state so cancellation leaves no gap.
    pub async fn register_problem_project_locked(
        &self,
        project: &str,
        selected: Option<&str>,
    ) -> Option<String> {
        let mut readers = self.problems.readers.lock().await;
        let mut state = self.problems.state.lock().expect("problem state");
        let evicted = state.register(project, selected);
        if let Some(id) = &evicted {
            readers.retain(|_, reader| &reader.run.project_id != id);
        }
        self.problems.wake.notify_one();
        evicted
    }
    pub fn start_problem_watch(&self, task: impl Future<Output = ()> + Send + 'static) -> bool {
        struct WatchingGuard(std::sync::Arc<std::sync::atomic::AtomicBool>);
        impl Drop for WatchingGuard {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Release);
            }
        }
        if self.problems.watching.swap(true, Ordering::AcqRel) {
            return false;
        }
        let guard = WatchingGuard(self.problems.watching.clone());
        self.tasks.spawn(async move {
            let _guard = guard;
            task.await;
        });
        true
    }
    pub async fn problem_wake(&self) {
        self.problems.wake.notified().await
    }
    pub fn cancellation(&self) -> tokio_util::sync::CancellationToken {
        self.cancel.clone()
    }
}
