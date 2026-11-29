//! Commands only target the devbox instance's dedicated server and exact sessions.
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
        matches!(self, Self::Failed { stderr, .. } if stderr.contains("no server running") || stderr.contains("no sessions") || stderr.contains("can't find session") || (stderr.contains("error connecting to") && stderr.contains("No such file or directory")))
    }
}
#[derive(Debug, Clone, PartialEq)]
pub struct TmuxSession {
    pub name: String,
    pub attached: bool,
    pub command: String,
    pub path: String,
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
        let mut command = Command::new("tmux");
        command
            .args(["-L", &self.socket, "-f"])
            .arg(&self.conf)
            .env_remove("TMUX")
            .env_remove("TMUX_TMPDIR")
            .kill_on_drop(true);
        command
    }
    pub(crate) async fn output(&self, args: &[&str]) -> Result<Vec<u8>, TmuxError> {
        let out = tokio::time::timeout(Duration::from_secs(10), self.cmd().args(args).output())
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
    /// Whether the running server carries Shift+Enter as an extended key, by its `#{version}`
    /// and [`supports_extended_keys`]. Not `tmux -V`: that names the binary on PATH, and the
    /// server can be older after an upgrade or a PATH change. It starts no server, and any
    /// failure is false. `name` only gives the query a target, as `capture_history` does.
    pub async fn extended_keys(&self, name: &str) -> bool {
        let Ok(target) = Self::target(name) else {
            return false;
        };
        self.run(&["display-message", "-p", "-t", &target, "#{version}"])
            .await
            .is_ok_and(|version| supports_extended_keys(&version))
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
    pub async fn new_session(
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
            "-c".into(),
            cwd.to_string_lossy().into_owned(),
            "-x".into(),
            "200".into(),
            "-y".into(),
            "50".into(),
        ];
        for (key, value) in env {
            args.extend(["-e".into(), format!("{key}={value}")]);
        }
        if let Some(command) = command {
            args.push(command.into());
        }
        self.create_command(&args.iter().map(String::as_str).collect::<Vec<_>>())
            .await
    }
    async fn create_command(&self, args: &[&str]) -> Result<(), TmuxError> {
        let mut child = self
            .cmd()
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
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
        let output = match self.run(&["list-sessions", "-F", "#{session_name}\t#{session_attached}\t#{pane_current_command}\t#{pane_current_path}"]).await { Ok(out) => out, Err(error) if error.missing() => return Ok(vec![]), Err(error) => return Err(error) };
        Ok(output
            .lines()
            .filter_map(|line| {
                let mut fields = line.splitn(4, '\t');
                Some(TmuxSession {
                    name: fields.next()?.into(),
                    attached: fields.next()? != "0",
                    command: fields.next()?.into(),
                    path: fields.next()?.into(),
                })
            })
            .collect())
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

#[cfg(test)]
mod tests {
    use super::*;
    /// An owned server on its own socket; killed and its socket file removed even on failure.
    struct Owned {
        tmux: Tmux,
        home: tempfile::TempDir,
    }
    impl Owned {
        fn new() -> Self {
            let home = tempfile::tempdir().expect("fixture directory");
            let conf = home.path().join("tmux.conf");
            std::fs::write(&conf, crate::TMUX_CONF).expect("fixture config");
            let socket = format!("devbox-test-{}", uuid::Uuid::new_v4().simple());
            Self {
                tmux: Tmux::with(socket, conf),
                home,
            }
        }
        /// A session whose shell writes what it sees of the variable, now and every 50 ms.
        async fn session(&self, name: &str) {
            let file = self.home.path().join(name);
            let record = format!(
                "while :; do printf '%s' \"${{DEVBOX_S76_FIXTURE-unset}}\" > {0}.tmp && mv {0}.tmp {0}; sleep 0.05; done",
                devbox_core::sh_quote(&file.to_string_lossy())
            );
            self.tmux
                .new_session(name, self.home.path(), Some(&record), &[])
                .await
                .expect("owned fixture session");
        }
        async fn seen(&self, name: &str) -> String {
            let file = self.home.path().join(name);
            tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    if let Ok(text) = std::fs::read_to_string(&file) {
                        return text;
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .expect("owned session wrote its environment")
        }
    }
    impl Drop for Owned {
        fn drop(&mut self) {
            let socket = std::process::Command::new("tmux")
                .args([
                    "-L",
                    self.tmux.socket(),
                    "display-message",
                    "-p",
                    "#{socket_path}",
                ])
                .env_remove("TMUX")
                .env_remove("TMUX_TMPDIR")
                .output()
                .ok()
                .and_then(|out| String::from_utf8(out.stdout).ok())
                .map(|path| path.trim().to_owned());
            let _ = std::process::Command::new("tmux")
                .args(["-L", self.tmux.socket(), "kill-server"])
                .env_remove("TMUX")
                .env_remove("TMUX_TMPDIR")
                .status();
            // tmux leaves the socket file behind; this test created it.
            if let Some(socket) = socket.filter(|path| path.ends_with(self.tmux.socket())) {
                let _ = std::fs::remove_file(socket);
            }
        }
    }
    #[tokio::test]
    async fn set_global_env_reaches_new_sessions_only() {
        let owned = Owned::new();
        owned
            .tmux
            .start_direct()
            .await
            .expect("start owned fixture server");
        owned.session("before").await;
        assert_eq!(owned.seen("before").await, "unset");
        // A trailing `;` would end a tmux command; quotes and spaces are plain text.
        let value = "/new bin:it's \"quoted\";";
        owned
            .tmux
            .set_global_env("DEVBOX_S76_FIXTURE", Some(value))
            .await
            .expect("set owned global variable");
        owned.session("after").await;
        assert_eq!(owned.seen("after").await, value);
        // The pane that was already running keeps the environment it started with.
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(owned.seen("before").await, "unset");
        owned
            .tmux
            .set_global_env("DEVBOX_S76_FIXTURE", None)
            .await
            .expect("unset owned global variable");
        owned.session("removed").await;
        assert_eq!(owned.seen("removed").await, "unset");
        assert_eq!(owned.seen("after").await, value);
    }
    #[tokio::test]
    async fn managed_server_readiness_waits_for_the_socket_without_spawning_a_second_server() {
        let home = tempfile::tempdir().expect("fixture directory");
        let conf = home.path().join("tmux.conf");
        std::fs::write(&conf, crate::TMUX_CONF).expect("fixture config");
        let tmux = Tmux::with(
            format!("devbox-test-{}", uuid::Uuid::new_v4().simple()),
            conf,
        );
        let delayed = tmux.clone();
        let start = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            delayed.start_direct().await
        });
        let ready = tmux.wait_ready(Duration::from_secs(2)).await;
        let started = start.await.expect("fixture startup");
        tmux.kill_server().await;
        started.expect("start owned fixture server");
        ready.expect("wait for managed server readiness");
    }
    #[tokio::test]
    async fn managed_server_readiness_timeout_does_not_start_an_unmanaged_server() {
        let home = tempfile::tempdir().expect("fixture directory");
        let conf = home.path().join("tmux.conf");
        std::fs::write(&conf, crate::TMUX_CONF).expect("fixture config");
        let tmux = Tmux::with(
            format!("devbox-test-{}", uuid::Uuid::new_v4().simple()),
            conf,
        );
        assert!(matches!(
            tmux.wait_ready(Duration::from_millis(30)).await,
            Err(TmuxError::Timeout)
        ));
        assert!(tmux.list().await.expect("no unmanaged server").is_empty());
    }
}
