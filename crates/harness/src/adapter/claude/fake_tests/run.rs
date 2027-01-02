//! The adapter and `fake-claude.py` talking over real pipes, the way the daemon joins them.

use crate::adapter::claude::Claude;
use crate::adapter::tests::Contract;
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};
use tempfile::TempDir;

/// The request whose answer is the last line that is read.
const DEAF: &str = "deaf";
/// How long a line, or the end of the fake, is waited for. A bound, never a measurement.
const PATIENCE: Duration = Duration::from_secs(10);

/// The folders of one conversation, kept for the processes that open it after each other: `H` of
/// the fake, the work folder, and a home so that nothing falls back to the real one.
pub(super) struct Folders {
    pub home: TempDir,
    pub work: TempDir,
    user: TempDir,
}

impl Folders {
    pub fn new(script: Value) -> Self {
        let folder = || TempDir::new().expect("folder");
        let folders = Self {
            home: folder(),
            work: folder(),
            user: folder(),
        };
        folders.script(script);
        folders
    }

    pub fn script(&self, script: Value) {
        let path = self.home.path().join("fake.json");
        std::fs::write(path, script.to_string()).expect("fake.json");
    }

    /// What a command wrote into the work folder.
    pub fn marker(&self, name: &str) -> Option<String> {
        std::fs::read_to_string(self.work.path().join(name)).ok()
    }

    /// Every entry of `fake-received.jsonl`, of all processes.
    pub fn received(&self) -> Vec<Value> {
        let path = self.home.path().join("fake-received.jsonl");
        let text = std::fs::read_to_string(path).expect("received");
        text.lines()
            .map(|line| serde_json::from_str(line).expect("JSON"))
            .collect()
    }

    /// The lines of one `type` the fake received.
    pub fn got(&self, kind: &str) -> Vec<Value> {
        let lines = self
            .received()
            .into_iter()
            .map(|entry| entry["line"].clone());
        lines.filter(|line| line["type"] == kind).collect()
    }
}

/// How a process is started: what the daemon knows of the conversation and the profile.
pub(super) struct Launch {
    /// The words of the profile's command after `claude`.
    pub words: &'static [&'static str],
    pub generation: u32,
    pub settings: ChosenSettings,
    pub conversation: Option<Conversation>,
    pub unsettled: Vec<String>,
}

impl Default for Launch {
    fn default() -> Self {
        Self {
            words: &[],
            generation: 1,
            settings: ChosenSettings::default(),
            conversation: None,
            unsettled: Vec::new(),
        }
    }
}

impl Launch {
    pub fn permission(permission: &str) -> Self {
        Self {
            settings: ChosenSettings {
                permission: Some(permission.into()),
                ..ChosenSettings::default()
            },
            ..Self::default()
        }
    }
}

pub(super) struct Run {
    adapter: Box<dyn Adapter>,
    contract: Contract,
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<(Stream, Vec<u8>)>,
    /// Tells the reader of the output to close its pipe at the answer to `DEAF`.
    deaf: Arc<AtomicBool>,
    closed: Receiver<()>,
    status: Option<ExitStatus>,
    /// Every event, in order, and how many of them `until` has looked at.
    pub events: Vec<Event>,
    seen: usize,
    /// The lines of the fake, the lines the adapter wrote and the process steps it asked for.
    pub out: Vec<Value>,
    pub wrote: Vec<Value>,
    pub process: Vec<ProcessStep>,
    /// The id a new conversation gets.
    pub fresh: String,
    /// What the fake was started with.
    pub args: Vec<String>,
    generation: u32,
    instructions: u32,
}

impl Run {
    pub fn start(folders: &Folders, launch: Launch) -> Self {
        let generation = launch.generation;
        let fresh = format!("11111111-2222-4333-8444-{generation:012}");
        let work = folders.work.path();
        let home = folders.home.path();
        let mut open = Open {
            generation,
            folder: work.to_owned(),
            conversation: launch.conversation,
            fresh: fresh.clone(),
            settings: launch.settings,
            reported: ReportedSettings::default(),
            tokens: None,
            trust: FolderSettings::NotAsked,
            shown: Vec::new(),
            unsettled: launch.unsettled,
            ignored: Vec::new(),
            client: "0.0.0".into(),
            ..Open::default()
        };
        let command = ["claude"]
            .iter()
            .chain(launch.words)
            .copied()
            .collect::<Vec<_>>()
            .join(" ");
        let var = |name: &str| (name == "CLAUDE_CONFIG_DIR").then(|| OsString::from(home));
        let place = Place {
            folder: work,
            home: folders.user.path(),
            var: &var,
            command: &command,
        };
        Claude.recall(&mut open, &place).expect("recall");
        let args: Vec<String> = launch
            .words
            .iter()
            .map(|word| (*word).to_owned())
            .chain(Claude.arguments(&open))
            .collect();
        let mut child = std::process::Command::new("python3")
            .arg(fake())
            .args(&args)
            .env("CLAUDE_CONFIG_DIR", home)
            .env("HOME", folders.user.path())
            .current_dir(work)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("python3");
        let stdin = child.stdin.take();
        let (send, lines) = channel();
        let (say_closed, closed) = channel();
        let deaf = Arc::new(AtomicBool::new(false));
        let out = child.stdout.take().expect("stdout");
        read(
            Stream::Out,
            Box::new(out),
            send.clone(),
            Some((deaf.clone(), say_closed)),
        );
        let err = child.stderr.take().expect("stderr");
        read(Stream::Err, Box::new(err), send, None);
        let adapter = Claude.open(open);
        let mut run = Self {
            adapter,
            contract: Contract::default(),
            child,
            stdin,
            lines,
            deaf,
            closed,
            status: None,
            events: Vec::new(),
            seen: 0,
            out: Vec::new(),
            wrote: Vec::new(),
            process: Vec::new(),
            fresh,
            args,
            generation,
            instructions: 0,
        };
        run.give(Input::Started);
        run
    }

    /// One step, with its writes and process step done. The events of it and of its writes.
    pub fn give(&mut self, input: Input<'_>) -> Vec<Event> {
        let step = self.adapter.step(input.clone());
        self.contract.see(&input, &step).expect("contract");
        let from = self.events.len();
        self.events.extend(step.events);
        for write in step.writes {
            let sent = self.send(&write.bytes);
            if sent {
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
        self.events[from..].to_vec()
    }

    /// Writes past the adapter too.
    pub fn send(&mut self, bytes: &[u8]) -> bool {
        self.stdin
            .as_mut()
            .is_some_and(|stdin| stdin.write_all(bytes).is_ok())
    }

    /// SIGTERM, past the adapter.
    pub fn terminate(&self) {
        self.signal(rustix::process::Signal::TERM);
    }

    fn signal(&self, signal: rustix::process::Signal) {
        let pid = rustix::process::Pid::from_child(&self.child);
        // It may have ended by itself.
        let _ = rustix::process::kill_process(pid, signal);
    }

    fn feed(&mut self, stream: Stream, bytes: &[u8]) {
        if stream == Stream::Out {
            self.out
                .push(serde_json::from_slice(bytes).expect("a line of the fake"));
        }
        self.give(Input::Line { stream, bytes });
    }

    /// Feeds lines until the fake has written one that `wanted` accepts.
    pub fn line(&mut self, wanted: impl Fn(&Value) -> bool) {
        while !self.out.iter().any(&wanted) {
            let (stream, bytes) = self.lines.recv_timeout(PATIENCE).expect("a line");
            self.feed(stream, &bytes);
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
            let (stream, bytes) = self.lines.recv_timeout(PATIENCE).unwrap_or_else(|_| {
                panic!(
                    "the fake is silent after {:?}; last lines {:?}",
                    &self.events[from..],
                    &self.out[self.out.len().saturating_sub(4)..]
                )
            });
            self.feed(stream, &bytes);
        }
    }

    pub fn opened(&mut self) -> Vec<Event> {
        self.until(|event| matches!(event, Event::Opened { .. } | Event::OpenFailed(_)))
    }

    /// The end of the next turn that ends.
    pub fn ended(&mut self) -> (String, TurnEnd) {
        let events = self.until(|event| matches!(event, Event::TurnEnded { .. }));
        match events.last() {
            Some(Event::TurnEnded { turn, end }) => (turn.clone(), end.clone()),
            _ => unreachable!(),
        }
    }

    /// The next card: its request, what it shows and its turn.
    pub fn request(&mut self) -> (String, ChatRequest, Option<String>) {
        let is_card = |event: &Event| {
            matches!(event, Event::Item(item)
                if item.open && matches!(item.body, ChatItemBody::Request(_)))
        };
        let events = self.until(is_card);
        match events.last() {
            Some(Event::Item(ItemUpdate {
                turn,
                body: ChatItemBody::Request(card),
                ..
            })) => (card.id.clone(), card.as_ref().clone(), turn.clone()),
            _ => unreachable!(),
        }
    }

    /// The text of the next closed answer.
    pub fn answer_text(&mut self) -> String {
        let is_answer = |event: &Event| {
            matches!(event, Event::Item(item)
                if !item.open && matches!(item.body, ChatItemBody::Answer { .. }))
        };
        match self.until(is_answer).pop() {
            Some(Event::Item(ItemUpdate {
                body: ChatItemBody::Answer { text, .. },
                ..
            })) => text,
            _ => unreachable!(),
        }
    }

    /// The id the next instruction will have.
    fn next_id(&mut self) -> String {
        self.instructions += 1;
        format!(
            "22222222-2222-4333-8444-{:04}{:08}",
            self.generation, self.instructions
        )
    }

    /// Instructs; the id of the instruction.
    pub fn say(&mut self, text: &str) -> String {
        let id = self.next_id();
        self.give(Input::Do(Command::Instruct {
            id: id.clone(),
            content: ChatContent::Text {
                text: text.into(),
                images: vec![],
            },
            settings: ChosenSettings::default(),
            images: vec![],
        }));
        id
    }

    /// Sends into the running turn.
    pub fn steer(&mut self, turn: &str, text: &str) -> String {
        let id = self.next_id();
        self.give(Input::Do(Command::Steer {
            id: id.clone(),
            turn: turn.into(),
            content: ChatContent::Text {
                text: text.into(),
                images: vec![],
            },
        }));
        id
    }

    pub fn answer(&mut self, request: &str, answer: ChatAnswer) -> Vec<Event> {
        let request = request.to_owned();
        self.give(Input::Do(Command::Answer { request, answer }))
    }

    pub fn choose(&mut self, request: &str, choice: ChatChoice) -> Vec<Event> {
        self.answer(request, ChatAnswer::Choice { choice })
    }

    pub fn interrupt(&mut self, turn: &str) {
        self.give(Input::Do(Command::Interrupt { turn: turn.into() }));
    }

    /// Waits for a command of the fake to have written `name` in its folder.
    pub fn wait_for_file(&self, folders: &Folders, name: &str) {
        let limit = Instant::now() + PATIENCE;
        while folders.marker(name).is_none() {
            assert!(Instant::now() < limit, "no {name}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Both outputs gone and the process too.
    pub fn finish(&mut self) -> (Option<i32>, Option<i32>) {
        loop {
            match self.lines.recv_timeout(PATIENCE) {
                Ok((stream, bytes)) => self.feed(stream, &bytes),
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => panic!("the fake did not end"),
            }
        }
        let status = self.child.wait().expect("wait");
        self.status = Some(status);
        let (code, signal) = {
            use std::os::unix::process::ExitStatusExt;
            (status.code(), status.signal())
        };
        self.give(Input::Ended { code, signal });
        self.contract.finish().expect("contract");
        (code, signal)
    }

    /// Ends the conversation as the daemon does; the exit code.
    pub fn close(&mut self) -> Option<i32> {
        self.give(Input::Close);
        self.finish().0
    }

    /// Closes the pipe to read the output from and the one to write the input into, without the
    /// adapter.
    pub fn stop_listening(&mut self) {
        self.deaf.store(true, Ordering::SeqCst);
        // The reader is blocked until a line comes, so one is asked for.
        let ask = json!({"type": "control_request", "request_id": DEAF,
            "request": {"subtype": "get_context_usage"}});
        assert!(self.send(format!("{ask}\n").as_bytes()), "written");
        self.closed.recv_timeout(PATIENCE).expect("closed");
        self.stdin = None;
    }

    /// The exit code, waiting at most `limit` for it.
    pub fn exit_within(&mut self, limit: Duration) -> Option<i32> {
        let status = self.wait_within(limit);
        status.expect("the fake goes on").code()
    }

    fn wait_within(&mut self, limit: Duration) -> Option<ExitStatus> {
        let end = Instant::now() + limit;
        loop {
            self.status = self
                .status
                .or_else(|| self.child.try_wait().expect("state"));
            if self.status.is_some() || Instant::now() >= end {
                return self.status;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        // Only the process that was started here is signalled.
        if self.wait_within(Duration::ZERO).is_none() {
            self.signal(rustix::process::Signal::TERM);
            if self.wait_within(Duration::from_secs(2)).is_none() {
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

pub(super) fn fake() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/claude/fake-claude.py")
}

/// Sends each line of `pipe`. With `deaf` set, the pipe is closed at the answer to `DEAF`, and that
/// is told.
fn read(
    stream: Stream,
    pipe: Box<dyn Read + Send>,
    send: Sender<(Stream, Vec<u8>)>,
    deaf: Option<(Arc<AtomicBool>, Sender<()>)>,
) {
    std::thread::spawn(move || {
        let mut lines = BufReader::new(pipe).split(b'\n');
        for line in lines.by_ref() {
            let Ok(line) = line else {
                return;
            };
            if let Some((set, told)) = &deaf
                && set.load(Ordering::SeqCst)
                && serde_json::from_slice::<Value>(&line)
                    .is_ok_and(|line| line["response"]["request_id"] == DEAF)
            {
                drop(lines);
                let _ = told.send(());
                return;
            }
            if send.send((stream, line)).is_err() {
                return;
            }
        }
    });
}
