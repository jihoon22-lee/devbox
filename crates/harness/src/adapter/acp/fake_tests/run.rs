//! The adapters and `fake-acp.py` talking over real pipes, the way the daemon joins them.

use crate::adapter::tests::Contract;
use crate::adapter::*;
use crate::model::*;
use serde_json::{Map, Value};
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};
use tempfile::TempDir;

/// How long a line, or the end of the fake, is waited for. A bound, never a measurement.
pub(super) const PATIENCE: Duration = Duration::from_secs(10);

/// The folders of one conversation, kept for the processes that open it after each other: a link
/// to the fake under the tool's own name, the fake's `--dir`, the work folder, and a home so that
/// nothing falls back to the real one.
pub(super) struct Folders {
    root: TempDir,
    pub family: Family,
}

impl Folders {
    pub fn new(family: Family) -> Self {
        let root = TempDir::new().expect("folder");
        for name in ["bin", "fake", "work", "other", "home"] {
            std::fs::create_dir(root.path().join(name)).expect("folder");
        }
        let folders = Self { root, family };
        std::os::unix::fs::symlink(fake(), folders.program()).expect("a link");
        folders
    }

    /// The adapter knows OpenCode by the name of its program.
    fn program(&self) -> PathBuf {
        let name = match self.family {
            Family::OpenCode => "opencode",
            Family::Registered => "goose",
            _ => "agy",
        };
        self.root.path().join("bin").join(name)
    }

    /// The words of the profile's command after the program.
    fn words(&self) -> Vec<String> {
        let tool = match self.family {
            Family::OpenCode => "opencode",
            Family::Registered => "plain",
            _ => "antigravity",
        };
        let dir = self.root.path().join("fake");
        let dir = dir.to_str().expect("a path");
        ["--as", tool, "--dir", dir].map(str::to_owned).to_vec()
    }

    pub fn work(&self) -> PathBuf {
        self.root.path().join("work")
    }

    /// A folder without anything of the conversation.
    pub fn other(&self) -> PathBuf {
        self.root.path().join("other")
    }

    fn home(&self) -> PathBuf {
        self.root.path().join("home")
    }

    /// The fake as the tool with these arguments, in the work folder.
    pub fn command(&self, arguments: &[String]) -> std::process::Command {
        let mut command = std::process::Command::new(self.program());
        command
            .args(self.words())
            .args(arguments)
            .env("HOME", self.home())
            .current_dir(self.work());
        command
    }

    /// `fake.json`, for the processes that start from now on.
    pub fn script(&self, script: &Value) {
        let path = self.root.path().join("fake").join("fake.json");
        std::fs::write(path, script.to_string()).expect("fake.json");
    }

    /// What a command wrote into the work folder.
    pub fn marker(&self, name: &str) -> Option<String> {
        std::fs::read_to_string(self.work().join(name)).ok()
    }

    /// The entries of `received.jsonl`, of all processes.
    pub fn received(&self) -> Vec<Value> {
        let path = self.root.path().join("fake").join("received.jsonl");
        let text = std::fs::read_to_string(path).expect("received");
        let lines = text.lines();
        lines
            .map(|line| serde_json::from_str(line).expect("JSON"))
            .collect()
    }

    /// What the only conversation was told, of `conversations.json`.
    pub fn texts(&self) -> Vec<String> {
        let path = self.root.path().join("fake").join("conversations.json");
        let kept = std::fs::read(path).expect("conversations");
        let kept: Map<String, Value> = serde_json::from_slice(&kept).expect("JSON");
        let texts = kept.values().next().expect("a conversation")["texts"].clone();
        serde_json::from_value(texts).expect("texts")
    }

    /// Waits until a program of this name runs in the work folder.
    pub fn wait_for(&self, program: &str) {
        let limit = Instant::now() + PATIENCE;
        let runs = |pid: &u32| {
            let name = std::fs::read_to_string(format!("/proc/{pid}/comm"));
            name.is_ok_and(|name| name.trim() == program)
        };
        while !self.processes().iter().any(runs) {
            assert!(Instant::now() < limit, "no {program}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Waits until nothing runs in the work folder: what was killed takes a moment to go.
    pub fn wait_until_empty(&self) {
        let limit = Instant::now() + PATIENCE;
        while let left @ [_, ..] = &self.processes()[..] {
            assert!(Instant::now() < limit, "{left:?} still run");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// The processes that run in the work folder: nobody else's do.
    pub fn processes(&self) -> Vec<u32> {
        let work = self.work();
        let entries = std::fs::read_dir("/proc").expect("processes").flatten();
        let numbers = entries.filter_map(|entry| entry.file_name().to_str()?.parse().ok());
        numbers
            // One that has ended has no folder any more.
            .filter(|pid| {
                std::fs::read_link(format!("/proc/{pid}/cwd")).is_ok_and(|cwd| cwd == work)
            })
            .collect()
    }

    /// The same once no more than `left` of them run, or after two seconds: one that was killed
    /// is still there for a moment.
    pub fn processes_left(&self, left: usize) -> Vec<u32> {
        let limit = Instant::now() + Duration::from_secs(2);
        loop {
            let found = self.processes();
            if found.len() <= left || Instant::now() >= limit {
                return found;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Folders {
    /// Whatever a failed test left running ends here.
    fn drop(&mut self) {
        for pid in self.processes() {
            let pid = i32::try_from(pid)
                .ok()
                .and_then(rustix::process::Pid::from_raw);
            if let Some(pid) = pid {
                let _ = rustix::process::kill_process(pid, rustix::process::Signal::KILL);
            }
        }
    }
}

/// How a process is started: what the daemon knows of the conversation and the profile.
#[derive(Clone, Default)]
pub(super) struct Launch {
    pub conversation: Option<Conversation>,
    pub settings: ChosenSettings,
    pub reported: ReportedSettings,
    /// Without the variables of the adapter.
    pub bare: bool,
    /// Another folder than the work folder.
    pub folder: Option<PathBuf>,
}

pub(super) struct Run {
    adapter: Box<dyn Adapter>,
    contract: Contract,
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<(Stream, Vec<u8>)>,
    status: Option<ExitStatus>,
    /// When the adapter wants to be woken if nothing comes until then.
    wake: Option<Instant>,
    /// Every event, in order, and how many of them `until` has looked at.
    pub events: Vec<Event>,
    seen: usize,
    /// The lines of the fake that are JSON, those the adapter wrote and the process steps it
    /// asked for.
    pub out: Vec<Value>,
    pub wrote: Vec<Value>,
    pub process: Vec<ProcessStep>,
    /// For each other line, how long the adapter then wanted to wait for the next one.
    pub plain: Vec<Option<Duration>>,
    instructions: u32,
}

impl Run {
    pub fn start(folders: &Folders, launch: Launch) -> Self {
        let tool = tool(folders.family);
        let work = launch.folder.unwrap_or_else(|| folders.work());
        let home = folders.home();
        let mut open = Open {
            generation: 1,
            folder: work.clone(),
            conversation: launch.conversation,
            settings: launch.settings,
            reported: launch.reported,
            trust: FolderSettings::NotAsked,
            client: "0.0.0".into(),
            ..Open::default()
        };
        let mut command = vec![folders.program().to_str().expect("a path").to_owned()];
        command.extend(folders.words());
        let command = command.join(" ");
        let var = |name: &str| (name == "HOME").then(|| OsString::from(&home));
        let place = Place {
            folder: &work,
            home: &home,
            var: &var,
            command: &command,
        };
        tool.recall(&mut open, &place).expect("recall");
        let mut command = folders.command(&tool.arguments(&open));
        if !launch.bare {
            command.envs(tool.environment(&place, &open).expect("the variables"));
        }
        let mut child = command
            .current_dir(&work)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("python3");
        let stdin = child.stdin.take();
        let (send, lines) = channel();
        let out = child.stdout.take().expect("stdout");
        read(Stream::Out, out, send.clone());
        read(Stream::Err, child.stderr.take().expect("stderr"), send);
        let mut run = Self {
            adapter: tool.open(open),
            contract: Contract::default(),
            child,
            stdin,
            lines,
            status: None,
            wake: None,
            events: Vec::new(),
            seen: 0,
            out: Vec::new(),
            wrote: Vec::new(),
            process: Vec::new(),
            plain: Vec::new(),
            instructions: 0,
        };
        run.give(Input::Started);
        run
    }

    /// One step, with its writes and process step done.
    pub fn give(&mut self, input: Input<'_>) {
        let step = self.adapter.step(input.clone());
        self.contract.see(&input, &step).expect("contract");
        self.wake = self.adapter.wake().map(|after| Instant::now() + after);
        self.events.extend(step.events);
        for write in step.writes {
            let stdin = self.stdin.as_mut();
            if stdin.is_some_and(|stdin| stdin.write_all(&write.bytes).is_ok()) {
                let line = serde_json::from_slice(&write.bytes).expect("a line of ours");
                self.wrote.push(line);
                self.give(Input::Wrote(write.id));
            } else {
                self.give(Input::NotWritten(write.id));
            }
        }
        if let Some(process) = step.process {
            self.process.push(process);
            match process {
                ProcessStep::CloseInput => self.stdin = None,
                ProcessStep::Terminate => self.signal(rustix::process::Signal::TERM),
                ProcessStep::Kill => self.signal(rustix::process::Signal::KILL),
            }
        }
    }

    pub fn act(&mut self, command: Command) {
        self.give(Input::Do(command));
    }

    fn signal(&self, signal: rustix::process::Signal) {
        let pid = rustix::process::Pid::from_child(&self.child);
        // It may have ended by itself.
        let _ = rustix::process::kill_process(pid, signal);
    }

    /// The next line, or a `Wake` once it has been silent for as long as the adapter said.
    /// `false`: both outputs are closed.
    fn next(&mut self) -> bool {
        let now = Instant::now();
        let limit = now + PATIENCE;
        let until = self.wake.map_or(limit, |wake| wake.min(limit));
        match self.lines.recv_timeout(until.duration_since(now)) {
            Ok((stream, bytes)) => {
                let line = serde_json::from_slice(&bytes).ok();
                let plain = stream == Stream::Out && line.is_none();
                self.out.extend(line);
                let bytes = &bytes;
                self.give(Input::Line { stream, bytes });
                if plain {
                    self.plain.push(self.adapter.wake());
                }
                true
            }
            Err(RecvTimeoutError::Timeout) if until < limit => {
                self.give(Input::Wake);
                true
            }
            Err(RecvTimeoutError::Timeout) => panic!(
                "the fake is silent; last events {:?}, last lines {:?}",
                &self.events[self.events.len().saturating_sub(6)..],
                &self.out[self.out.len().saturating_sub(4)..]
            ),
            Err(RecvTimeoutError::Disconnected) => false,
        }
    }

    /// The events not yet looked at, up to the one that `last` accepts.
    pub fn until(&mut self, last: impl Fn(&Event) -> bool) -> Vec<Event> {
        let from = self.seen;
        loop {
            while self.seen < self.events.len() {
                self.seen += 1;
                if last(&self.events[self.seen - 1]) {
                    return self.events[from..self.seen].to_vec();
                }
            }
            assert!(
                self.next(),
                "the fake ended after {:?}",
                &self.events[from..]
            );
        }
    }

    fn next_id(&mut self) -> String {
        self.instructions += 1;
        format!("i{}", self.instructions)
    }

    pub fn say(&mut self, text: &str) {
        let id = self.next_id();
        self.act(Command::Instruct {
            id,
            content: ChatContent::Text {
                text: text.into(),
                images: vec![],
            },
            settings: ChosenSettings::default(),
            images: vec![],
        });
    }

    /// Sends into the running turn.
    pub fn steer(&mut self, turn: &str, text: &str) {
        let id = self.next_id();
        self.act(Command::Steer {
            id,
            turn: turn.into(),
            content: ChatContent::Text {
                text: text.into(),
                images: vec![],
            },
        });
    }

    pub fn choose(&mut self, request: &str, choice: ChatChoice) {
        self.act(Command::Answer {
            request: request.into(),
            answer: ChatAnswer::Choice { choice },
        });
    }

    /// Feeds what is left until the process has ended. Its exit code.
    pub fn finish(&mut self) -> Option<i32> {
        while self.next() {}
        let status = self.child.wait().expect("wait");
        self.status = Some(status);
        let signal = std::os::unix::process::ExitStatusExt::signal(&status);
        let code = status.code();
        self.give(Input::Ended { code, signal });
        code
    }

    /// Ends the conversation as the daemon does; the exit code.
    pub fn close(&mut self) -> Option<i32> {
        self.give(Input::Close);
        self.finish()
    }

    /// The lines of the fake with what each was about: the method of a request or notification,
    /// or of the request of ours that it answers.
    pub fn told(&self) -> Vec<(String, Value)> {
        let mut told = Vec::new();
        for line in &self.out {
            told.push((about(line, &self.wrote), line.clone()));
        }
        told
    }

    fn wait_within(&mut self, limit: Duration) -> bool {
        let end = Instant::now() + limit;
        loop {
            self.status = self
                .status
                .or_else(|| self.child.try_wait().expect("state"));
            if self.status.is_some() || Instant::now() >= end {
                return self.status.is_some();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        // Only the process that was started here is signalled.
        if !self.wait_within(Duration::ZERO) {
            self.signal(rustix::process::Signal::TERM);
            if !self.wait_within(Duration::from_secs(2)) {
                self.signal(rustix::process::Signal::KILL);
                let _ = self.child.wait();
            }
        }
        // Every run is held to the contract, however far it got.
        if !std::thread::panicking() {
            self.contract.finish().expect("contract");
        }
    }
}

/// The method of a line of a tool. `asked` are the lines it was sent.
pub(super) fn about(line: &Value, asked: &[Value]) -> String {
    let method = |line: &Value| line["method"].as_str().map(str::to_owned);
    method(line).unwrap_or_else(|| {
        let mut requests = asked.iter().filter(|sent| sent["method"].is_string());
        let request = requests.find(|sent| sent["id"] == line["id"]);
        let request = request.and_then(method).expect("a reply to a request");
        let outcome = line.as_object().map_or("", |line: &Map<_, _>| {
            if line.contains_key("error") {
                "error of "
            } else {
                "reply to "
            }
        });
        format!("{outcome}{request}")
    })
}

fn fake() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/acp/fake-acp.py")
}

/// Sends each line of `pipe`.
pub(super) fn read(
    stream: Stream,
    pipe: impl Read + Send + 'static,
    send: Sender<(Stream, Vec<u8>)>,
) {
    std::thread::spawn(move || {
        for line in BufReader::new(pipe).split(b'\n').map_while(Result::ok) {
            if send.send((stream, line)).is_err() {
                return;
            }
        }
    });
}
