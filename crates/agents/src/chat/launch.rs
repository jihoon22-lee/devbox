//! Open a generation with its stored settings, launch file and host.

mod guard;

use super::{
    apart, capabilities,
    command::tool_line,
    fault::Fault,
    model::*,
    store::{self as chats, ChatRow, ReadChat},
    write::ChatWrite,
};
use crate::{
    command_path::{ResolvedCommand, end_reaches},
    model::AgentTask,
    profile::ToolProfile,
    reserve::program_name,
    service::{AgentsService, Result, now_ms},
};
use devbox_core::{agent_scope::AgentScope, log::place_only};
use devbox_harness::{
    adapter::{self, Family, Open, OpenFailure, Place, Tool},
    client::HostTarget,
    host::start::{self, StartFile, ToolCommand},
    model::text::clean,
    wire::PROTOCOL,
};
use devbox_protocol::Internal;
use rusqlite::Transaction;
use std::{
    ffi::OsString,
    io,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    process::Stdio,
};
use tokio::{
    io::AsyncReadExt,
    process::Command,
    sync::oneshot,
    time::{Duration, Instant, timeout, timeout_at},
};

/// How long a host has to take over and to listen.
pub(super) const TAKE_OVER: Duration = Duration::from_secs(10);
/// The longest path a Unix socket can have.
const SOCKET_PATH: usize = 107;
/// How much of what a host that did not start said is kept.
const SAID: usize = 4 * 1024;

/// The values the tool is opened with, from the stored ones and the command alone. The chosen
/// settings are those this generation opened with.
pub(super) fn open_of(chat: &ChatRow, unsettled: Vec<String>, ignored: Vec<String>) -> Open {
    let record = &chat.record;
    // Without a look nothing of the folder's settings is used.
    let trust = record.trust.clone().unwrap_or_default();
    Open {
        generation: chat.generation,
        folder: PathBuf::from(&record.folder),
        conversation: record.conversation.clone(),
        fresh: record.fresh.clone(),
        settings: record.opening.clone(),
        reported: record.reported.clone(),
        tokens: record.tokens,
        trust: trust.settings,
        shown: trust.shown,
        unsettled,
        ignored,
        client: env!("CARGO_PKG_VERSION").to_owned(),
        // `Tool::recall` writes these.
        program: String::new(),
        unsure: false,
        pi_home: None,
        from_terminal: record.from_terminal,
        delegate: None,
    }
}

/// The daemon's environment, which the tool inherits.
fn variable(name: &str) -> Option<OsString> {
    std::env::var_os(name)
}

/// `folder` is always the work folder.
pub(crate) fn place<'a>(folder: &'a Path, home: &'a Path, command: &'a str) -> Place<'a> {
    Place {
        folder,
        home,
        var: &variable,
        command,
    }
}

/// Why no conversation can be opened with `command`, as the sentence for the screen.
pub(crate) fn unusable(family: Family, command: &str) -> Option<&'static str> {
    // It is what a terminal runs. A conversation starts the profile's `acp`.
    if family == Family::Registered {
        return None;
    }
    if ends_elsewhere(family, command) {
        return Some(CHAINED);
    }
    apart::misplaced(family, command)
        .or_else(|| {
            super::command::action(family, command)
                .then_some("프로필의 명령에서 지시나 하위 명령을 빼거나 [터미널]에서 여세요.")
        })
        .or_else(|| adapter::rpc::overrides::terminal(family, command, &variable))
}

/// Said of a command that [`ends_elsewhere`].
pub(super) const CHAINED: &str =
    "대화로 열려면 프로필의 명령에 설치한 도구의 실행 파일을 직접 지정하세요.";

/// The command might run something else or start outside the checked folder.
pub(super) fn ends_elsewhere(family: Family, command: &str) -> bool {
    !end_reaches(command, &program_name(family))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CallError {
    Panicked,
    Late,
}

/// One blocking call of an adapter, on a thread of its own: a read that never returns must not
/// keep the daemon from ending.
pub(crate) async fn call_tool<T: Send + 'static>(
    until: Instant,
    call: impl FnOnce() -> T + Send + 'static,
) -> std::result::Result<T, CallError> {
    let (answer, answered) = oneshot::channel();
    let spawned = std::thread::Builder::new().spawn(move || {
        let _place = place_only();
        let _ = answer.send(catch_unwind(AssertUnwindSafe(call)));
    });
    if spawned.is_err() {
        return Err(CallError::Panicked);
    }
    match timeout_at(until, answered).await {
        Ok(Ok(Ok(value))) => Ok(value),
        Ok(_) => Err(CallError::Panicked),
        Err(_) => Err(CallError::Late),
    }
}

/// `open` corrected by what the tool kept, and the kind of what went wrong. After a panic the
/// values are those from before the call without anything unsettled: nobody has looked for it.
pub(super) async fn recalled(
    until: Instant,
    tool: &'static dyn Tool,
    open: Open,
    folder: PathBuf,
    home: PathBuf,
    command: String,
) -> std::result::Result<(Open, Option<String>), CallError> {
    let mut before = open.clone();
    let call = move || {
        let mut open = open;
        let result = tool.recall(&mut open, &place(&folder, &home, &command));
        (
            open,
            result.err().map(|error| format!("{:?}", error.kind())),
        )
    };
    match call_tool(until, call).await {
        Err(CallError::Panicked) => {
            before.unsettled.clear();
            Ok((before, Some("panic".to_owned())))
        }
        other => other,
    }
}

#[derive(Debug)]
pub(super) enum LaunchError {
    SocketTooLong,
    /// Nothing was started. `text` is the sentence for the screen.
    Refused {
        text: String,
    },
    Failed {
        output: String,
    },
    NoAnswer,
    /// The tool was not started: opened, it would not do what the user agreed to.
    Open {
        why: OpenFailure,
    },
}

impl LaunchError {
    pub(super) fn refused() -> Self {
        Self::Refused {
            text: String::new(),
        }
    }

    /// Without a variable that narrows its rights the tool would run unlike chosen.
    pub(super) fn no_variables(kind: io::ErrorKind) -> Self {
        let text = match kind {
            io::ErrorKind::InvalidData => {
                "도구의 설정 파일을 읽지 못해 시작하지 않았습니다. 설정 파일의 형식과 읽기 권한을 확인해 보세요."
            }
            _ => "도구에 줄 환경 변수를 만들지 못했습니다.",
        };
        Self::Refused { text: text.into() }
    }

    pub(super) fn failure(self) -> ChatFailure {
        let text = match self {
            Self::Refused { text } => text,
            Self::Failed { output } => output,
            Self::SocketTooLong | Self::NoAnswer => String::new(),
            Self::Open { why } => return ChatFailure::Open { why },
        };
        ChatFailure::Start { text }
    }
}

/// Raises the generation. Every value that means something for one generation only is emptied
/// here: left over, a permission the new tool never said would be shown as its own.
pub(super) fn raise_generation(chat: &mut ChatRow, folder: String, fresh: String) {
    chat.generation += 1;
    chat.applied_seq = 0;
    chat.adapter = None;
    let record = &mut chat.record;
    record.folder = folder;
    record.folder_identity = None;
    record.fresh = fresh;
    record.opening = record.chosen.clone();
    record.picked.clear();
    record.sent_write = 0;
    record.written = 0;
    record.process = ChatProcess::Starting;
    record.generation_trust = None;
    let trust = record.trust.take();
    let failure = record.failure.take();
    let unshown = failure.is_some_and(|why| why.unshown());
    record.unfound = trust.filter(|_| unshown || record.not_found);
    record.not_found = false;
    record.open = None;
    record.awaiting_turn = None;
    record.setup_host = None;
    record.tool_process = None;
    record.started = false;
    record.reported.permission = None;
    record.work = None;
    record.baseline = None;
    record.features = None;
    record.models = None;
    record.context = None;
    record.waits_tool = false;
    record.clear_stop();
}

/// What the tool is started with counts from here on. That its record may hold an instruction
/// stays known after the user has decided about that one: it is never replaced by a new one.
pub(super) fn opened_with(record: &mut ChatRecord, open: Open) {
    if let (Some(stored), Some(recalled)) = (&mut record.conversation, &open.conversation)
        && stored.id == recalled.id
    {
        stored.used |= recalled.used;
    }
    record.open = Some(open);
}

/// Generation 0 ended before a tool was started: nothing can be opened again, so what was to be
/// sent is taken back. The text stays in the task's prompt.
pub(crate) fn never_started(
    tx: &Transaction<'_>,
    task: &mut AgentTask,
    failure: Option<ChatFailure>,
) -> rusqlite::Result<()> {
    let ReadChat::Found(mut chat) = chats::read(tx, &task.id)? else {
        return Ok(());
    };
    take_back(tx, &mut chat)?;
    if failure.is_some() {
        chat.record.failure = failure;
    }
    chats::update(tx, &chat)?;
    let (waiting, unknown) = chats::waiting(tx, &task.id)?;
    task.chat = Some(ChatSummary {
        generation: chat.generation,
        process: ChatProcess::Off,
        waiting,
        unknown,
    });
    Ok(())
}

/// What waits to be sent is taken back, and nothing runs.
pub(super) fn take_back(tx: &Transaction<'_>, chat: &mut ChatRow) -> rusqlite::Result<()> {
    for mut row in chats::unfinished(tx, &chat.id)? {
        if row.state == InstructionState::Queued {
            row.state = InstructionState::Withdrawn;
            if let Some(stored) = &mut row.stored {
                stored.at_ms = now_ms();
            }
            chats::put_instruction(tx, chat, &row)?;
        }
    }
    chat.record.process = ChatProcess::Off;
    chat.record.direct = None;
    Ok(())
}

impl AgentsService {
    /// Works out the values of the opening, writes the start file and starts the host.
    pub(super) async fn launch(
        &self,
        chat: &ChatRow,
        task: &AgentTask,
        once: Option<super::wire::TrustAnswer>,
        admitted: Option<ResolvedCommand>,
    ) -> std::result::Result<HostTarget, LaunchError> {
        let target = HostTarget {
            socket: self.paths.agent_socket(&task.id, chat.generation),
            task: task.id.clone(),
            generation: chat.generation,
        };
        let length = target.socket.as_os_str().len();
        if length > SOCKET_PATH {
            tracing::error!(agent = %task.id, length, "the socket path of a host is too long");
            return Err(LaunchError::SocketTooLong);
        }
        let until = Instant::now() + self.opening_limit();
        let start = self
            .opening(until, chat, task, &target, once, admitted)
            .await?;
        let path = self.paths.host_start_file(&task.id, chat.generation);
        if let Err(error) = start::write(&path, &start) {
            tracing::error!(agent = %task.id, kind = ?error.kind(), "cannot write a start file");
            let _ = std::fs::remove_file(&path);
            return Err(LaunchError::refused());
        }
        match self.start_host(task, chat).await {
            Ok(()) => Ok(target),
            Err(error) => {
                // The profile's command in it can hold a token.
                if !matches!(error, LaunchError::NoAnswer) {
                    let _ = std::fs::remove_file(&path);
                }
                Err(error)
            }
        }
    }

    /// The instructions whose delivery only the tool's own record can tell.
    async fn unconfirmed(&self, id: &str) -> Result<Vec<String>> {
        let id = id.to_owned();
        let rows = self.db.read(move |tx| chats::unfinished(tx, &id)).await;
        let rows = rows.internal("read instructions")?;
        Ok(rows
            .into_iter()
            .filter(|row| row.state == InstructionState::Unknown)
            .map(|row| row.id)
            .collect())
    }

    /// The one way to the values of an opening. What is stored counts from then on: the running
    /// tool writes its own record, and working them out again would disagree with its arguments.
    async fn opening(
        &self,
        until: Instant,
        chat: &ChatRow,
        task: &AgentTask,
        target: &HostTarget,
        once: Option<super::wire::TrustAnswer>,
        admitted: Option<ResolvedCommand>,
    ) -> std::result::Result<StartFile, LaunchError> {
        let (id, generation) = (task.id.as_str(), chat.generation);
        let (profile, family) = self
            .chat_profile(task, &chat.record.tool)
            .map_err(|_| LaunchError::refused())?;
        // The profile may have changed since the start was admitted.
        if let Some(text) = unusable(family, &profile.command) {
            let text = text.to_owned();
            return Err(LaunchError::Refused { text });
        }
        let tool = adapter::tool(family);
        let mut check = self
            .child_check(chat, task, family, &profile.command)
            .await?;
        let chat = &self.last_look(chat, task, once, check.as_mut()).await?;
        let folder = PathBuf::from(&chat.record.folder);
        let home = self.paths.home.clone();
        let command = profile.command.clone();
        let late = |_| {
            tracing::warn!(agent = %id, generation, "the opening values took too long");
            LaunchError::refused()
        };
        let unsettled = self
            .unconfirmed(id)
            .await
            .map_err(|_| LaunchError::refused())?;
        let (mut open, problem) = recalled(
            until,
            tool,
            open_of(
                chat,
                unsettled,
                capabilities::ignored_names(family, &command),
            ),
            folder.clone(),
            home.clone(),
            command.clone(),
        )
        .await
        .map_err(late)?;
        if let Some(kind) = problem {
            tracing::warn!(agent = %id, generation, kind, "the tool's record was not read");
        }
        if family == Family::Pi
            && let Some(reason) = adapter::pi::refused_resume(&open)
        {
            return Err(LaunchError::Refused {
                text: reason.into(),
            });
        }
        let mut kept = open.clone();
        let delegate = self.for_opening(family, id, generation, &profile);
        // Looked up once: a login shell that gives no answer is not asked twice.
        let found = match admitted {
            Some(tool) => Ok(Some(tool)),
            None => self.resolve_chat_tool(&profile).await,
        };
        let seen = found.as_ref().ok().cloned().flatten();
        let (features, mut version) = self.starting_tool(id, &profile, seen.clone(), family).await;
        if family == Family::Omp && open.trust == adapter::FolderSettings::Without {
            version = guard::selector(&profile, seen, version, &self.paths.data_dir, &home, until)
                .await?;
            self.chats.probes.guarded(id, &version);
        }
        let stored = self
            .chat_write(id, generation, move |tx, chat, task| {
                let attached = delegate(tx, task).internal("read delegation for opening")?;
                kept.delegate = attached.clone();
                opened_with(&mut chat.record, kept);
                chat.record.features = features;
                // Until the tool says its own.
                chat.record.version = version;
                Ok(attached)
            })
            .await;
        let Ok(ChatWrite::Done(attached)) = stored else {
            return Err(LaunchError::refused());
        };
        open.delegate = attached;
        let asked = {
            let (open, folder, command) = (open.clone(), folder.clone(), command.clone());
            call_tool(until, move || {
                let variables = tool.environment(&place(&folder, &home, &command), &open);
                (
                    variables,
                    tool.arguments(&open),
                    tool.start_apart(open.trust),
                )
            })
            .await
        };
        let (variables, arguments, apart) = asked.map_err(late)?;
        let variables = variables.map_err(|error: io::Error| {
            tracing::warn!(agent = %id, generation, kind = ?error.kind(), "no variables for the tool");
            LaunchError::no_variables(error.kind())
        })?;
        let found = found.map_err(|_| super::trust::missing_tool(check.is_some()))?;
        let direct = check
            .as_ref()
            .and_then(|_| found.as_ref().map(|f| f.program.clone()));
        let mut line = tool_line(&profile, found, &arguments);
        // Right before the start file is written.
        if let (true, ToolCommand::Line(tool)) = (apart, &line.tool) {
            let empty =
                apart::ready(&self.paths.data_dir).map_err(|text| LaunchError::Refused { text })?;
            line.tool = apart::line(&empty, tool).into();
        }
        let check = match check {
            Some(guard) => guard.finish(until, profile, direct, chat).await?,
            None => None,
        };
        Ok(StartFile {
            ask: self.ask_start(id, &open, tool.delegates()),
            check,
            protocol: PROTOCOL,
            socket: target.socket.clone(),
            folder,
            prepare: chat.record.prepare.clone(),
            tool: line.tool,
            path: line.path,
            environment: variables
                .into_iter()
                .map(|(name, value)| (name.to_owned(), value))
                .collect(),
        })
    }

    /// The host has started when its standard error closes while it lives.
    async fn start_host(
        &self,
        task: &AgentTask,
        chat: &ChatRow,
    ) -> std::result::Result<(), LaunchError> {
        let (generation, instance) = (chat.generation, self.paths.instance.as_str());
        let mut command = if self.use_scope {
            let mut command = Command::new("systemd-run");
            command
                .args(["--user", "--scope", "--quiet", "--collect"])
                .args([
                    "--expand-environment=no",
                    "-p",
                    "TimeoutStopSec=5s",
                    "--unit",
                ])
                .arg(AgentScope::unit(instance, &task.id, generation))
                .args(["--", &self.devbox_bin]);
            command
        } else {
            Command::new(&self.devbox_bin)
        };
        command
            .current_dir(&chat.record.folder)
            .args(["--instance", instance, "agent-host", "--task", &task.id])
            .args(["--generation", &generation.to_string()])
            .env("DEVBOX_BIN", &self.devbox_bin)
            .env("DEVBOX_AGENT_ID", &task.id)
            .env("DEVBOX_INSTANCE", instance)
            .env("DEVBOX_PORT", task.port.to_string())
            .env_remove("DEVBOX_AGENT_LAUNCH")
            .env_remove("DEVBOX_PROMPT_FILE")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        if std::env::var_os("XDG_RUNTIME_DIR").is_none_or(|value| value.is_empty()) {
            let uid = devbox_harness::client::own_uid();
            command.env("XDG_RUNTIME_DIR", format!("/run/user/{uid}"));
        }
        let mut child = command.spawn().map_err(|error| LaunchError::Failed {
            output: format!("cannot start the host: {}", error.kind()),
        })?;
        if let Some(pid) = child.id().and_then(|pid| i32::try_from(pid).ok()) {
            self.chats.started(&task.id, generation, pid);
        }
        let stderr = child.stderr.take();
        let (closed, said) = oneshot::channel();
        // Read to the end also when nobody waits any more: a later message must not meet a
        // closed pipe.
        tokio::spawn(async move {
            let mut kept = Vec::new();
            if let Some(mut stderr) = stderr {
                let mut chunk = [0; 1024];
                while let Ok(read @ 1..) = stderr.read(&mut chunk).await {
                    let room = SAID.saturating_sub(kept.len());
                    kept.extend_from_slice(&chunk[..read.min(room)]);
                }
            }
            let _ = closed.send(kept);
        });
        let deadline = Instant::now() + TAKE_OVER;
        let said = match timeout_at(deadline, said).await {
            Ok(said) => said.unwrap_or_default(),
            Err(_) => {
                self.reap(&task.id, generation, child);
                return Err(LaunchError::NoAnswer);
            }
        };
        // A host that took over said nothing. One that failed is about to end.
        let patience = Duration::from_millis(if said.is_empty() { 20 } else { 2000 });
        match timeout(patience, child.wait()).await {
            Ok(Ok(status)) if !status.success() => {
                self.chats.ended(&task.id, generation);
                let mut output = clean(String::from_utf8_lossy(&said).trim_end());
                output.truncate(output.floor_char_boundary(SAID));
                Err(LaunchError::Failed { output })
            }
            _ => {
                self.reap(&task.id, generation, child);
                self.reached(Fault::HostStarted);
                Ok(())
            }
        }
    }

    /// Waits for a host that may outlive the daemon. Not tracked, or ending would wait for it.
    fn reap(&self, id: &str, generation: u32, mut child: tokio::process::Child) {
        let chats = self.chats.hosts_handle();
        let id = id.to_owned();
        tokio::spawn(async move {
            let _ = child.wait().await;
            chats.ended(&id, generation);
        });
    }

    /// Takes back a generation that may still be starting. The start file goes first, so that a
    /// host that comes up late ends by itself; then its scope is stopped, or without scopes the
    /// child is told to end.
    pub(super) async fn withdraw_start(&self, id: &str, generation: u32) -> Result<()> {
        match std::fs::remove_file(self.paths.host_start_file(id, generation)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                return Err(error).internal("remove a start file");
            }
            _ => {}
        }
        self.stop_scope(id, generation).await?;
        if !self.use_scope
            && let Some(pid) = self.chats.host(id, generation)
        {
            end_process(pid);
        }
        Ok(())
    }
}

pub(super) fn end_process(pid: i32) {
    let pid = nix::unistd::Pid::from_raw(pid);
    let _ = nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGTERM);
}
