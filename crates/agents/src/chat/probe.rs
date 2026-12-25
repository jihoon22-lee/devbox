//! Asks one installed tool what it can do. Nothing the tool writes is logged, and nothing of its
//! process group is left. What it started in a session of its own ends by itself: the daemon of
//! omp about three seconds later, apart from the one of the user's conversations.
//!
//! The conversations of a tool are read the same way, with the limits of [`READ`].

use super::command::{ToolLine, with};
use super::trust::ToOpen;
use crate::bounded::{self, Group};
use devbox_core::log::place_only;
use devbox_harness::{
    adapter::{PastFound, PastReader, PastRefusal, PastStep, Probe, ProbeInput, ProbeStep, Probed},
    client::own_uid,
    host,
    model::text::clean,
};
use std::{
    ffi::OsString,
    fs,
    io::ErrorKind,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::Path,
    pin::Pin,
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    task::JoinHandle,
    time::{Instant, timeout, timeout_at},
};

/// After its input ends the tool gets this long to leave nothing behind.
const EXIT_WAIT: Duration = Duration::from_secs(2);
/// For what is still in a pipe of a tool that ended.
const DRAIN_WAIT: Duration = Duration::from_millis(500);
const MAX_LINE: usize = 8 * 1024 * 1024;
const STDERR_KEPT: usize = 4 * 1024;
const FILES_TIMEOUT: Duration = Duration::from_secs(5);
const FILES_OUTPUT: usize = 64 * 1024;
const MAX_FILE: u64 = 8 * 1024 * 1024;
const MAX_OUTPUT: usize = 1024 * 1024;

/// What reading conversations may take. Beyond it nothing of them is taken over.
pub(super) struct ReadLimits {
    pub(super) time: Duration,
    /// Standard output, including line feeds. Standard error keeps only its last 4 KiB.
    pub(super) bytes: usize,
    pub(super) line: usize,
}

pub(super) const READ: ReadLimits = ReadLimits {
    time: Duration::from_secs(30),
    bytes: 32 * 1024 * 1024,
    line: 16 * 1024 * 1024,
};

/// One probe within `limit`. `line` is the profile's tool without our arguments, since what a
/// probe runs a second time takes others than the `arguments` of the first. `folder` is Devbox's
/// own one for this and is made when it is not there.
/// Once `stop` is done the probe is given up, and the tool ends as after any other.
pub(super) async fn run_until(
    line: &ToolLine,
    arguments: &[String],
    folder: &Path,
    mut probe: Box<dyn Probe>,
    limit: Duration,
    stop: impl Future<Output = ()>,
) -> Probed {
    let mut stop = std::pin::pin!(stop);
    let deadline = Instant::now() + limit;
    let Ok(cwd) = prepare(folder) else {
        return failed(String::new());
    };
    let shell = Shell {
        line,
        folder: cwd.path(),
        // The probe's daemon can outlive the tool. Its address stays outside the temporary cwd.
        variables: probe.variables(folder),
    };
    let Some(mut tool) = shell.begin(arguments, Line::default(), stop.as_mut()).await else {
        return failed(String::new());
    };
    let probed = tokio::select! {
        probed = tool.converse(&shell, probe.as_mut(), deadline) => probed,
        () = &mut stop => failed(String::new()),
    };
    tool.end().await;
    probed
}

/// Reads conversations of a tool. What goes wrong here says nothing about them: `Failed`.
pub(super) async fn read_past(
    service: &crate::service::AgentsService,
    recheck: Option<&ToOpen<'_>>,
    shell: Shell<'_>,
    arguments: &[String],
    mut reader: Box<dyn PastReader>,
    limits: ReadLimits,
    stop: impl Future<Output = ()>,
) -> Result<PastFound, PastRefusal> {
    let mut stop = std::pin::pin!(stop);
    let deadline = Instant::now() + limits.time;
    let cwd = prepare(shell.folder).map_err(|_| PastRefusal::Failed)?;
    let shell = Shell { folder: cwd.path(), ..shell };
    let output = Line::limited(limits.line, limits.bytes);
    let tool = shell.begin(arguments, output, stop.as_mut()).await;
    let mut tool = tool.ok_or(PastRefusal::Failed)?;
    let read = tokio::select! {
        read = tool.read(service, recheck, reader.as_mut(), deadline) => read,
        () = &mut stop => Err(PastRefusal::Failed),
    };
    tool.end().await;
    read
}

#[cfg(test)]
pub(super) async fn run(
    line: &ToolLine,
    arguments: &[String],
    folder: &Path,
    probe: Box<dyn Probe>,
    limit: Duration,
) -> Probed {
    let never = std::future::pending();
    run_until(line, arguments, folder, probe, limit, never).await
}

/// One step of the probe. A panic's text could quote the tool, so it writes only its place.
fn step_of(probe: &mut dyn Probe, input: ProbeInput<'_>) -> ProbeStep {
    let _place = place_only();
    probe.step(input)
}

fn failed(message: String) -> Probed {
    Probed::Failed { message }
}

/// A new empty folder for just this probe, owned until its processes have ended.
fn prepare(folder: &Path) -> std::io::Result<tempfile::TempDir> {
    match crate::folder::create_private(folder) {
        Err(error) if error.kind() != ErrorKind::AlreadyExists => return Err(error),
        _ => {}
    }
    let found = fs::symlink_metadata(folder)?;
    if !found.is_dir() || found.uid() != own_uid() {
        return Err(ErrorKind::PermissionDenied.into());
    }
    fs::set_permissions(folder, fs::Permissions::from_mode(0o700))?;
    tempfile::Builder::new()
        .prefix("probe-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(folder)
}

/// Version for the resolved executable after opening, or for an old tool
/// which quit before the probe could issue its version query.
pub(super) async fn read_version(
    family: devbox_harness::adapter::Family,
    program: &Path,
    folder: &Path,
) -> Option<String> {
    use devbox_harness::adapter::Family;
    let path = std::env::var_os("PATH").unwrap_or_default();
    if !matches!(family, Family::Pi | Family::Omp) {
        return crate::command_path::version(program, &path).await;
    }
    let line = ToolLine {
        tool: host::start::ToolCommand::Program(program.to_str()?.to_owned(), vec![]),
        path: crate::command_path::tool_path(program, &path)
            .into_string()
            .ok(),
        remove: super::command::REDIRECTS,
    };
    rpc_version(
        family,
        &line,
        folder,
        Instant::now() + Duration::from_secs(5),
    )
    .await
}

/// Ask the admitted command with the same isolation as the capability probe.
pub(super) async fn rpc_version(
    family: devbox_harness::adapter::Family,
    line: &ToolLine,
    folder: &Path,
    until: Instant,
) -> Option<String> {
    use devbox_harness::adapter::{self, Family};
    let cwd = prepare(folder).ok()?;
    let (_, probe) = adapter::tool(family).probe(env!("CARGO_PKG_VERSION"));
    let mut variables = probe.variables(folder);
    if family == Family::Omp && matches!(line.tool, host::start::ToolCommand::Program(..)) {
        variables.push(("HOME", cwd.path().as_os_str().to_owned()));
    }
    let shell = Shell {
        line,
        folder: cwd.path(),
        variables,
    };
    let deadline = until.min(Instant::now() + Duration::from_secs(5));
    let ProbeInput::Ran { code, out, err } = shell.once(&["--version".into()], deadline).await
    else {
        return None;
    };
    let needs = if family == Family::Omp {
        adapter::omp::OMP_MIN_VERSION
    } else {
        adapter::pi::PI_MIN_VERSION
    };
    adapter::rpc::probe::version_of(code, &out, &err, needs)
}

/// How each process of one probe is started.
pub(super) struct Shell<'a> {
    pub(super) line: &'a ToolLine,
    pub(super) folder: &'a Path,
    /// Of the probe, for each process alike.
    pub(super) variables: Vec<(&'static str, OsString)>,
}

impl<'a> Shell<'a> {
    pub(super) fn of(
        line: &'a ToolLine,
        folder: &'a Path,
        variables: Vec<(&'static str, String)>,
    ) -> Self {
        let variables = variables.into_iter();
        Self {
            line,
            folder,
            variables: variables
                .map(|(name, value)| (name, value.into()))
                .collect(),
        }
    }

    pub(super) fn command(&self, arguments: &[String]) -> Command {
        let mut command = host::command(&with(&self.line.tool, arguments));
        command.current_dir(self.folder);
        for name in self.line.remove {
            command.env_remove(name);
        }
        command.envs(self.variables.iter().map(|(name, value)| (name, value)));
        if let Some(path) = &self.line.path {
            command.env("PATH", path);
        }
        command
    }

    /// The first process of a probe. A `stop` that came already starts nothing.
    async fn begin(
        &self,
        arguments: &[String],
        output: Line,
        stop: Pin<&mut impl Future<Output = ()>>,
    ) -> Option<Running> {
        tokio::select! {
            biased;
            () = stop => return None,
            () = std::future::ready(()) => {}
        }
        Running::start(self.command(arguments), output)
    }

    /// Runs the command with the path of a new folder as its last argument and reads the files
    /// it made there. The folder is removed whatever happens.
    async fn files(&self, arguments: &[String], names: &[String]) -> Option<Vec<Vec<u8>>> {
        let made = tempfile::Builder::new()
            .prefix("files-")
            .tempdir_in(self.folder)
            .ok()?;
        let mut arguments = arguments.to_vec();
        arguments.push(made.path().to_str()?.to_owned());
        let command = self.command(&arguments);
        let (success, _) = bounded::run(command, FILES_TIMEOUT, FILES_OUTPUT).await?;
        if !success {
            return None;
        }
        let mut files = Vec::new();
        for name in names {
            let path = made.path().join(name);
            // Opening a pipe the tool left there would never return.
            let found = tokio::fs::symlink_metadata(&path).await.ok()?;
            if !found.is_file() || found.len() > MAX_FILE {
                return None;
            }
            files.push(tokio::fs::read(&path).await.ok()?);
        }
        Some(files)
    }

    /// A second run beside the first, with no input. No code when it was ended here.
    async fn once(&self, arguments: &[String], deadline: Instant) -> ProbeInput<'static> {
        let mut command = self.command(arguments);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        bounded::detach(&mut command);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let mut code = None;
        if let Ok(mut child) = command.spawn() {
            let mut group = Group(child.id());
            let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
            let ended = timeout_at(deadline, async {
                tokio::try_join!(
                    read_capped(stdout, &mut out),
                    read_capped(stderr, &mut err),
                    async {
                        let status = child.wait().await.map_err(drop)?;
                        // What it left running could hold the pipes open.
                        group.end();
                        Ok(status)
                    }
                )
            })
            .await;
            match ended {
                Ok(Ok((_, _, status))) => code = status.code(),
                // Killed before it is reaped, while the number is surely its own.
                _ => {
                    group.kill();
                    let _ = child.wait().await;
                    group.0 = None;
                }
            }
        }
        ProbeInput::Ran { code, out, err }
    }
}

/// An error once there is more than may be read; `into` keeps what was read up to the limit.
async fn read_capped(pipe: Option<impl AsyncRead + Unpin>, into: &mut Vec<u8>) -> Result<(), ()> {
    let mut pipe = pipe.ok_or(())?;
    let mut chunk = [0; 8 * 1024];
    loop {
        let read = pipe.read(&mut chunk).await.map_err(drop)?;
        if read == 0 {
            return Ok(());
        }
        into.extend_from_slice(&chunk[..read]);
        if into.len() > MAX_OUTPUT {
            into.truncate(MAX_OUTPUT);
            return Err(());
        }
    }
}

/// The first process of a probe, which the probe talks to.
struct Running {
    child: Child,
    group: Group,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    line: Line,
    /// The last of the standard error.
    complaint: Arc<Mutex<Vec<u8>>>,
    complaining: JoinHandle<()>,
    exited: bool,
}

impl Running {
    fn start(mut command: Command, output: Line) -> Option<Self> {
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        bounded::detach(&mut command);
        let mut child = command.spawn().ok()?;
        let group = Group(child.id());
        let stdin = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take()?);
        let mut stderr = child.stderr.take()?;
        let complaint = Arc::new(Mutex::new(Vec::new()));
        let kept = complaint.clone();
        let complaining = tokio::spawn(async move {
            let mut chunk = [0; 1024];
            while let Ok(read @ 1..) = stderr.read(&mut chunk).await {
                let mut kept = kept.lock().unwrap_or_else(|poison| poison.into_inner());
                kept.extend_from_slice(&chunk[..read]);
                let over = kept.len().saturating_sub(STDERR_KEPT);
                kept.drain(..over);
            }
        });
        Some(Self {
            child,
            group,
            stdin,
            stdout,
            line: output,
            complaint,
            complaining,
            exited: false,
        })
    }

    async fn converse(
        &mut self,
        shell: &Shell<'_>,
        probe: &mut dyn Probe,
        deadline: Instant,
    ) -> Probed {
        let late = || failed(String::new());
        let mut step = step_of(probe, ProbeInput::Started);
        loop {
            step = match step {
                ProbeStep::Done(probed) => return probed,
                // Also for a tool that never stops writing.
                _ if Instant::now() >= deadline => return late(),
                ProbeStep::Write(lines) => {
                    if timeout_at(deadline, self.write(lines)).await.is_err() {
                        return late();
                    }
                    match timeout_at(deadline, self.next_line()).await {
                        Err(_) => return late(),
                        Ok(Some(line)) => step_of(probe, ProbeInput::Line(&line)),
                        Ok(None) => {
                            let said = self.said().await;
                            return match step_of(probe, ProbeInput::Ended { stderr: &said }) {
                                ProbeStep::Done(probed) => probed,
                                _ => failed(said),
                            };
                        }
                    }
                }
                ProbeStep::Files { arguments, names } => {
                    let files = shell.files(&arguments, &names);
                    match timeout_at(deadline, files).await {
                        Ok(files) => step_of(probe, ProbeInput::Files(files)),
                        Err(_) => return late(),
                    }
                }
                // It keeps to the deadline itself, to give what it read until then.
                ProbeStep::Run { arguments } => {
                    step_of(probe, shell.once(&arguments, deadline).await)
                }
            };
        }
    }

    async fn read(
        &mut self,
        service: &crate::service::AgentsService,
        recheck: Option<&ToOpen<'_>>,
        reader: &mut dyn PastReader,
        deadline: Instant,
    ) -> Result<PastFound, PastRefusal> {
        let step_of = |reader: &mut dyn PastReader, input: ProbeInput<'_>| {
            // As for a probe: a panic's text could quote a conversation.
            let _place = place_only();
            reader.step(input)
        };
        let mut step = step_of(reader, ProbeInput::Started);
        loop {
            let lines = match step {
                PastStep::Done(read) => return read,
                PastStep::Write(lines) => lines,
                PastStep::WriteFolder(lines) => {
                    if let Some(open) = recheck
                        && !matches!(
                            timeout_at(deadline, service.recheck_read(open)).await,
                            Ok(Ok(true))
                        )
                    {
                        return Err(PastRefusal::FolderSettings);
                    }
                    lines
                }
                PastStep::Check(mut talks, next) => {
                    // A page usually has just one folder. Never reuse a check across replies.
                    let mut checked = std::collections::HashMap::<PathBuf, PathBuf>::new();
                    for talk in &mut talks {
                        if let Some(real) = checked.get(&talk.folder) {
                            talk.folder.clone_from(real);
                            continue;
                        }
                        let path = talk.folder.to_str().unwrap_or_default();
                        let real = timeout_at(deadline, service.checked_folder(path))
                            .await
                            .map_err(|_| PastRefusal::Failed)?
                            .unwrap_or_default();
                        checked.insert(std::mem::replace(&mut talk.folder, real.clone()), real);
                    }
                    let _place = place_only();
                    step = reader.checked(talks, next);
                    continue;
                }
            };
            let next = async {
                self.write(lines).await;
                self.next_line().await
            };
            let line = match timeout_at(deadline, next).await {
                Ok(line) if Instant::now() < deadline => line,
                _ => return Err(PastRefusal::Failed),
            };
            step = match line {
                Some(line) => step_of(reader, ProbeInput::Line(&line)),
                None if self.line.over => return Err(PastRefusal::Failed),
                None => match step_of(reader, ProbeInput::Ended { stderr: "" }) {
                    PastStep::Done(read) => return read,
                    _ => return Err(PastRefusal::Failed),
                },
            };
        }
    }

    /// A tool that no longer reads shows it by ending, so a failed write says nothing.
    async fn write(&mut self, lines: Vec<String>) {
        let Some(stdin) = &mut self.stdin else {
            return;
        };
        for mut line in lines {
            line.push('\n');
            let _ = stdin.write_all(line.as_bytes()).await;
        }
    }

    /// `None` once the tool has ended and its lines are read. Can be given up and called again.
    async fn next_line(&mut self) -> Option<Vec<u8>> {
        if !self.exited {
            tokio::select! {
                biased;
                line = self.line.read(&mut self.stdout) => {
                    if line.is_some() || self.line.over {
                        return line;
                    }
                    let _ = self.child.wait().await;
                }
                _ = self.child.wait() => {}
            }
            self.exited = true;
            // What it left running could hold the pipe open.
            self.group.end();
        }
        let rest = self.line.read(&mut self.stdout);
        timeout(DRAIN_WAIT, rest).await.ok().flatten()
    }

    /// The end of the standard error of a tool that ended.
    async fn said(&mut self) -> String {
        let _ = timeout(DRAIN_WAIT, &mut self.complaining).await;
        let kept = self
            .complaint
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        // The cut may have split a character.
        let start = kept.iter().take_while(|byte| *byte & 0xC0 == 0x80).count();
        clean(&String::from_utf8_lossy(&kept[start..]))
            .trim_end()
            .to_owned()
    }

    /// Closes the input, gives the tool time to end by itself and kills what is left.
    async fn end(mut self) {
        drop(self.stdin.take());
        let _ = timeout(EXIT_WAIT, async {
            // Read on, so that a tool that still writes is not stopped by it.
            tokio::select! {
                _ = self.child.wait() => {}
                _ = async {
                    let _ = tokio::io::copy(&mut self.stdout, &mut tokio::io::sink()).await;
                    std::future::pending::<()>().await;
                } => {}
            }
        })
        .await;
        self.group.kill();
        let _ = self.child.wait().await;
        self.group.0 = None;
        self.complaining.abort();
    }
}

/// A line of the standard output as far as it was read.
struct Line {
    bytes: Vec<u8>,
    /// Over the limit: the whole of it is dropped.
    long: bool,
    max: usize,
    /// How much may still come, for an output that is either read whole or not at all.
    left: Option<usize>,
    /// More came than may.
    over: bool,
}

impl Default for Line {
    fn default() -> Self {
        Self {
            bytes: Vec::new(),
            long: false,
            max: MAX_LINE,
            left: None,
            over: false,
        }
    }
}

impl Line {
    fn limited(max: usize, all: usize) -> Self {
        Self {
            max,
            left: Some(all),
            ..Self::default()
        }
    }

    /// The next line without its line feed, `None` at the end and once it is `over`. Nothing is
    /// lost when the call is given up.
    async fn read(&mut self, from: &mut (impl AsyncBufRead + Unpin)) -> Option<Vec<u8>> {
        loop {
            let buffer = from.fill_buf().await.ok()?;
            if buffer.is_empty() {
                let last = std::mem::take(&mut self.bytes);
                return (!last.is_empty()).then_some(last);
            }
            let end = buffer.iter().position(|byte| *byte == b'\n');
            let part = &buffer[..end.unwrap_or(buffer.len())];
            if !self.long {
                self.bytes.extend_from_slice(part);
                if self.bytes.len() > self.max {
                    self.long = true;
                    self.bytes = Vec::new();
                }
            }
            let used = end.map_or(buffer.len(), |end| end + 1);
            from.consume(used);
            if let Some(left) = &mut self.left {
                self.over |= self.long || *left < used;
                *left = left.saturating_sub(used);
                if self.over {
                    return None;
                }
            }
            if end.is_some() && !std::mem::take(&mut self.long) {
                return Some(std::mem::take(&mut self.bytes));
            }
        }
    }
}
