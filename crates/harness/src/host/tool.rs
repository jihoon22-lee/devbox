//! The processes a host starts: the preparation commands and the tool, their pipes and groups.

use crate::host::start::{StartFile, ToolCommand};
use crate::wire::{MAX_BODY, Stream};
use rustix::process::{Pid, Signal, kill_process_group};
use std::io;
use std::os::fd::AsFd;
use std::path::PathBuf;
use std::process::{ExitStatus, Stdio};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

/// What systemd and tmux put into an environment, what makes Claude Code carry on by itself with an
/// interrupted turn when a conversation is only opened again, and the folder of the daemon: a tool
/// may take `PWD` for the folder it was started in.
const REMOVED: [&str; 20] = [
    "PWD",
    "INVOCATION_ID",
    "JOURNAL_STREAM",
    "NOTIFY_SOCKET",
    "WATCHDOG_PID",
    "WATCHDOG_USEC",
    "LISTEN_FDS",
    "LISTEN_PID",
    "LISTEN_FDNAMES",
    "MANAGERPID",
    "MANAGERPIDFDID",
    "SYSTEMD_EXEC_PID",
    "MEMORY_PRESSURE_WATCH",
    "MEMORY_PRESSURE_WRITE",
    "RUNTIME_DIRECTORY",
    "STATE_DIRECTORY",
    "TMUX",
    "TMUX_PANE",
    "TMUX_TMPDIR",
    "CLAUDE_CODE_RESUME_INTERRUPTED_TURN",
];
const CHUNK: usize = 64 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum Piece {
    Line(Vec<u8>),
    /// A line over the limit, dropped. Its length.
    TooLong(u64),
}

/// Cuts a stream at line feeds without ever holding more than one line of the limit.
#[derive(Default)]
pub struct Lines {
    held: Vec<u8>,
    dropped: u64,
}

impl Lines {
    pub fn feed(&mut self, mut chunk: &[u8]) -> Vec<Piece> {
        let mut pieces = Vec::new();
        while let Some(end) = chunk.iter().position(|byte| *byte == b'\n') {
            self.add(&chunk[..end]);
            pieces.push(self.cut());
            chunk = &chunk[end + 1..];
        }
        self.add(chunk);
        pieces
    }

    /// The last line, when no line feed ends it.
    pub fn finish(&mut self) -> Option<Piece> {
        (!self.held.is_empty() || self.dropped > 0).then(|| self.cut())
    }

    fn add(&mut self, part: &[u8]) {
        if self.dropped == 0 && self.held.len() + part.len() <= MAX_BODY {
            self.held.extend_from_slice(part);
        } else {
            self.dropped += (self.held.len() + part.len()) as u64;
            self.held = Vec::new();
        }
    }

    fn cut(&mut self) -> Piece {
        match std::mem::take(&mut self.dropped) {
            0 => Piece::Line(std::mem::take(&mut self.held)),
            bytes => Piece::TooLong(bytes),
        }
    }
}

pub type Output = mpsc::Receiver<(Stream, Vec<Piece>)>;

/// A started process in a group of its own.
pub struct Proc {
    pub child: Child,
    pub group: Pid,
    /// Ends when both pipes are closed, or after [`Proc::cut`].
    pub output: Output,
    pub output_closed: bool,
    /// Set once the process has ended; `None` inside when the system could not say how.
    pub exit: Option<Option<ExitStatus>>,
    /// When to stop waiting for pipes that something else still holds.
    pub cut_at: Option<Instant>,
    cut: watch::Sender<bool>,
}

impl Proc {
    fn new(mut child: Child) -> io::Result<Self> {
        let group = child
            .id()
            .and_then(|id| Pid::from_raw(id as i32))
            .ok_or(io::ErrorKind::NotFound)?;
        let (pieces, output) = mpsc::channel(1);
        let (cut, is_cut) = watch::channel(false);
        if let Some(out) = child.stdout.take() {
            tokio::spawn(read_lines(out, Stream::Out, pieces.clone(), is_cut.clone()));
        }
        if let Some(err) = child.stderr.take() {
            tokio::spawn(read_lines(err, Stream::Err, pieces, is_cut));
        }
        Ok(Self {
            child,
            group,
            output,
            output_closed: false,
            exit: None,
            cut_at: None,
            cut,
        })
    }

    pub fn signal(&self, signal: Signal) {
        // A group that is already empty is what was wanted.
        let _ = kill_process_group(self.group, signal);
    }

    /// Has the readers hand over what they hold and what is in their pipes by now. After that they
    /// only drain them, so that what holds them open can go on writing.
    pub fn cut(&mut self) {
        self.cut_at = None;
        self.cut.send_replace(true);
    }

    pub fn is_cut(&self) -> bool {
        *self.cut.borrow()
    }
}

async fn read_lines(
    mut source: impl AsyncRead + AsFd + Unpin,
    stream: Stream,
    pieces: mpsc::Sender<(Stream, Vec<Piece>)>,
    mut is_cut: watch::Receiver<bool>,
) {
    let mut lines = Lines::default();
    let mut chunk = vec![0; CHUNK];
    loop {
        let read = tokio::select! {
            // The cut first: a pipe that always has more must not put it off.
            biased;
            _ = is_cut.wait_for(|cut| *cut) => break,
            read = source.read(&mut chunk) => read,
        };
        let Ok(read @ 1..) = read else {
            break;
        };
        let cut = lines.feed(&chunk[..read]);
        if !cut.is_empty() {
            // Nobody listening any more: the pipe is still drained below.
            if pieces.send((stream, cut)).await.is_err() {
                break;
            }
        }
    }
    // What the pipe holds at the cut can be the last words of the process that ended.
    let mut left = match *is_cut.borrow() {
        true => rustix::io::ioctl_fionread(&source).map_or(0, |bytes| bytes as usize),
        false => 0,
    };
    while left > 0 {
        let part = left.min(CHUNK);
        let Ok(read @ 1..) = source.read(&mut chunk[..part]).await else {
            break;
        };
        left -= read;
        let cut = lines.feed(&chunk[..read]);
        if !cut.is_empty() && pieces.send((stream, cut)).await.is_err() {
            break;
        }
    }
    if let Some(last) = lines.finish() {
        let _ = pieces.send((stream, vec![last])).await;
    }
    drop(pieces);
    while matches!(source.read(&mut chunk).await, Ok(1..)) {}
}

pub enum Job {
    Write { id: u64, body: Vec<u8> },
    Close,
}

/// Writes one job at a time, so that a tool that does not read holds up only this task.
/// Every job is answered: a write with its number and whether all of it went into the pipe.
pub async fn write_jobs(
    stdin: ChildStdin,
    mut jobs: mpsc::Receiver<Job>,
    done: mpsc::Sender<Option<(u64, bool)>>,
) {
    let mut stdin = Some(stdin);
    while let Some(job) = jobs.recv().await {
        let result = match job {
            Job::Write { id, body } => {
                let written = match &mut stdin {
                    Some(pipe) => pipe.write_all(&body).await.is_ok() && pipe.flush().await.is_ok(),
                    None => false,
                };
                Some((id, written))
            }
            Job::Close => {
                stdin = None;
                None
            }
        };
        if done.send(result).await.is_err() {
            break;
        }
    }
}

/// What to say when a process cannot be started. Never the command line.
pub fn start_failure(start: &StartFile, error: &io::Error) -> Vec<u8> {
    // Looking up `.` in it asks what starting a process there asks.
    let said = match std::fs::metadata(start.folder.join(".")) {
        Err(_) => format!("작업 폴더를 열 수 없습니다: {}", start.folder.display()),
        Ok(_) => format!("프로그램을 시작하지 못했습니다: {}", error.kind()),
    };
    said.into_bytes()
}

/// Found on the inherited `PATH`: the tool's own `PATH` must not decide which shell runs it.
fn bash() -> PathBuf {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|folder| folder.join("bash"))
        .find(|bash| bash.is_file())
        .unwrap_or_else(|| "/bin/bash".into())
}

/// The tool's process, without the variables a tool must not get.
pub fn command(tool: &ToolCommand) -> Command {
    let mut command = match tool {
        ToolCommand::Line(line) => {
            let mut command = Command::new(bash());
            command.arg("-c").arg(line);
            command
        }
        ToolCommand::Program(program, arguments) => {
            let mut command = Command::new(program);
            command.args(arguments);
            command
        }
    };
    for key in REMOVED {
        command.env_remove(key);
    }
    command
}

fn started(start: &StartFile, tool: &ToolCommand) -> Command {
    let mut command = command(tool);
    command
        .current_dir(&start.folder)
        .process_group(0)
        .stdout(Stdio::piped());
    command
}

/// The preparation commands, framed like in a start script. Both outputs share one pipe, which
/// keeps their order.
pub fn prepare(start: &StartFile) -> io::Result<Proc> {
    let mut script = String::from("exec 2>&1\n( set -e\n");
    for line in &start.prepare {
        script.push_str(&format!("  {line}\n"));
    }
    script.push_str(")\n");
    let child = started(start, &script.into())
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Proc::new(child)
}

pub fn tool(start: &StartFile) -> io::Result<(Proc, ChildStdin)> {
    let mut command = started(start, &start.tool);
    command
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .envs(start.environment.iter().map(|(key, value)| (key, value)));
    if let Some(path) = &start.path {
        command.env("PATH", path);
    }
    let mut child = command.spawn()?;
    let stdin = child.stdin.take().ok_or(io::ErrorKind::BrokenPipe)?;
    Ok((Proc::new(child)?, stdin))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str) -> Piece {
        Piece::Line(text.into())
    }

    #[test]
    fn lines_are_cut_across_chunks_and_long_ones_are_counted() {
        let mut lines = Lines::default();
        assert_eq!(lines.feed(b"one\ntw"), [line("one")]);
        assert_eq!(lines.feed(b"o\n\nlast"), [line("two"), line("")]);
        assert_eq!(lines.finish(), Some(line("last")));
        assert_eq!(lines.finish(), None);

        let limit = vec![b'x'; MAX_BODY];
        assert_eq!(lines.feed(&limit), []);
        assert_eq!(lines.feed(b"\n"), [Piece::Line(limit.clone())]);
        assert_eq!(lines.feed(&limit), []);
        assert_eq!(
            lines.feed(b"yz\nnext\n"),
            [Piece::TooLong(MAX_BODY as u64 + 2), line("next")]
        );
    }
}
