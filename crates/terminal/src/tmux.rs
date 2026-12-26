//! Commands only target the devbox instance's dedicated server and exact sessions.
use crate::{foreground, program};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

#[derive(Debug, thiserror::Error)]
pub enum TmuxError {
    #[error("tmux {operation}: {stderr}")]
    Failed { operation: String, stderr: String },
    #[error("tmux not runnable: {0}")]
    Spawn(#[from] std::io::Error),
    #[error("tmux command timed out")]
    Timeout,
    /// The folder of a new session could not be entered, so no client ran.
    #[error("tmux new-session: cannot enter the folder: {0}")]
    Folder(std::io::Error),
    #[error("invalid tmux session name")]
    InvalidSession,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteDelivery {
    Unsent,
    Unknown,
}
#[derive(Debug)]
pub struct PasteFailure {
    pub error: TmuxError,
    pub delivery: PasteDelivery,
}
/// Whether a version names tmux 3.5 or newer, as the server's `#{version}` (`3.5a`) or
/// `tmux -V` (`tmux 3.5a`) prints it. From 3.5, Shift+Enter sent as an extended key (CSI u)
/// reaches a program that never asked for extended keys as Enter; 3.2–3.4 drop it. `next-3.5`
/// comes before 3.5, and an unknown version counts as older, so Shift+Enter stays plain Enter.
pub fn supports_extended_keys(version: &str) -> bool {
    let version = version.trim();
    let version = version.strip_prefix("tmux ").unwrap_or(version);
    devbox_core::tmux_version(version).is_some_and(|(major, minor, next)| match next {
        true => (major, minor) > (3, 5),
        false => (major, minor) >= (3, 5),
    })
}
impl TmuxError {
    fn missing(&self) -> bool {
        matches!(self, Self::Failed { stderr, .. } if stderr.contains("no server running") || stderr.contains("no sessions") || stderr.contains("can't find session") || stderr.contains("server exited unexpectedly") || (stderr.contains("error connecting to") && stderr.contains("No such file or directory")))
    }
}
#[derive(Debug, Clone, PartialEq)]
pub struct TmuxSession {
    pub name: String,
    pub attached: bool,
    pub command: String,
    /// Empty when the session lives and its folder is not known.
    pub path: PathBuf,
}
#[derive(Clone)]
pub struct Tmux {
    socket: String,
    conf: PathBuf,
}
impl Tmux {
    pub fn with(socket: String, conf: PathBuf) -> Self {
        Self { socket, conf }
    }
    pub fn for_paths(paths: &devbox_core::Paths) -> Self {
        Self::with(
            format!("devbox-{}", paths.instance.as_str()),
            paths.instance_config_dir.join("tmux.conf"),
        )
    }
    pub fn socket(&self) -> &str {
        &self.socket
    }
    pub fn conf(&self) -> &Path {
        &self.conf
    }
    fn cmd(&self) -> Command {
        self.cmd_with("-L")
    }
    fn cmd_with(&self, socket_flag: &str) -> Command {
        self.cmd_from(Path::new("tmux"), socket_flag)
    }
    fn cmd_from(&self, program: &Path, socket_flag: &str) -> Command {
        let mut command = Command::new(program);
        command
            .args([socket_flag, &self.socket, "-f"])
            .arg(&self.conf)
            .env_remove("TMUX")
            .env_remove("TMUX_TMPDIR")
            .kill_on_drop(true);
        command
    }
    pub(crate) async fn output(&self, args: &[&str]) -> Result<Vec<u8>, TmuxError> {
        Self::finish(self.cmd(), args).await
    }
    async fn finish(mut command: Command, args: &[&str]) -> Result<Vec<u8>, TmuxError> {
        let out = tokio::time::timeout(Duration::from_secs(10), command.args(args).output())
            .await
            .map_err(|_| TmuxError::Timeout)??;
        if !out.status.success() {
            return Err(TmuxError::Failed {
                operation: args.first().unwrap_or(&"command").to_string(),
                stderr: String::from_utf8_lossy(&out.stderr).trim().into(),
            });
        }
        Ok(out.stdout)
    }
    /// As [`Self::run`], for output that carries names and paths. Without a UTF-8 locale tmux
    /// prints `_` for Korean text and for the tabs between fields unless told `-u`. The flag
    /// shares an argument with `-L`, so the command keeps its place in the argument list.
    async fn run_utf8(&self, args: &[&str]) -> Result<String, TmuxError> {
        Self::finish(self.cmd_with("-uL"), args)
            .await
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
    }
    pub async fn run(&self, args: &[&str]) -> Result<String, TmuxError> {
        self.output(args)
            .await
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
    }
    pub(crate) async fn client_present(&self, pid: u32) -> Result<bool, TmuxError> {
        match self.run(&["list-clients", "-F", "#{client_pid}"]).await {
            Ok(clients) => Ok(clients.lines().any(|line| line == pid.to_string())),
            Err(error) if error.missing() => Ok(false),
            Err(error) => Err(error),
        }
    }
    pub(crate) async fn session_present(&self, name: &str) -> Result<bool, TmuxError> {
        Self::target(name)?;
        match self.run(&["has-session", "-t", &format!("={name}")]).await {
            Ok(_) => Ok(true),
            Err(error)
                if error.missing()
                    || matches!(&error, TmuxError::Failed { stderr, .. } if stderr == "no current target") =>
            {
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }
    pub async fn start_direct(&self) -> Result<(), TmuxError> {
        self.run(&["start-server", ";", "set", "-g", "exit-empty", "off"])
            .await
            .map(|_| ())
    }
    /// Applies the two key options `tmux.conf` sets for Shift+Enter to a server that is already
    /// running. One that outlived an update was started from the old file and never reads it
    /// again, and sourcing the whole file twice would append to its list options. Without a
    /// server this is a no-op and starts none.
    pub async fn apply_extended_keys(&self) -> Result<(), TmuxError> {
        let applied = self
            .run(&[
                "set",
                "-s",
                "extended-keys",
                "on",
                ";",
                "set",
                "-sq",
                "extended-keys-format",
                "csi-u",
            ])
            .await;
        match applied {
            Err(error) if error.missing() => Ok(()),
            other => other.map(drop),
        }
    }
    /// The server can outlive a binary upgrade, so ask it directly instead of using `tmux -V`.
    pub async fn extended_keys(&self, name: &str) -> bool {
        matches!(self.attach_keys(name, false).await, Ok(Some(true)))
    }
    /// None means the session is missing. Even then display-message can print the version.
    pub(crate) async fn attach_keys(
        &self,
        name: &str,
        read_only: bool,
    ) -> Result<Option<bool>, TmuxError> {
        if !read_only {
            let fields = "#{session_name} #{version}";
            let query = ["display-message", "-p", "-t", &Self::target(name)?, fields];
            if let Ok(answer) = self.run(&query).await {
                let (session, version) = answer.split_once(' ').unwrap_or_default();
                return Ok((session == name).then(|| supports_extended_keys(version)));
            }
        }
        // A version query failure disables extended keys but must still check the session.
        Ok(self.session_present(name).await?.then_some(false))
    }
    async fn wait_ready(&self, deadline: Duration) -> Result<(), TmuxError> {
        tokio::time::timeout(deadline, async {
            loop {
                match self.run(&["show-options", "-g", "exit-empty"]).await {
                    Ok(_) => return Ok(()),
                    Err(error) if error.missing() => {
                        tokio::time::sleep(Duration::from_millis(10)).await
                    }
                    Err(error) => return Err(error),
                }
            }
        })
        .await
        .map_err(|_| TmuxError::Timeout)?
    }
    pub async fn ensure_server(&self, instance: &devbox_core::Instance) -> Result<(), TmuxError> {
        if self
            .run(&["show-options", "-g", "exit-empty"])
            .await
            .is_ok()
        {
            return Ok(());
        }
        if !instance.is_test() {
            let mut command = Command::new("systemctl");
            command
                .args([
                    "--user",
                    "start",
                    &format!(
                        "{}@{}.service",
                        instance.channel().config().tmux_unit,
                        instance.as_str()
                    ),
                ])
                .env("XDG_RUNTIME_DIR", devbox_core::systemd::login_runtime_dir())
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true);
            if matches!(tokio::time::timeout(Duration::from_secs(10), command.status()).await, Ok(Ok(status)) if status.success())
            {
                // Type=exec confirms exec, not tmux socket readiness. Never
                // race the managed process by forking another server here.
                return self.wait_ready(Duration::from_secs(10)).await;
            }
        }
        self.start_direct().await
    }
    fn target(name: &str) -> Result<String, TmuxError> {
        if name.is_empty()
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        {
            return Err(TmuxError::InvalidSession);
        }
        Ok(format!("={name}:"))
    }
    /// tmux splits argv commands at any argument ending with an unescaped `;`.
    /// Escaping a trailing `;` as `\;` preserves literal trailing semicolons without command splitting.
    fn escape_arg(arg: &str) -> String {
        if let Some(prefix) = arg.strip_suffix(';') {
            format!("{prefix}\\;")
        } else {
            arg.to_owned()
        }
    }
    fn valid_env_key(key: &str) -> bool {
        let mut bytes = key.bytes();
        bytes
            .next()
            .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
            && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
    }
    /// Creates session `name` and waits until its program has started.
    pub async fn new_session(
        &self,
        name: &str,
        cwd: &Path,
        command: Option<&str>,
        env: &[(String, String)],
    ) -> Result<(), TmuxError> {
        self.start_session(name, cwd, command, env).await?;
        self.wait_started(name).await;
        Ok(())
    }
    /// As [`Self::new_session`], answering as soon as tmux has the session.
    pub(crate) async fn start_session(
        &self,
        name: &str,
        cwd: &Path,
        command: Option<&str>,
        env: &[(String, String)],
    ) -> Result<(), TmuxError> {
        Self::target(name)?;
        let mut args = vec![
            "new-session".into(),
            "-d".into(),
            "-s".into(),
            name.into(),
            "-x".into(),
            "200".into(),
            "-y".into(),
            "50".into(),
        ];
        for (key, value) in env {
            if !Self::valid_env_key(key) || value.contains('\0') {
                return Err(TmuxError::Failed {
                    operation: "new-session".into(),
                    stderr: "invalid environment variable".into(),
                });
            }
            args.extend(["-e".into(), Self::escape_arg(&format!("{key}={value}"))]);
        }
        if let Some(command) = command {
            args.push("--".into());
            args.push(Self::escape_arg(command));
        }
        self.create_command(cwd, &args.iter().map(String::as_str).collect::<Vec<_>>())
            .await
    }
    /// Under a systemd user bus a new pane stays tmux's own fork until it has moved into a scope,
    /// and reports the server's folder meanwhile. Waits that out but never fails a creation: an
    /// ended program or a failed query ends the wait, and a program really called `tmux` only
    /// uses up the limit.
    async fn wait_started(&self, name: &str) {
        let Ok(target) = Self::target(name) else {
            return;
        };
        let format = "#{session_name}\t#{pane_current_command}";
        let query = ["display-message", "-p", "-t", &target, format];
        let starting = format!("{name}\ttmux\n");
        let _ = tokio::time::timeout(Duration::from_millis(500), async {
            while self
                .run_utf8(&query)
                .await
                .is_ok_and(|seen| seen == starting)
            {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await;
    }
    async fn create_command(&self, cwd: &Path, args: &[&str]) -> Result<(), TmuxError> {
        // `-N`: this client must never start the server, which would keep its folder.
        let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into());
        let program = program::find("tmux", &path)
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no tmux on PATH"))?;
        let mut command = self.cmd_from(&program, "-NL");
        // The folder is not passed with `-c`: tmux expands that as a format, running any `#(..)`.
        // A detached session takes its client's folder; tmux would prefer a `$PWD` naming it.
        command
            .args(args)
            .current_dir(cwd)
            .env_remove("PWD")
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let mut child = match command.spawn() {
            Ok(child) => child,
            // `dir/.` resolves only in a folder that exists and may be entered.
            Err(error) if tokio::fs::metadata(cwd.join(".")).await.is_err() => {
                return Err(TmuxError::Folder(error));
            }
            Err(error) => return Err(error.into()),
        };
        let mut pipe = child.stderr.take().expect("piped creation stderr");
        let mut stderr = Vec::new();
        let result = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::try_join!(child.wait(), pipe.read_to_end(&mut stderr)).map(|(status, _)| status)
        })
        .await;
        let error = match result {
            Ok(Ok(status)) if status.success() => return Ok(()),
            Ok(Ok(_)) => {
                return Err(TmuxError::Failed {
                    operation: "new-session".into(),
                    stderr: String::from_utf8_lossy(&stderr).trim().into(),
                });
            }
            Ok(Err(error)) => TmuxError::Spawn(error),
            Err(_) => TmuxError::Timeout,
        };
        // Only the owned command client is stopped; the server and any created
        // session are reconciled separately by TerminalService's exact UUID.
        match tokio::time::timeout(Duration::from_secs(2), child.kill()).await {
            Ok(Ok(())) => Err(error),
            cleanup => Err(TmuxError::Failed {
                operation: "new-session".into(),
                stderr: format!("{error}; owned client cleanup unresolved: {cleanup:?}"),
            }),
        }
    }
    pub async fn kill_session(&self, name: &str) -> Result<(), TmuxError> {
        Self::target(name)?;
        match self.run(&["kill-session", "-t", &format!("={name}")]).await {
            Ok(_) => Ok(()),
            Err(error)
                if error.missing()
                    || matches!(&error, TmuxError::Failed { stderr, .. } if stderr == "no current target") =>
            {
                Ok(())
            }
            Err(error) => Err(error),
        }
    }
    /// Sets, or with `None` removes, a variable of the server's global environment. Sessions
    /// created afterwards start with it; panes already running keep what they started with.
    pub async fn set_global_env(&self, key: &str, value: Option<&str>) -> Result<(), TmuxError> {
        match value {
            Some(value) => {
                // tmux reads an argument ending in `;` as the end of a command unless escaped.
                let value = match value.strip_suffix(';') {
                    Some(rest) => format!("{rest}\\;"),
                    None => value.to_owned(),
                };
                self.run(&["set-environment", "-g", "--", key, &value])
                    .await
            }
            None => self.run(&["set-environment", "-gu", "--", key]).await,
        }
        .map(|_| ())
    }
    pub async fn kill_server(&self) {
        let _ = self.run(&["kill-server"]).await;
    }
    pub async fn list(&self) -> Result<Vec<TmuxSession>, TmuxError> {
        // A program may name itself with tabs and line breaks. They become spaces, which every
        // version prints as they are; the name comes last, after the numbers.
        let format = "#{session_name}\t#{session_attached}\t#{pane_dead}\t#{pane_pid}\t#{s/[\t\n]/ /:pane_current_command}";
        let output = match self.run_utf8(&["list-sessions", "-F", format]).await {
            Ok(output) => output,
            Err(error) if error.missing() => return Ok(vec![]),
            Err(error) => return Err(error),
        };
        let sessions = tokio::task::spawn_blocking(move || {
            output
                .split_terminator('\n')
                .filter_map(|line| {
                    let mut fields = line.splitn(5, '\t');
                    Some(TmuxSession {
                        name: fields.next()?.into(),
                        attached: fields.next()? != "0",
                        path: pane_folder(fields.next()?, fields.next()?),
                        command: fields.next()?.into(),
                    })
                })
                .collect()
        })
        .await
        .map_err(std::io::Error::from)?;
        Ok(sessions)
    }
    /// The working directory of the foreground program in session `name`, or `None` without
    /// that session. `display-message` succeeds for a missing one and prints empty fields. The path
    /// of a live session can be empty too, such as that of a pane kept after its program ended.
    pub(crate) async fn current_path(&self, name: &str) -> Result<Option<PathBuf>, TmuxError> {
        let target = Self::target(name)?;
        let format = "#{session_name}\t#{pane_dead}\t#{pane_pid}";
        let output = match self
            .run_utf8(&["display-message", "-p", "-t", &target, format])
            .await
        {
            Ok(output) => output,
            Err(error) if error.missing() => return Ok(None),
            Err(error) => return Err(error),
        };
        let mut fields = output.trim_end_matches('\n').split('\t');
        if fields.next() != Some(name) {
            return Ok(None);
        }
        let (Some(dead), Some(pid)) = (fields.next(), fields.next()) else {
            return Ok(None);
        };
        let (live, dead, pid) = (dead == "0", dead.to_owned(), pid.to_owned());
        let path = tokio::task::spawn_blocking(move || pane_folder(&dead, &pid))
            .await
            .map_err(std::io::Error::from)?;
        // The shell can end between tmux's answer and the look into `/proc`.
        if live && path.as_os_str().is_empty() && !self.session_present(name).await? {
            return Ok(None);
        }
        Ok(Some(path))
    }
    pub async fn capture_history(&self, name: &str, lines: u32) -> Result<Vec<u8>, TmuxError> {
        let target = Self::target(name)?;
        let history = self
            .run(&["display-message", "-p", "-t", &target, "#{history_size}"])
            .await?;
        let history: u32 = history.trim().parse().map_err(|_| TmuxError::Failed {
            operation: "history-size".into(),
            stderr: "invalid history size".into(),
        })?;
        if history == 0 || lines == 0 {
            return Ok(vec![]);
        }
        let lines = lines.min(history);
        let output = self
            .output(&[
                "capture-pane",
                "-p",
                "-e",
                "-J",
                "-S",
                &format!("-{lines}"),
                "-E",
                "-1",
                "-t",
                &target,
            ])
            .await?;
        let mut crlf = Vec::with_capacity(output.len());
        for byte in output {
            if byte == b'\n' {
                crlf.push(b'\r');
            }
            crlf.push(byte);
        }
        Ok(crlf)
    }
    /// Capture the visible screen plus up to `lines` rows preceding it. Zero starts at the top
    /// of the current screen.
    pub async fn capture_tail(&self, name: &str, lines: u32) -> Result<String, TmuxError> {
        let start = -i64::from(lines);
        self.run(&[
            "capture-pane",
            "-p",
            "-J",
            "-S",
            &start.to_string(),
            "-t",
            &Self::target(name)?,
        ])
        .await
    }
    /// Presses Enter in the pane of session `name`, as [`Self::paste_with_delivery`] does after
    /// its paste when asked to.
    pub async fn press_enter(&self, name: &str) -> Result<(), TmuxError> {
        let target = Self::target(name)?;
        self.run(&["send-keys", "-t", &target, "Enter"])
            .await
            .map(|_| ())
    }
    pub async fn paste(&self, name: &str, text: &str, enter: bool) -> Result<(), TmuxError> {
        self.paste_with_delivery(name, text, enter)
            .await
            .map_err(|failure| failure.error)
    }
    pub async fn paste_with_delivery(
        &self,
        name: &str,
        text: &str,
        enter: bool,
    ) -> Result<(), PasteFailure> {
        let target = Self::target(name).map_err(|error| PasteFailure {
            error,
            delivery: PasteDelivery::Unsent,
        })?;
        let buffer = format!("devbox-{}", uuid::Uuid::new_v4().simple());
        let mut delivery = PasteDelivery::Unsent;
        let result = async {
            let mut child = self
                .cmd()
                .args(["load-buffer", "-b", &buffer, "-"])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()?;
            let loaded = tokio::time::timeout(Duration::from_secs(10), async {
                let mut input = child.stdin.take().expect("piped tmux input");
                input.write_all(text.as_bytes()).await?;
                drop(input);
                child.wait_with_output().await
            })
            .await
            .map_err(|_| TmuxError::Timeout)??;
            if !loaded.status.success() {
                return Err(TmuxError::Failed {
                    operation: "load-buffer".into(),
                    stderr: String::from_utf8_lossy(&loaded.stderr).trim().into(),
                });
            }
            // Once this command is invoked, an error or timeout cannot prove that no bytes arrived.
            delivery = PasteDelivery::Unknown;
            self.run(&["paste-buffer", "-p", "-d", "-b", &buffer, "-t", &target])
                .await?;
            if enter {
                self.run(&["send-keys", "-t", &target, "Enter"]).await?;
            }
            Ok(())
        }
        .await;
        if result.is_err() {
            let _ = self.run(&["delete-buffer", "-b", &buffer]).await;
        }
        result.map_err(|error| PasteFailure { error, delivery })
    }
}

/// The folder of a pane from tmux's `pane_dead` and `pane_pid`, empty when not known. The process
/// of a dead pane has ended, and its number may name another one by now.
fn pane_folder(dead: &str, pid: &str) -> PathBuf {
    let pid = (dead == "0").then(|| pid.parse().ok()).flatten();
    pid.and_then(foreground::folder).unwrap_or_default()
}

#[cfg(test)]
#[path = "tmux_tests.rs"]
mod tests;
