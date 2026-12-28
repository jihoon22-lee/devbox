//! Immutable history captured by the same client queue as its first redraw.
use crate::{AttachSession, TerminalError, attach::pty_error, tmux::Tmux};
use devbox_protocol::Fail;
use portable_pty::CommandBuilder;
use std::{process::Stdio, time::Duration};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

pub(crate) fn viewport_padding(history: &[u8], rows: u16) -> Vec<u8> {
    if history.is_empty() {
        return Vec::new();
    }
    let rows = usize::from(rows) - usize::from(history.ends_with(b"\n"));
    b"\r\n".repeat(rows)
}

pub(crate) struct GridClient {
    child: tokio::process::Child,
    drain: tokio::task::JoinHandle<()>,
    marker: String,
    replies: tokio::sync::mpsc::Receiver<String>,
    pub extended_keys: bool,
}
impl GridClient {
    pub async fn stop(&mut self) {
        let _ = self.child.kill().await;
        self.drain.abort();
    }
    async fn send(&mut self, command: String) -> std::io::Result<()> {
        self.child
            .stdin
            .as_mut()
            .expect("piped resize input")
            .write_all(command.as_bytes())
            .await
    }
    /// Ask only for PIDs in the exact session and a size + match bit for our
    /// buffer. A truncated sample falls back to the raw reader.
    async fn empty_history(&mut self, pid: u32, history: &History) -> Option<bool> {
        let buffer = &history.buffer;
        let owned = format!("#{{==:#{{buffer_name}},{buffer}}}");
        let matches = format!("#{{==:#{{buffer_sample}},{buffer}}}");
        self.send(format!(
            "list-clients -t {} -F '{marker} #{{client_pid}}' ; \
             list-buffers -F '#{{?{owned},{marker} size #{{buffer_size}} {matches},}}' ; \
             display-message -p '{marker} done'\n",
            history.target,
            marker = self.marker
        ))
        .await
        .ok()?;
        let pid = pid.to_string();
        let sentinel = format!("size {} 1", buffer.len());
        let mut attached = false;
        let mut empty = false;
        while let Some(reply) = self.replies.recv().await {
            if reply == "done" {
                return attached.then_some(empty);
            }
            attached |= reply == pid;
            empty |= reply == sentinel;
        }
        None
    }
    async fn remove_sentinel(&mut self, buffer: &str) -> Result<(), Fail<TerminalError>> {
        // On tmux 3.2a a missing -b makes delete-buffer remove the newest
        // unrelated buffer. Check the known sentinel again in the same queue:
        // show-buffer fails on a missing name and skips the deletion.
        self.send(format!(
            "show-buffer -b {buffer} ; delete-buffer -b {buffer} ; display-message -p '{} deleted'\n",
            self.marker
        ))
        .await
        .map_err(pty_error)?;
        if self.replies.recv().await.as_deref() != Some("deleted") {
            return Err(pty_error("history sentinel cleanup failed"));
        }
        Ok(())
    }
}
impl Drop for GridClient {
    fn drop(&mut self) {
        self.drain.abort();
        // kill_on_drop retains Tokio's owned-child reaping on task abort.
    }
}

pub(crate) struct History {
    tmux: Tmux,
    target: String,
    buffer: String,
}
impl History {
    pub fn new(tmux: &Tmux, id: &str) -> Self {
        Self {
            tmux: tmux.clone(),
            target: format!("={id}"),
            buffer: format!("devbox-history-{}", uuid::Uuid::new_v4().simple()),
        }
    }
    pub fn queue(&self, command: &mut CommandBuilder, read_only: bool) {
        // capture -E -1 with zero history includes visible row zero. Store a
        // unique sentinel instead, distinct even from a single wrapped space.
        command.args([
            "if-shell",
            "-F",
            "-t",
            &format!("{}:", self.target),
            "#{history_size}",
        ]);
        command.arg(format!(
            "capture-pane -e -J -S -2000 -E -1 -b {} -t {}:",
            self.buffer, self.target
        ));
        command.arg(format!("set-buffer -b {0} {0}", self.buffer));
        command.args([";", "attach"]);
        if read_only {
            command.args(["-f", "read-only,ignore-size"]);
        }
        command.args(["-t", &self.target]);
    }
    pub async fn read(
        &self,
        pid: u32,
        pty: &tokio::io::unix::AsyncFd<impl std::os::fd::AsRawFd>,
        grid: Option<&mut GridClient>,
    ) -> Result<Vec<u8>, Fail<TerminalError>> {
        tokio::time::timeout(Duration::from_secs(10), async {
            // Avoid racing the attach client's startup with a speculative list-clients.
            // Leave the first redraw queued and still verify the PID: an error can also
            // make the PTY readable.
            pty.readable().await.map_err(pty_error)?.retain_ready();
            // Only the control client can acknowledge an empty snapshot without
            // a new process. Always fetch real history as raw save-buffer bytes.
            if let Some(grid) = grid
                && let Some(empty) = grid.empty_history(pid, self).await
            {
                if empty {
                    grid.remove_sentinel(&self.buffer).await?;
                    return Ok(Vec::new());
                }
                return self.take_buffer().await;
            }
            // The server drains capture+attach without yielding. The named buffer is
            // immutable, so we can fetch it while checking the client, but release
            // nothing to the stream until both have succeeded.
            let ((), value) = tokio::try_join!(self.wait_for_client(pid), self.take_buffer())?;
            Ok(value)
        })
        .await
        .map_err(pty_error)?
    }
    async fn wait_for_client(&self, pid: u32) -> Result<(), Fail<TerminalError>> {
        let pid = pid.to_string();
        loop {
            let clients = self
                .tmux
                .run(&["list-clients", "-t", &self.target, "-F", "#{client_pid}"])
                .await
                .map_err(pty_error)?;
            if clients.lines().any(|line| line == pid) {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
    // As with show-buffer above, a missing exact name must stop the queue
    // before delete-buffer, including when an interrupted save already ran.
    fn save_and_delete(&self) -> [&str; 8] {
        [
            "save-buffer",
            "-b",
            &self.buffer,
            "-",
            ";",
            "delete-buffer",
            "-b",
            &self.buffer,
        ]
    }
    async fn take_buffer(&self) -> Result<Vec<u8>, Fail<TerminalError>> {
        let save = self.save_and_delete();
        let value = loop {
            if let Ok(value) = self.tmux.output(&save).await {
                break value;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        };
        if value == self.buffer.as_bytes() {
            return Ok(vec![]);
        }
        let mut bytes = Vec::with_capacity(value.len());
        for byte in value {
            if byte == b'\n' {
                bytes.push(b'\r');
            }
            bytes.push(byte);
        }
        Ok(bytes)
    }
    fn cleanup_command(&self) -> std::process::Command {
        let mut command = std::process::Command::new("tmux");
        command
            .args(["-L", self.tmux.socket(), "-f"])
            .arg(self.tmux.conf())
            .args(self.save_and_delete())
            .env_remove("TMUX")
            .env_remove("TMUX_TMPDIR")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }
    pub async fn remove(&self) {
        let mut command = tokio::process::Command::from(self.cleanup_command());
        let _ = tokio::time::timeout(Duration::from_secs(10), command.kill_on_drop(true).status())
            .await;
    }
    pub fn remove_sync(&self) {
        let Ok(mut child) = self.cleanup_command().spawn() else {
            return;
        };
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while std::time::Instant::now() < deadline {
            if matches!(child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}

const MAX_CONTROL_LINE: usize = 64 * 1024;

async fn read_bounded_line(
    reader: &mut (impl AsyncBufReadExt + Unpin),
    out: &mut String,
    limit: usize,
) -> Result<usize, Fail<TerminalError>> {
    out.clear();
    let mut raw = Vec::new();
    loop {
        let buf = reader.fill_buf().await.map_err(pty_error)?;
        if buf.is_empty() {
            break;
        }
        let (take, done) = match buf.iter().position(|b| *b == b'\n') {
            Some(pos) => (pos + 1, true),
            None => (buf.len(), false),
        };
        if raw.len() + take > limit {
            return Err(pty_error("resize client line exceeds limit"));
        }
        raw.extend_from_slice(&buf[..take]);
        reader.consume(take);
        if done {
            break;
        }
    }
    let count = raw.len();
    *out = String::from_utf8(raw).map_err(pty_error)?;
    Ok(count)
}

/// Apply the writable client's resize before its history boundary. A control
/// client's explicit size refresh is synchronous and preserves window-size
/// policy; normal PTY attach schedules resize after its command queue.
pub(crate) async fn prepare_grid(
    tmux: &Tmux,
    p: &AttachSession,
    tx: &devbox_protocol::stream::StreamTx,
    record: impl Fn(u32),
) -> Result<Option<GridClient>, Fail<TerminalError>> {
    if p.read_only {
        return Ok(None);
    }
    let marker = format!("devbox-grid-ready-{}", uuid::Uuid::new_v4().simple());
    let mut child = tokio::process::Command::new("tmux")
        .args(["-L", tmux.socket(), "-f"])
        .arg(tmux.conf())
        .args([
            "-C",
            "attach",
            "-f",
            "no-output",
            "-t",
            &format!("={}", p.id),
            ";",
            "refresh-client",
            "-C",
            &format!("{},{}", p.cols, p.rows),
            ";",
            "display-message",
            "-p",
            &format!("{marker} #{{session_name}} #{{version}}"),
        ])
        .env_remove("TMUX")
        .env_remove("TMUX_TMPDIR")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(pty_error)?;
    let pid = child
        .id()
        .ok_or_else(|| pty_error("resize client has no pid"))?;
    record(pid);
    let mut output = BufReader::new(child.stdout.take().expect("piped resize output"));
    let ready = tokio::time::timeout(Duration::from_secs(10), async {
        let mut line = String::new();
        loop {
            if read_bounded_line(&mut output, &mut line, MAX_CONTROL_LINE).await? == 0 {
                return Err(pty_error("resize client exited"));
            }
            if line.starts_with("%error ") {
                return Err(pty_error("resize client command failed"));
            }
            if let Some(report) = line.trim_end().strip_prefix(&marker)
                && let Some(fields) = report.strip_prefix(' ')
            {
                let (session, version) = fields.split_once(' ').unwrap_or((fields, ""));
                if session != p.id {
                    return Err(TerminalError::NotFound { id: p.id.clone() }.into());
                }
                return Ok(crate::tmux::supports_extended_keys(version));
            }
        }
    });
    let closed = tx.closed();
    let result = tokio::select! {
        biased;
        _ = closed.cancelled() => Err(TerminalError::StreamUnavailable {}.into()),
        result = ready => result.map_err(pty_error).and_then(|result| result),
    };
    let extended_keys = match result {
        Ok(enabled) => enabled,
        Err(error) => {
            let _ = child.kill().await;
            return Err(error);
        }
    };
    // Keep the control client's stdout open and drained until PTY capture+attach
    // has completed; dropping it early could detach and undo the prepared grid.
    let prefix = format!("{marker} ");
    let (reports, replies) = tokio::sync::mpsc::channel(4);
    let drain = tokio::spawn(async move {
        let mut line = String::new();
        while let Ok(1..) = read_bounded_line(&mut output, &mut line, MAX_CONTROL_LINE).await {
            if line.starts_with("%error ") {
                break;
            }
            if let Some(reply) = line.trim_end().strip_prefix(&prefix)
                && reports.send(reply.to_owned()).await.is_err()
            {
                break;
            }
        }
        drop(reports);
        let _ = tokio::io::copy(&mut output, &mut tokio::io::sink()).await;
    });
    Ok(Some(GridClient {
        child,
        drain,
        marker,
        replies,
        extended_keys,
    }))
}

#[cfg(test)]
mod padding_tests {
    use super::*;
    #[test]
    fn padding_moves_complete_and_partial_history_out_of_the_initial_viewport() {
        assert!(viewport_padding(b"", 50).is_empty());
        assert_eq!(viewport_padding(b"history\r\n", 3), b"\r\n\r\n");
        assert_eq!(
            viewport_padding(b"partial-wrapped-history", 3),
            b"\r\n\r\n\r\n"
        );
        assert!(viewport_padding(b"history\r\n", 1).is_empty());
        assert_eq!(viewport_padding(b"partial", 1), b"\r\n");
    }
    #[tokio::test]
    async fn read_bounded_line_rejects_oversized_control_output() {
        let mut reader = BufReader::new(&b"ok\n123456789\n"[..]);
        let mut line = String::new();
        assert_eq!(
            read_bounded_line(&mut reader, &mut line, 8)
                .await
                .expect("ok line"),
            3
        );
        assert_eq!(line, "ok\n");
        assert!(read_bounded_line(&mut reader, &mut line, 8).await.is_err());
    }
}
