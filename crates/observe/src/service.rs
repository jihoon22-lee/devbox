use crate::{container::ContainerSource, logs::Filter, sources::FileSource, *};
use devbox_protocol::{Ctx, Internal, StreamOpened, frame::MAX_STREAM_CHUNK, stream::StreamTx};
use notify::{RecursiveMode, Watcher};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    task::Poll,
    time::{Duration, Instant},
};
use tokio_util::{sync::CancellationToken, task::TaskTracker};

pub struct ObserveService {
    pub(crate) docker: PathBuf,
    pub(crate) systemctl: PathBuf,
    pub(crate) proc: ProcFs,
    pub(crate) host_slots: Arc<tokio::sync::Semaphore>,
    pub(crate) process_sampler: Arc<std::sync::Mutex<crate::processes::ProcessSampler>>,
    pub(crate) task_history: tokio::sync::Mutex<crate::task_resources::History>,
    pub(crate) cancel: CancellationToken,
    pub(crate) problems: crate::problem_store::ProblemCollection,
    pub(crate) tasks: TaskTracker,
    /// Counts actual file bytes read, useful for bounded-prefetch diagnostics/tests.
    read_bytes: Arc<AtomicU64>,
}
impl Default for ObserveService {
    fn default() -> Self {
        Self::new("docker".into())
    }
}
impl ObserveService {
    pub fn new(docker: PathBuf) -> Self {
        Self {
            docker,
            systemctl: "systemctl".into(),
            proc: ProcFs::default(),
            host_slots: Arc::new(tokio::sync::Semaphore::new(2)),
            process_sampler: Arc::default(),
            task_history: Default::default(),
            cancel: CancellationToken::new(),
            problems: Default::default(),
            tasks: TaskTracker::new(),
            read_bytes: Arc::default(),
        }
    }
    pub fn file_bytes_read(&self) -> u64 {
        self.read_bytes.load(Ordering::Relaxed)
    }
    pub async fn shutdown(&self) {
        self.cancel.cancel();
        self.tasks.close();
        self.tasks.wait().await;
    }
    pub async fn open(
        &self,
        ctx: Ctx,
        p: OpenLogs,
        resolved: Vec<ResolvedSource>,
        roots: Vec<PathBuf>,
    ) -> R<StreamOpened> {
        validate_sources(&p.sources)?;
        let filter = Filter::new(p.filter.unwrap_or_default())?;
        if resolved.iter().map(|s| &s.source).ne(p.sources.iter()) {
            return Err(ObserveError::InvalidInput.into());
        }
        let mut files = vec![];
        // Validate file paths before any subprocess/stream side effects.
        for (i, source) in resolved.iter().enumerate() {
            if !matches!(source.source, LogSource::Container { .. }) {
                files.push((i, FileSource::open(source, &roots, &p.from).await?));
            }
        }
        let mut sources = p.sources;
        for source in &mut sources {
            if let LogSource::Container { id } = source {
                let docker = self.docker.clone();
                let id = id.clone();
                let cancel = ctx.cancel.child_token();
                let _guard = cancel.clone().drop_guard();
                *source = self
                    .tasks
                    .spawn(async move { crate::container::pin(&docker, &id, &cancel).await })
                    .await
                    .internal("join container lookup")??;
            }
        }
        let (send, mut events) = tokio::sync::mpsc::channel(1);
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                if !event.as_ref().is_ok_and(|e| e.kind.is_access()) {
                    let _ = send.try_send(());
                }
            })
            .internal("watch log sources")?;
        let mut parents = std::collections::HashSet::new();
        sync_watches(&mut watcher, &mut parents, &files)?;
        let ends = ctx
            .open_stream()
            .map_err(|_| ObserveError::StreamUnsupported)?;
        let id = ends.id;
        let stop = self.cancel.clone();
        let closed = ends.tx.closed();
        let docker = self.docker.clone();
        let read_bytes = self.read_bytes.clone();
        // No source is read and no credit is awaited before the RPC returns.
        self.tasks.spawn(async move {
            let mut containers = vec![];
            let mut reapers = vec![];
            let (tail, offset) = match p.from {
                LogFrom::Tail(_) => (true, 0),
                LogFrom::Offset { offset } => (false, offset),
            };
            let started: R<()> = sources.iter().enumerate().try_for_each(|(i, source)| {
                if !matches!(source, LogSource::Container { .. })
                    || stop.is_cancelled() || closed.is_cancelled()
                {
                    return Ok(());
                }
                let child = ContainerSource::open(&docker, source, true, tail, offset)?;
                let (output, reap) = child.into_live();
                containers.push((i, output));
                reapers.push(Box::pin(reap));
                Ok(())
            });
            let result = async {
                started?;
                let mut heads = vec![None; sources.len()];
                let mut refresh = true;
                let mut frames = LogFrames::new(&ends.tx);
                let mut rows = 0;
                loop {
                    if refresh {
                        for (_, file) in &mut files { file.refresh().await?; }
                        sync_watches(&mut watcher, &mut parents, &files)?;
                        refresh = false;
                    }
                    let head = frames.next_head(async {
                        for (i, file) in &mut files {
                            if heads[*i].is_none() {
                                let before = file.bytes_read;
                                let next = file.next().await;
                                read_bytes.fetch_add(file.bytes_read - before, Ordering::Relaxed);
                                heads[*i] = next?;
                            }
                        }
                        // Poll each pipe once to collect the currently available frontier.
                        std::future::poll_fn(|cx| {
                            for (i, source) in &mut containers {
                                if heads[*i].is_none() && !source.done()
                                    && let Poll::Ready(line) = source.poll_next(cx) { heads[*i] = line?; }
                            }
                            Poll::Ready(Ok::<_, devbox_protocol::Fail<ObserveError>>(()))
                        }).await?;
                        Ok(crate::logs::oldest_head(&heads))
                    }).await?;
                    if let Some(i) = head {
                        let line = heads[i].take().expect("selected head");
                        if filter.accepts(&line) {
                            frames.push(&line).await?;
                        }
                        // Keep cancellation responsive even when every row is filtered out.
                        rows += 1;
                        if rows == 32 || line.text.len() >= MAX_STREAM_CHUNK {
                            rows = 0;
                            tokio::task::yield_now().await;
                        }
                        continue;
                    }
                    frames.first = true;
                    if files.is_empty() && containers.iter().all(|(_, c)| c.done()) { return Ok(()); }
                    tokio::select! {
                        _ = events.recv() => refresh = true,
                        result = std::future::poll_fn(|cx| {
                            let mut ready = false;
                            for (i, source) in &mut containers {
                                if !source.done() && let Poll::Ready(line) = source.poll_next(cx) { heads[*i] = line?; ready = true; }
                            }
                            if ready { Poll::Ready(Ok::<_, devbox_protocol::Fail<ObserveError>>(())) } else { Poll::Pending }
                        }) => result?,
                    }
                }
            };
            // Poll at most one waiter per source in this same task. A blocked
            // write must not hold up wait() or cause another read for credit.
            let stream = async {
                tokio::pin!(result);
                std::future::poll_fn(|cx| {
                    let progress = result.as_mut().poll(cx);
                    reapers.retain_mut(|reap| reap.as_mut().poll(cx).is_pending());
                    progress
                }).await
            };
            let outcome: R<()> = tokio::select! {
                _ = stop.cancelled() => Ok(()),
                _ = closed.cancelled() => Ok(()),
                outcome = stream => outcome,
            };
            // Finish even an interrupted kill/wait before dropping the stream.
            for (_, output) in &containers { output.close(); }
            for reap in reapers { reap.await; }
            drop(watcher);
            if let Err(error) = outcome { tracing::debug!(?error, "log stream ended"); }
            ends.tx.finish().await;
        });
        Ok(StreamOpened { stream_id: id })
    }
    pub async fn search(
        &self,
        ctx: Ctx,
        p: SearchLogs,
        sources: Vec<ResolvedSource>,
        roots: Vec<PathBuf>,
    ) -> R<SearchResult> {
        let docker = self.docker.clone();
        let stop = self.cancel.clone();
        let (mut send, recv) = tokio::sync::oneshot::channel();
        self.tasks.spawn(async move {
            let cancel = CancellationToken::new();
            let work = crate::search::search(p, sources, roots, docker, cancel.clone());
            tokio::pin!(work);
            let result = tokio::select! {
                result = &mut work => result,
                _ = stop.cancelled() => { cancel.cancel(); work.await },
                _ = ctx.cancel.cancelled() => { cancel.cancel(); work.await },
                _ = send.closed() => { cancel.cancel(); work.await },
            };
            let _ = send.send(result);
        });
        recv.await.internal("join log search")?
    }
}

impl Drop for ObserveService {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// One bounded batch in the source task. Credit waits stop further reads.
struct LogFrames<'a> {
    tx: &'a StreamTx,
    pending: Vec<u8>,
    since: Instant,
    first: bool,
}

impl<'a> LogFrames<'a> {
    fn new(tx: &'a StreamTx) -> Self {
        Self {
            tx,
            pending: Vec::new(),
            since: Instant::now(),
            first: true,
        }
    }

    async fn push(&mut self, line: &LogLine) -> R<()> {
        let mut bytes = match serde_json::to_vec(line).internal("encode log line") {
            Ok(bytes) => bytes,
            Err(error) => {
                self.flush().await?;
                return Err(error);
            }
        };
        bytes.push(b'\n');
        if self.pending.len() + bytes.len() > MAX_STREAM_CHUNK {
            self.flush().await?;
        }
        if self.first || bytes.len() >= MAX_STREAM_CHUNK {
            self.first = false;
            // StreamTx splits a large record at the frame or credit limit.
            return self
                .tx
                .write(&bytes)
                .await
                .map_err(|_| ObserveError::SourceUnavailable.into());
        }
        if self.pending.is_empty() {
            self.since = Instant::now();
        }
        self.pending.extend_from_slice(&bytes);
        Ok(())
    }

    async fn flush(&mut self) -> R<()> {
        if !self.pending.is_empty() {
            self.tx
                .write(&self.pending)
                .await
                .map_err(|_| ObserveError::SourceUnavailable)?;
            self.pending.clear();
        }
        Ok(())
    }

    async fn next_head(
        &mut self,
        read: impl Future<Output = R<Option<usize>>>,
    ) -> R<Option<usize>> {
        if self.pending.is_empty() {
            return read.await;
        }
        // Batch only immediately available rows. Flush before waiting on I/O,
        // going idle, finishing or reporting an error. Resume the same read.
        tokio::pin!(read);
        let polled = std::future::poll_fn(|cx| Poll::Ready(read.as_mut().poll(cx))).await;
        if !matches!(polled, Poll::Ready(Ok(Some(_))))
            || self.since.elapsed() >= Duration::from_millis(16)
        {
            self.flush().await?;
        }
        match polled {
            Poll::Ready(head) => head,
            Poll::Pending => read.await,
        }
    }
}

fn sync_watches(
    watcher: &mut notify::RecommendedWatcher,
    parents: &mut std::collections::HashSet<PathBuf>,
    files: &[(usize, FileSource)],
) -> R<()> {
    let wanted: std::collections::HashSet<_> = files
        .iter()
        .flat_map(|(_, file)| file.parents().map(PathBuf::from))
        .collect();
    for removed in parents.difference(&wanted) {
        watcher
            .unwatch(removed)
            .internal("unwatch old log parent")?;
    }
    for added in wanted.difference(parents) {
        watcher
            .watch(added, RecursiveMode::NonRecursive)
            .internal("watch log parent")?;
    }
    *parents = wanted;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stream_tests::Open;
    use devbox_protocol::stream::StreamOpener;

    #[tokio::test]
    async fn flushes_before_a_read_waits_and_when_busy_or_failing() {
        let open = Open::new(4096);
        let ends = open.open().expect("stream");
        let mut frames = LogFrames::new(&ends.tx);
        let line = LogLine {
            src: LogSource::Run {
                attempt_id: None,
                run_id: "r".into(),
            },
            ts: "2026-01-01T00:00:00Z".into(),
            stream: LogStream::Stdout,
            text: "한".into(),
        };
        let mut record = serde_json::to_vec(&line).expect("ndjson");
        record.push(b'\n');
        frames.push(&line).await.expect("first");
        frames.push(&line).await.expect("buffered");
        assert_eq!(open.data(), record);

        let next = frames
            .next_head(async {
                tokio::task::yield_now().await;
                assert_eq!(open.data(), record.repeat(2));
                Ok(Some(1))
            })
            .await
            .expect("resume read");
        assert_eq!(next, Some(1));

        frames.push(&line).await.expect("busy");
        frames.since -= Duration::from_millis(16);
        let next = frames
            .next_head(async { Ok(Some(0)) })
            .await
            .expect("ready");
        assert_eq!(next, Some(0));
        assert_eq!(open.data(), record.repeat(3));

        frames.push(&line).await.expect("before error");
        assert!(matches!(
            frames
                .next_head(async { Err(ObserveError::SourceUnavailable.into()) })
                .await,
            Err(devbox_protocol::Fail::Domain(
                ObserveError::SourceUnavailable
            ))
        ));
        assert_eq!(open.data(), record.repeat(4));
    }
}
