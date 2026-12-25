//! What the tests of the two scripted tools share: folders of their own, the running fake, the
//! shapes of the recorded lines and the adapter talking with the fake over real pipes.

use devbox_harness::adapter::*;
use devbox_harness::model::*;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command as Process, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};
use tempfile::TempDir;

pub const PATIENCE: Duration = Duration::from_secs(20);

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}

/// A HOME, a settings folder of the tool and a work folder, all of this test's own.
pub struct Sandbox(TempDir);

impl Sandbox {
    pub fn new() -> Self {
        let sandbox = Self(tempfile::tempdir().expect("a folder"));
        for name in ["home", "agent", "work"] {
            std::fs::create_dir(sandbox.path(name)).expect("a folder");
        }
        sandbox
    }

    pub fn path(&self, name: &str) -> PathBuf {
        let root = self.0.path().canonicalize().expect("a real path");
        root.join(name)
    }
}

/// The running fake. Dropping it ends it, also when the test fails.
pub struct Fake {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<Vec<u8>>,
}

impl Fake {
    pub fn spawn(script: &str, sandbox: &Sandbox, arguments: &[String]) -> Self {
        let mut child = Process::new("python3")
            .arg(fixtures().join(script))
            .args(arguments)
            .current_dir(sandbox.path("work"))
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", sandbox.path("home"))
            .env("PI_CODING_AGENT_DIR", sandbox.path("agent"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("python3");
        let stdin = child.stdin.take();
        let out = BufReader::new(child.stdout.take().expect("stdout"));
        let (send, lines) = channel();
        std::thread::spawn(move || {
            for line in out.split(b'\n') {
                if line.is_err() || send.send(line.unwrap_or_default()).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            stdin,
            lines,
        }
    }

    pub fn write(&mut self, bytes: &[u8]) {
        let stdin = self.stdin.as_mut().expect("an open input");
        stdin.write_all(bytes).expect("write");
    }

    pub fn line(&self) -> Vec<u8> {
        self.lines.recv_timeout(PATIENCE).expect("a line")
    }

    /// Closes its input, at which it ends the command it runs and itself. Gives its code.
    pub fn close(&mut self) -> Option<i32> {
        self.stdin = None;
        let until = Instant::now() + PATIENCE;
        while Instant::now() < until {
            if let Ok(Some(status)) = self.child.try_wait() {
                return status.code();
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        None
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        if self.close().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// What a line is, for comparing it with the recorded ones.
pub fn kind(line: &Value) -> String {
    let name = line["type"].as_str().expect("a type");
    let of = match name {
        "response" if line["success"] == false => "error",
        "response" => line["command"].as_str().expect("a command"),
        "extension_ui_request" => line["method"].as_str().expect("a method"),
        "message_start" | "message_end" => line["message"]["role"].as_str().expect("a role"),
        "message_update" => line["assistantMessageEvent"]["type"]
            .as_str()
            .expect("a type"),
        _ => "",
    };
    format!("{name}:{of}")
}

/// The names of the fields, also of the objects that carry what is said.
pub fn fields(line: &Value) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for (name, value) in line.as_object().expect("an object") {
        names.insert(name.clone());
        if ["data", "message", "assistantMessageEvent", "result"].contains(&name.as_str())
            && let Some(object) = value.as_object()
        {
            names.extend(object.keys().map(|key| format!("{name}.{key}")));
        }
        // What goes on after the call was answered.
        if name == "result"
            && let Some(work) = value["details"]["async"].as_object()
        {
            names.insert("result.details.async".into());
            names.extend(work.keys().map(|key| format!("result.details.async.{key}")));
        }
    }
    names
}

pub fn recorded_fields(traces: &str) -> BTreeMap<String, BTreeSet<String>> {
    let mut all: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for entry in std::fs::read_dir(fixtures().join(traces)).expect("the traces") {
        let trace = std::fs::read_to_string(entry.expect("an entry").path()).expect("a trace");
        for line in trace.lines() {
            let line: Value = serde_json::from_str(line).expect("a trace line");
            let msg = &line["msg"];
            if line["dir"] == "in" && msg["type"].is_string() {
                all.entry(kind(msg)).or_default().extend(fields(msg));
            }
        }
    }
    all
}

/// Every line that was seen is of a recorded kind and has no field the records have not, and
/// what the adapter reads is there.
pub fn compare(seen: &BTreeMap<String, BTreeSet<String>>, traces: &str, required: &[(&str, &str)]) {
    let recorded = recorded_fields(traces);
    for (kind, names) in seen {
        let known = recorded
            .get(kind)
            .unwrap_or_else(|| panic!("no recorded {kind}"));
        let more: Vec<&String> = names.difference(known).collect();
        assert!(more.is_empty(), "{kind}: {more:?}");
    }
    for (kind, required) in required {
        let names = seen.get(*kind).unwrap_or_else(|| panic!("no {kind}"));
        for name in required.split_whitespace() {
            assert!(names.contains(name), "{kind} without {name}: {names:?}");
        }
    }
}

/// The adapter and the fake talking over real pipes.
pub struct Run {
    pub adapter: Box<dyn Adapter>,
    pub fake: Fake,
    /// Every line the fake wrote.
    pub heard: Vec<Value>,
}

impl Run {
    pub fn start(script: &str, family: Family, sandbox: &Sandbox, open: Open) -> Self {
        let of = tool(family);
        let fake = Fake::spawn(script, sandbox, &of.arguments(&open));
        let mut run = Self {
            adapter: of.open(open),
            fake,
            heard: Vec::new(),
        };
        run.give(Input::Started);
        run
    }

    /// One step, with its writes done.
    pub fn give(&mut self, input: Input<'_>) -> Vec<Event> {
        let step = self.adapter.step(input);
        if step.process == Some(ProcessStep::CloseInput) {
            self.fake.stdin = None;
        }
        let mut events = step.events;
        for write in step.writes {
            self.fake.write(&write.bytes);
            events.extend(self.give(Input::Wrote(write.id)));
        }
        events
    }

    /// The events up to the one that `last` accepts.
    pub fn until(&mut self, last: impl Fn(&Event) -> bool) -> Vec<Event> {
        let mut events = Vec::new();
        while !events.iter().any(&last) {
            let bytes = self.fake.line();
            self.heard
                .push(serde_json::from_slice(&bytes).expect("JSON"));
            events.extend(self.give(Input::Line {
                stream: Stream::Out,
                bytes: &bytes,
            }));
        }
        events
    }

    pub fn instruct(&mut self, id: &str, text: &str) -> Vec<Event> {
        self.give(Input::Do(Command::Instruct {
            id: id.into(),
            content: ChatContent::Text {
                text: text.into(),
                images: vec![],
            },
            settings: ChosenSettings::default(),
            images: vec![],
        }))
    }

    /// `Close`, the rest of its lines and the end of the process.
    pub fn end(&mut self) -> Option<i32> {
        self.give(Input::Close);
        loop {
            match self.fake.lines.recv_timeout(PATIENCE) {
                Ok(bytes) => self.give(Input::Line {
                    stream: Stream::Out,
                    bytes: &bytes,
                }),
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => panic!("the fake did not end"),
            };
        }
        let code = self.fake.close();
        self.give(Input::Ended { code, signal: None });
        code
    }
}

fn card(event: &Event) -> Option<&ChatRequest> {
    match event {
        Event::Item(ItemUpdate {
            body: ChatItemBody::Request(card),
            ..
        }) => Some(card),
        _ => None,
    }
}

/// What lets a request go on: the first of its choices, or the first option of its first field.
fn allowed(card: &ChatRequest) -> ChatAnswer {
    match &card.ask {
        ChatAsk::Question { fields, .. } if !fields.is_empty() => ChatAnswer::Fields {
            fields: vec![FieldAnswer {
                name: fields[0].name.clone(),
                values: vec![fields[0].options[0].value.clone()],
            }],
        },
        _ => ChatAnswer::Choice {
            choice: card.answers[0],
        },
    }
}

/// Opens the tool, says the words of the screen tests, lets it go on with each, and compares the
/// lines it says them in with the recorded ones.
pub fn say_words(script: &str, family: Family, traces: &str) {
    let sandbox = Sandbox::new();
    let work = sandbox.path("work");
    std::fs::write(
        sandbox.path("agent").join("fake.json"),
        r#"{"words": true}"#,
    )
    .expect("a script");
    let say = r#"{"head": "머리", "tail": ["꼬리"], "every": 1}"#;
    std::fs::write(work.join("say.json"), say).expect("what it says");
    let open = Open {
        generation: 1,
        folder: work,
        fresh: "a1111111-2222-4333-8444-555555555555".into(),
        client: "0.0.0".into(),
        ..Open::default()
    };
    let mut run = Run::start(script, family, &sandbox, open);
    run.until(|event| matches!(event, Event::Opened { .. }));
    for word in [
        "run: echo hi",
        "patch: a.txt",
        "patch: a.txt",
        "ask",
        "slow: 0.4",
        "compact",
        "many: 2",
        "say: say.json",
        "fail: 망가졌습니다",
        // Last: omp tells of its end in a turn of its own.
        "stay: 30",
    ] {
        run.instruct(word, word);
        loop {
            let events = run.until(|event| ended(event) || card(event).is_some());
            let Some(card) = events.iter().find_map(card) else {
                break;
            };
            run.give(Input::Do(Command::Answer {
                request: card.id.clone(),
                answer: allowed(card),
            }));
        }
    }
    let mut seen: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for line in &run.heard {
        seen.entry(kind(line)).or_default().extend(fields(line));
    }
    compare(&seen, traces, &[]);
    assert_eq!(run.end(), Some(0));
}

pub fn ended(event: &Event) -> bool {
    matches!(event, Event::TurnEnded { .. })
}

pub fn end_of(events: &[Event]) -> &TurnEnd {
    let end = events.iter().find_map(|event| match event {
        Event::TurnEnded { end, .. } => Some(end),
        _ => None,
    });
    end.expect("an end")
}

pub fn opened(events: &[Event]) -> (&str, bool) {
    let opened = events.iter().find_map(|event| match event {
        Event::Opened {
            conversation,
            replaced,
            ..
        } => Some((conversation.as_str(), *replaced)),
        _ => None,
    });
    opened.unwrap_or_else(|| panic!("{events:?}"))
}
