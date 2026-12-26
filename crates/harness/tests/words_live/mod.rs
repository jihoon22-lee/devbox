//! One fake tool as a real process behind its own adapter.

mod acp;
mod asked;
mod programs;
mod rpc;
mod talks;
mod writers;

use devbox_harness::adapter::*;
use devbox_harness::model::*;
use serde_json::Value;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command as Process, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

/// A line that does not come by then fails the test.
pub const PATIENCE: Duration = Duration::from_secs(20);
/// How long a tool that was asked to end has before it is killed.
const END: Duration = Duration::from_secs(5);
pub const BOTH: [Family; 2] = [Family::Synthetic, Family::Codex];
pub const ALL: [Family; 7] = [
    Family::Synthetic,
    Family::Codex,
    Family::Claude,
    Family::OpenCode,
    Family::Antigravity,
    Family::Pi,
    Family::Omp,
];

pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}

/// Owned folders for one tool: its script or home, and the work folder.
pub struct Place {
    pub family: Family,
    /// Shared by two tools that are given the same script.
    pub home: Arc<tempfile::TempDir>,
    pub work: tempfile::TempDir,
}

impl Place {
    pub fn new(family: Family) -> Self {
        let place = Self {
            family,
            home: Arc::new(tempfile::tempdir().expect("home")),
            work: tempfile::tempdir().expect("work"),
        };
        std::fs::write(place.script(), r#"[{"on":"words"}]"#).expect("script");
        if !BOTH.contains(&family) {
            place.set_up(serde_json::json!({}));
        }
        place
    }

    pub fn script(&self) -> PathBuf {
        self.home.path().join("script.json")
    }

    /// What the tool knows beside the words. The synthetic one reads it in its script, the
    /// others in `fake.json`.
    pub fn set_up(&self, mut setup: Value) {
        if self.family == Family::Synthetic {
            setup["on"] = "words".into();
            let script = Value::Array(vec![setup]).to_string();
            std::fs::write(self.script(), script).expect("script");
            return;
        }
        setup["words"] = Value::Bool(true);
        std::fs::write(self.home.path().join("fake.json"), setup.to_string()).expect("setup");
    }

    pub fn folder(&self) -> PathBuf {
        self.work.path().canonicalize().expect("work")
    }

    /// What the tool wrote down of what it was given and did: nothing before it has started.
    pub fn record(&self) -> Vec<Value> {
        let name = match self.family {
            Family::Synthetic => "script.json.received.jsonl",
            Family::Codex | Family::Claude | Family::Pi | Family::Omp => "fake-received.jsonl",
            Family::OpenCode | Family::Antigravity => "received.jsonl",
            Family::Registered => unreachable!("it speaks no words"),
        };
        std::fs::read_to_string(self.home.path().join(name))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).expect("JSON"))
            .collect()
    }
}

/// The fake of this tool as a command, without what it is started for.
pub fn program(place: &Place) -> Process {
    let (flag, script, home) = match place.family {
        Family::Synthetic => {
            let mut process = Process::new("python3");
            process
                .arg(fixtures().join("synthetic/tool.py"))
                .arg(place.script());
            return process;
        }
        Family::OpenCode | Family::Antigravity => return acp::program(place),
        Family::Codex => ("-I", "codex/fake-codex.py", "CODEX_HOME"),
        Family::Claude => ("-I", "claude/fake-claude.py", "CLAUDE_CONFIG_DIR"),
        Family::Pi => ("-B", "pi/fake-pi.py", "PI_CODING_AGENT_DIR"),
        Family::Omp => ("-B", "omp/fake-omp.py", "PI_CODING_AGENT_DIR"),
        Family::Registered => unreachable!("it speaks no words"),
    };
    let mut process = Process::new("python3");
    process
        .arg(flag)
        .arg(fixtures().join(script))
        .env(home, place.home.path());
    process
}

/// The lines a tool says, as they come.
fn lines_of(stdout: ChildStdout) -> Receiver<String> {
    let (send, lines) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if send.send(line).is_err() {
                break;
            }
        }
    });
    lines
}

/// What the test answers in the host's place: the lines to write back.
type Heard = Box<dyn FnMut(&Value) -> Option<Vec<Value>>>;

type Rewrite = Box<dyn Fn(&mut Value) -> bool>;

/// What a test puts between the adapter and the tool: more arguments, a change of each line that
/// is written, and the lines it answers itself in place of the adapter.
pub struct Hook {
    pub profile: Vec<String>,
    pub delegate: Option<devbox_harness::delegate::Delegate>,
    pub extra: Vec<String>,
    pub sent: Option<Rewrite>,
    pub heard: Heard,
}

impl Default for Hook {
    fn default() -> Self {
        Self {
            profile: Vec::new(),
            delegate: None,
            extra: Vec::new(),
            sent: None,
            heard: Box::new(|_| None),
        }
    }
}

impl Hook {
    fn send(&self, stdin: &mut impl std::io::Write, bytes: &[u8]) {
        let Some(rewrite) = &self.sent else {
            return stdin.write_all(bytes).expect("write");
        };
        for line in bytes.split_inclusive(|b| *b == b'\n') {
            if let Ok(mut value) = serde_json::from_slice::<Value>(line)
                && rewrite(&mut value)
            {
                let end = line.trim_ascii_end().len();
                serde_json::to_writer(&mut *stdin, &value).expect("write");
                stdin.write_all(&line[end..]).expect("framing");
            } else {
                stdin.write_all(line).expect("write");
            }
        }
    }
}

#[test]
fn adapter_writes_keep_their_framing() {
    let bytes = b"{  }\r\n{\"x\": 1}";
    let mut sent = Vec::new();
    Hook::default().send(&mut sent, bytes);
    assert_eq!(sent, bytes);
    let hook = Hook {
        sent: Some(Box::new(|line| {
            if line["x"] != 1 {
                return false;
            }
            line["x"] = 2.into();
            true
        })),
        ..Hook::default()
    };
    sent.clear();
    hook.send(&mut sent, bytes);
    assert_eq!(sent, b"{  }\r\n{\"x\":2}");
}

pub struct Live {
    pub adapter: Box<dyn Adapter>,
    pub child: Child,
    /// `None` once it is closed.
    pub stdin: Option<ChildStdin>,
    pub lines: Receiver<String>,
    pub events: VecDeque<Event>,
    pub sent: u32,
    /// What the adapter kept before the lines of the last input were written.
    pub saved: String,
    /// Whether it ends what it started at the end of its input, and leaves it on a signal.
    by_input: bool,
    hook: Hook,
}

impl Drop for Live {
    fn drop(&mut self) {
        // The tool ends what it started when it is asked to end.
        if !self.by_input {
            let pid = rustix::process::Pid::from_child(&self.child);
            let _ = rustix::process::kill_process(pid, rustix::process::Signal::TERM);
        }
        // One that missed that still sees the end of its input, and one that stays is killed:
        // a test must not wait for a tool without end.
        self.stdin = None;
        let deadline = Instant::now() + END;
        while matches!(self.child.try_wait(), Ok(None)) {
            if Instant::now() >= deadline {
                let _ = self.child.kill();
                let _ = self.child.wait();
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Live {
    pub fn open(place: &Place, fresh: &str, conversation: Option<Conversation>) -> Self {
        Self::hooked(place, fresh, conversation, Hook::default())
    }

    pub fn hooked(
        place: &Place,
        fresh: &str,
        conversation: Option<Conversation>,
        hook: Hook,
    ) -> Self {
        let adapter_of = tool(place.family);
        let mut open = Open {
            generation: 1,
            folder: place.folder(),
            conversation,
            fresh: fresh.into(),
            settings: ChosenSettings::default(),
            reported: ReportedSettings::default(),
            tokens: None,
            trust: FolderSettings::NotAsked,
            shown: Vec::new(),
            unsettled: Vec::new(),
            ignored: Vec::new(),
            program: String::new(),
            unsure: false,
            pi_home: None,
            from_terminal: false,
            delegate: hook.delegate.clone(),
            client: "0.0.0".into(),
        };
        let mut process = program(place);
        process.args(&hook.profile);
        if matches!(place.family, Family::OpenCode | Family::Antigravity) {
            acp::prepare(&mut process, place, adapter_of, &mut open);
        }
        if place.family == Family::Codex {
            process.arg("app-server");
        } else {
            process.args(adapter_of.arguments(&open));
        }
        let mut child = process
            .args(&hook.extra)
            .current_dir(place.folder())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("python3");
        let lines = lines_of(child.stdout.take().expect("stdout"));
        let mut live = Self {
            adapter: adapter_of.open(open),
            stdin: child.stdin.take(),
            child,
            lines,
            events: VecDeque::new(),
            sent: 0,
            saved: String::new(),
            by_input: matches!(place.family, Family::Pi | Family::Omp),
            hook,
        };
        live.step(Input::Started);
        live
    }

    pub fn step(&mut self, input: Input<'_>) {
        let mut queue = VecDeque::from([self.adapter.step(input)]);
        self.saved = self.adapter.save().state;
        while let Some(step) = queue.pop_front() {
            self.events.extend(step.events);
            for write in step.writes {
                self.hook
                    .send(self.stdin.as_mut().expect("stdin"), &write.bytes);
                queue.push_back(self.adapter.step(Input::Wrote(write.id)));
            }
        }
    }

    fn raw(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().expect("stdin");
        writeln!(stdin, "{line}").expect("write");
    }

    pub fn write(&mut self, line: &Value) {
        self.raw(&line.to_string());
    }

    /// A line of the tool, to the adapter or to the hook.
    fn take(&mut self, line: &str) {
        let value = serde_json::from_str::<Value>(line).ok();
        if let Some(replies) = value.and_then(|value| (self.hook.heard)(&value)) {
            for reply in replies {
                self.write(&reply);
            }
            return;
        }
        self.step(Input::Line {
            stream: Stream::Out,
            bytes: line.as_bytes(),
        });
    }

    /// Takes a line if one comes in this time.
    pub fn pump(&mut self, patience: Duration) {
        if let Ok(line) = self.lines.recv_timeout(patience) {
            self.take(&line);
        }
    }

    /// The events up to the first one `last` accepts, which is the last one given.
    pub fn until(&mut self, what: &str, last: impl Fn(&Event) -> bool) -> Vec<Event> {
        let mut seen = Vec::new();
        // Lines that never stop coming must not keep this waiting either.
        let deadline = Instant::now() + 3 * PATIENCE;
        loop {
            while let Some(event) = self.events.pop_front() {
                let found = last(&event);
                seen.push(event);
                if found {
                    return seen;
                }
            }
            let left = deadline.saturating_duration_since(Instant::now());
            let line = self.lines.recv_timeout(PATIENCE.min(left));
            let line = line.unwrap_or_else(|_| panic!("no {what}: {seen:?}"));
            assert!(!left.is_zero(), "no {what} in time");
            self.take(&line);
        }
    }

    pub fn opened(&mut self) -> (String, bool) {
        let seen = self.until("Opened", |event| matches!(event, Event::Opened { .. }));
        match seen.last() {
            Some(Event::Opened {
                conversation,
                replaced,
                ..
            }) => (conversation.clone(), *replaced),
            _ => unreachable!(),
        }
    }

    pub fn command(&mut self, command: Command) {
        self.step(Input::Do(command));
    }

    fn instruct(&mut self, text: &str, model: Option<&str>, images: Vec<InstructImage>) {
        self.sent += 1;
        self.command(Command::Instruct {
            id: format!("i-{}", self.sent),
            content: ChatContent::Text {
                text: text.into(),
                images: (0..images.len()).map(|at| format!("image-{at}")).collect(),
            },
            settings: ChosenSettings {
                model: model.map(Into::into),
                ..ChosenSettings::default()
            },
            images,
        });
    }

    pub fn say_with(&mut self, text: &str, model: Option<&str>) {
        self.instruct(text, model, vec![]);
    }

    pub fn show(&mut self, text: &str, images: Vec<InstructImage>) {
        self.instruct(text, None, images);
    }

    pub fn say(&mut self, text: &str) {
        self.say_with(text, None);
    }

    pub fn turn(&mut self) -> Vec<Event> {
        self.until("TurnEnded", |event| {
            matches!(event, Event::TurnEnded { .. })
        })
    }

    /// The events up to the open request, and its id.
    pub fn card(&mut self) -> (Vec<Event>, String) {
        let seen = self.until("a request", |event| {
            matches!(event, Event::Item(update) if matches!(update.body, ChatItemBody::Request(_)))
        });
        let Some(Event::Item(update)) = seen.last() else {
            unreachable!()
        };
        let ChatItemBody::Request(card) = &update.body else {
            unreachable!()
        };
        let id = card.id.clone();
        (seen, id)
    }

    pub fn work(&mut self) -> Vec<ChatWork> {
        let seen = self.until("Work", |event| matches!(event, Event::Work(Some(_))));
        match seen.last() {
            Some(Event::Work(Some(work))) => work.clone(),
            _ => unreachable!(),
        }
    }

    /// The events up to the first piece of added text.
    pub fn piece(&mut self) -> Vec<Event> {
        self.until("a piece", |event| matches!(event, Event::Append { .. }))
    }
}
