use crate::{sources::LineBuffer, *};
use devbox_protocol::Internal;
use std::{
    path::Path,
    pin::Pin,
    process::Stdio,
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt, ReadBuf};
use tokio::process::{Child, Command};
use tokio_util::sync::CancellationToken;

struct Pipe {
    reader: Pin<Box<dyn AsyncRead + Send>>,
    buffer: LineBuffer,
    chunk: Vec<u8>,
    used: usize,
    eof: bool,
    skip: u64,
}
impl Pipe {
    fn new(reader: impl AsyncRead + Send + 'static, skip: u64) -> Self {
        Self {
            reader: Box::pin(reader),
            buffer: LineBuffer::default(),
            chunk: vec![],
            used: 0,
            eof: false,
            skip,
        }
    }
    fn poll_line(&mut self, cx: &mut Context<'_>) -> Poll<std::io::Result<Option<Vec<u8>>>> {
        // Cooperative budget also covers an arbitrarily long unterminated line.
        for _ in 0..32 {
            if self.used < self.chunk.len() {
                let rest = &self.chunk[self.used..];
                let n = rest
                    .iter()
                    .position(|b| *b == b'\n')
                    .map_or(rest.len(), |i| i + 1);
                self.buffer.push(&rest[..n]);
                self.used += n;
                if self.buffer.limit_exceeded() {
                    return Poll::Ready(Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "container log line exceeds limit",
                    )));
                }
                if rest[n - 1] == b'\n' {
                    return Poll::Ready(Ok(Some(self.buffer.take())));
                }
            }
            if self.eof {
                return Poll::Ready(Ok((!self.buffer.is_empty()).then(|| self.buffer.take())));
            }
            let mut bytes = [0; 8192];
            let mut read = ReadBuf::new(&mut bytes);
            match self.reader.as_mut().poll_read(cx, &mut read) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Err(error)) => return Poll::Ready(Err(error)),
                Poll::Ready(Ok(())) => (),
            }
            self.eof = read.filled().is_empty();
            let skip = self.skip.min(read.filled().len() as u64) as usize;
            self.skip -= skip as u64;
            self.chunk.clear();
            self.chunk.extend_from_slice(&read.filled()[skip..]);
            self.used = 0;
        }
        cx.waker().wake_by_ref();
        Poll::Pending
    }
}
/// What a log opened at its tail starts with, before it follows.
const TAIL_LINES: &str = "200";

pub(crate) struct ContainerSource {
    child: Child,
    output: ContainerOutput,
}

pub(crate) struct ContainerOutput {
    source: LogSource,
    pipes: [Pipe; 2],
    heads: [Option<LogLine>; 2],
    closed: CancellationToken,
}
/// Pin a typed name or short ID before reading any lines. The lookup has no
/// container side effects and its diagnostics are never part of a log.
pub(crate) async fn pin(program: &Path, id: &str, cancel: &CancellationToken) -> R<LogSource> {
    if id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(LogSource::Container { id: id.into() });
    }
    let unavailable = || devbox_protocol::Fail::Domain(ObserveError::SourceUnavailable);
    let mut child = Command::new(program)
        .args(["inspect", "--type", "container", "--format", "{{.Id}}", id])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| unavailable())?;
    let mut out = child.stdout.take().expect("piped id").take(67);
    let read = async {
        let mut buf = Vec::new();
        out.read_to_end(&mut buf).await.map_err(|_| unavailable())?;
        let text = std::str::from_utf8(&buf).map_err(|_| unavailable())?;
        let id = text.strip_suffix('\n').unwrap_or(text);
        if id.len() != 64
            || !id.bytes().all(|b| b.is_ascii_hexdigit())
            || !wait_group(&mut child)
                .await
                .map_err(|_| unavailable())?
                .success()
        {
            return Err(unavailable());
        }
        Ok(LogSource::Container { id: id.into() })
    };
    let result = tokio::select! {
        _=cancel.cancelled()=>Err(unavailable()),
        _=tokio::time::sleep(std::time::Duration::from_secs(3))=>Err(unavailable()),
        result=read=>result,
    };
    if result.is_err() {
        stop(&mut child).await;
    }
    result
}

impl ContainerSource {
    pub(crate) fn open(
        program: &Path,
        source: &LogSource,
        follow: bool,
        tail: bool,
        offset: u64,
    ) -> R<Self> {
        let LogSource::Container { id } = source else {
            return Err(ObserveError::InvalidInput.into());
        };
        let mut command = Command::new(program);
        command.args(["logs", "--timestamps"]);
        if follow {
            command.arg("--follow");
        }
        if tail {
            command.args(["--tail", TAIL_LINES]);
        }
        let mut child = command
            .arg(id)
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|_| ObserveError::SourceUnavailable)?;
        let out = child.stdout.take().expect("piped docker stdout");
        let err = child.stderr.take().expect("piped docker stderr");
        Ok(Self {
            child,
            output: ContainerOutput {
                source: source.clone(),
                pipes: [Pipe::new(out, offset), Pipe::new(err, offset)],
                heads: [None, None],
                closed: CancellationToken::new(),
            },
        })
    }

    /// The pipes can still contain records after the process exits. Reap the
    /// child independently of the reader without dropping either pipe.
    pub(crate) fn into_live(self) -> (ContainerOutput, impl Future<Output = ()>) {
        let Self { mut child, output } = self;
        let closed = output.closed.clone();
        let reap = async move {
            tokio::select! {
                _ = wait_group(&mut child) => (),
                _ = closed.cancelled() => stop(&mut child).await,
            }
        };
        (output, reap)
    }
}

impl ContainerOutput {
    pub(crate) fn done(&self) -> bool {
        self.closed.is_cancelled()
    }

    pub(crate) fn close(&self) {
        self.closed.cancel();
    }

    pub(crate) fn poll_next(&mut self, cx: &mut Context<'_>) -> Poll<R<Option<LogLine>>> {
        let mut ended = 0;
        for i in 0..2 {
            if self.heads[i].is_some() {
                continue;
            }
            match self.pipes[i].poll_line(cx) {
                Poll::Ready(Ok(Some(bytes))) => {
                    // Docker multiplexes container stderr and CLI diagnostics onto
                    // the same pipe. Only framed --timestamps records are log data.
                    if i == 1
                        && !bytes
                            .split(|b| *b == b' ')
                            .next()
                            .and_then(|ts| std::str::from_utf8(ts).ok())
                            .is_some_and(|ts| chrono::DateTime::parse_from_rfc3339(ts).is_ok())
                    {
                        cx.waker().wake_by_ref();
                        continue;
                    }
                    self.heads[i] = Some(crate::logs::parse(
                        &self.source,
                        &bytes,
                        if i == 0 {
                            LogStream::Stdout
                        } else {
                            LogStream::Stderr
                        },
                    ))
                }
                Poll::Ready(Ok(None)) => ended += 1,
                Poll::Ready(Err(error)) if error.kind() == std::io::ErrorKind::InvalidData => {
                    return Poll::Ready(Err(ObserveError::LimitExceeded.into()));
                }
                Poll::Ready(Err(error)) => {
                    return Poll::Ready(Err(devbox_protocol::Fail::Internal(format!(
                        "read container log: {error}"
                    ))));
                }
                Poll::Pending => (),
            }
        }
        if let Some(index) = crate::logs::oldest_head(&self.heads) {
            return Poll::Ready(Ok(self.heads[index].take()));
        }
        if ended == 2 {
            self.close();
            Poll::Ready(Ok(None))
        } else {
            Poll::Pending
        }
    }
}

/// Observe exit without reaping. The group can still have helpers holding
/// either pipe, and the unreaped leader prevents reuse of its process ID.
async fn wait_group(child: &mut Child) -> std::io::Result<std::process::ExitStatus> {
    use nix::{
        sys::wait::{Id, WaitPidFlag, WaitStatus, waitid},
        unistd::Pid,
    };
    use tokio::signal::unix::{SignalKind, signal};
    let Some(pid) = child
        .id()
        .and_then(|id| i32::try_from(id).ok())
        .filter(|pid| *pid > 0)
    else {
        return child.wait().await;
    };
    // Subscribe before the first check so an exit between checks is visible.
    let mut changes = signal(SignalKind::child()).ok();
    let flags = WaitPidFlag::WEXITED | WaitPidFlag::WNOWAIT | WaitPidFlag::WNOHANG;
    loop {
        match waitid(Id::Pid(Pid::from_raw(pid)), flags) {
            Ok(WaitStatus::StillAlive) => (),
            Ok(_) => {
                kill_group(child);
                break;
            }
            Err(nix::errno::Errno::EINTR) => continue,
            Err(_) => break,
        }
        if let Some(stream) = &mut changes {
            if stream.recv().await.is_none() {
                changes = None;
            }
        } else {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    }
    child.wait().await
}

fn kill_group(child: &Child) {
    // The direct child is the group leader. Once reaped its PID can be reused.
    if let Some(pid) = child
        .id()
        .and_then(|id| i32::try_from(id).ok())
        .filter(|id| *id > 0)
    {
        use nix::{
            sys::signal::{Signal, killpg},
            unistd::Pid,
        };
        let _ = killpg(Pid::from_raw(pid), Signal::SIGKILL);
    }
}
async fn stop(child: &mut Child) {
    kill_group(child);
    let _ = child.start_kill();
    let _ = child.wait().await;
}

impl ContainerSource {
    pub(crate) async fn snapshot(
        mut self,
        cancel: CancellationToken,
    ) -> R<[tempfile::NamedTempFile; 2]> {
        let result = async {
            let temp = [
                tempfile::NamedTempFile::new().internal("create container stdout snapshot")?,
                tempfile::NamedTempFile::new().internal("create container stderr snapshot")?,
            ];
            let mut files = [
                tokio::fs::File::from_std(temp[0].reopen().internal("open container snapshot")?),
                tokio::fs::File::from_std(temp[1].reopen().internal("open container snapshot")?),
            ];
            let mut bytes = 0usize;
            let exit = wait_group(&mut self.child);
            tokio::pin!(exit);
            let mut status = None;
            loop {
                let line = tokio::select! {
                    _ = cancel.cancelled() => return Err(ObserveError::SourceUnavailable.into()),
                    done = &mut exit, if status.is_none() => {
                        status=Some(done.internal("wait container logs")?);
                        continue;
                    },
                    line = std::future::poll_fn(|cx| self.output.poll_next(cx)) => line?,
                };
                let Some(line) = line else {
                    break;
                };
                let i = usize::from(line.stream == LogStream::Stderr);
                let stream = match line.stream {
                    LogStream::Stdout => "o",
                    LogStream::Stderr => "e",
                    LogStream::System => "s",
                };
                let line = format!("{}\t{}\t{}\n", line.ts, stream, line.text);
                bytes += line.len();
                if bytes > 64 * 1024 * 1024 {
                    return Err(ObserveError::LimitExceeded.into());
                }
                files[i]
                    .write_all(line.as_bytes())
                    .await
                    .internal("write container snapshot")?;
            }
            let status = match status {
                Some(status) => status,
                None => tokio::select! {
                    _ = cancel.cancelled() => return Err(ObserveError::SourceUnavailable.into()),
                    status = &mut exit => status.internal("wait container logs")?,
                },
            };
            if !status.success() {
                return Err(ObserveError::SourceUnavailable.into());
            }
            for file in &mut files {
                file.flush().await.internal("flush container snapshot")?;
            }
            Ok(temp)
        }
        .await;
        stop(&mut self.child).await;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[tokio::test]
    async fn pipe_truncates_long_line_and_errors_invalid_data_past_discard_cap() {
        let mut long = vec![b'a'; MAX_LINE + 128];
        long.push(b'\n');
        let mut pipe = Pipe::new(Cursor::new(long), 0);
        let line = std::future::poll_fn(|cx| pipe.poll_line(cx))
            .await
            .expect("truncated line")
            .expect("present");
        assert!(line.ends_with(b" [log line truncated]"));

        // Verify limit_exceeded produces InvalidData (mapped to ObserveError::LimitExceeded).
        let huge = tokio::io::repeat(b'b');
        let mut pipe = Pipe::new(huge, 0);
        let err = std::future::poll_fn(|cx| pipe.poll_line(cx))
            .await
            .expect_err("must hit discard cap");
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    }
}
