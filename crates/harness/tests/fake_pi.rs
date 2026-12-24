//! The scripted Pi as a real process: its lines have the shapes of the recorded ones, and the
//! adapter talks with it over real pipes.

use devbox_harness::adapter::*;
use devbox_harness::model::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command as Process, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};
use tempfile::TempDir;

const PATIENCE: Duration = Duration::from_secs(20);
const FRESH: &str = "a1111111-2222-4333-8444-555555555555";

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/pi")
}

/// A HOME, a settings folder of Pi and a work folder, all of this test's own.
struct Sandbox(TempDir);

impl Sandbox {
    fn new() -> Self {
        let sandbox = Self(tempfile::tempdir().expect("a folder"));
        for name in ["home", "agent", "work"] {
            std::fs::create_dir(sandbox.path(name)).expect("a folder");
        }
        sandbox
    }

    fn path(&self, name: &str) -> PathBuf {
        let root = self.0.path().canonicalize().expect("a real path");
        root.join(name)
    }
}

/// The running fake. Dropping it ends it, also when the test fails.
struct Fake {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<Vec<u8>>,
}

impl Fake {
    fn spawn(sandbox: &Sandbox, arguments: &[String]) -> Self {
        let mut child = Process::new("python3")
            .arg(fixtures().join("fake-pi.py"))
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

    fn write(&mut self, bytes: &[u8]) {
        let stdin = self.stdin.as_mut().expect("an open input");
        stdin.write_all(bytes).expect("write");
    }

    fn line(&self) -> Vec<u8> {
        self.lines.recv_timeout(PATIENCE).expect("a line")
    }

    /// Closes its input, at which it ends the command it runs and itself. Gives its code.
    fn close(&mut self) -> Option<i32> {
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
fn kind(line: &Value) -> String {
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
fn fields(line: &Value) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for (name, value) in line.as_object().expect("an object") {
        names.insert(name.clone());
        if ["data", "message", "assistantMessageEvent", "result"].contains(&name.as_str())
            && let Some(object) = value.as_object()
        {
            names.extend(object.keys().map(|key| format!("{name}.{key}")));
        }
    }
    names
}

fn recorded_fields() -> BTreeMap<String, BTreeSet<String>> {
    let mut all: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for entry in std::fs::read_dir(fixtures().join("1.10.0")).expect("the traces") {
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

/// What the adapter reads, by kind of line.
const REQUIRED: [(&str, &str); 24] = [
    (
        "response:get_state",
        "data.sessionId data.sessionFile data.model data.thinkingLevel data.messageCount \
         data.isStreaming data.isCompacting",
    ),
    ("response:get_available_models", "data.models"),
    ("response:get_commands", "data.commands"),
    (
        "response:get_session_stats",
        "data.sessionId data.tokens data.contextUsage",
    ),
    ("response:get_last_assistant_text", "data.text"),
    ("response:set_model", "data.id data.provider"),
    ("response:set_thinking_level", "id success"),
    ("response:prompt", "data.disposition"),
    ("response:clear_queue", "data.steering data.followUp"),
    ("response:abort", "id success"),
    ("response:compact", "data.summary"),
    ("response:error", "error command"),
    ("message_start:user", "message.content"),
    (
        "message_end:assistant",
        "message.content message.stopReason",
    ),
    (
        "message_update:text_delta",
        "assistantMessageEvent.delta assistantMessageEvent.contentIndex",
    ),
    ("message_update:text_end", "assistantMessageEvent.content"),
    ("tool_execution_start:", "toolCallId toolName args"),
    ("tool_execution_update:", "toolCallId partialResult"),
    (
        "tool_execution_end:",
        "toolCallId result isError result.content",
    ),
    ("extension_ui_request:confirm", "id title message"),
    ("extension_ui_request:notify", "message notifyType"),
    ("queue_update:", "steering"),
    ("auto_retry_start:", "errorMessage"),
    ("agent_settled:", "aborted"),
];

#[test]
fn the_fake_answers_like_the_recorded_tool() {
    let sandbox = Sandbox::new();
    let arguments = ["--mode", "rpc", "--session-id", FRESH].map(String::from);
    let mut fake = Fake::spawn(&sandbox, &arguments);
    let mut seen: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut number = 0;
    let mut tell = |fake: &mut Fake, mut command: Value, done: &dyn Fn(&Value) -> bool| {
        number += 1;
        if command["type"] != "extension_ui_response" {
            command["id"] = format!("t{number}").into();
        }
        fake.write(format!("{command}\n").as_bytes());
        loop {
            let line: Value = serde_json::from_slice(&fake.line()).expect("JSON");
            seen.entry(kind(&line)).or_default().extend(fields(&line));
            if done(&line) {
                return line;
            }
        }
    };
    let answered = |line: &Value| line["type"] == "response";
    let settled = |line: &Value| line["type"] == "agent_settled";
    let prompt = |text: &str| json!({"type": "prompt", "message": text});
    for command in [
        json!({"type": "get_state"}),
        json!({"type": "get_available_models"}),
        json!({"type": "get_commands"}),
        json!({"type": "set_model", "provider": "mock", "modelId": "mock-b"}),
        json!({"type": "set_model", "provider": "mock", "modelId": "nope"}),
        json!({"type": "set_thinking_level", "level": "low"}),
        prompt("/hello"),
        json!({"type": "compact"}),
        json!({"type": "abort"}),
        json!({"type": "nope"}),
    ] {
        tell(&mut fake, command, &answered);
    }
    for text in ["run: echo hi", "patch: made.txt", "fail: 500", "compact"] {
        tell(&mut fake, prompt(text), &settled);
    }
    tell(
        &mut fake,
        json!({"type": "get_last_assistant_text"}),
        &answered,
    );
    tell(&mut fake, json!({"type": "get_session_stats"}), &answered);
    let asked = tell(&mut fake, prompt("ask"), &|line| {
        line["method"] == "confirm"
    });
    let answer = json!({"type": "extension_ui_response", "id": asked["id"], "confirmed": true});
    tell(&mut fake, answer, &settled);
    tell(&mut fake, prompt("slow: 20"), &|line| {
        line["type"] == "tool_execution_start"
    });
    let steer = json!({"type": "prompt", "message": "also", "streamingBehavior": "steer"});
    tell(&mut fake, steer, &answered);
    tell(&mut fake, prompt("too early"), &answered);
    tell(&mut fake, json!({"type": "clear_queue"}), &answered);
    tell(&mut fake, json!({"type": "abort"}), &answered);
    assert_eq!(fake.close(), Some(0));

    let recorded = recorded_fields();
    for (kind, names) in &seen {
        let known = recorded
            .get(kind)
            .unwrap_or_else(|| panic!("no recorded {kind}"));
        let more: Vec<&String> = names.difference(known).collect();
        assert!(more.is_empty(), "{kind}: {more:?}");
    }
    for (kind, required) in REQUIRED {
        let names = seen.get(kind).unwrap_or_else(|| panic!("no {kind}"));
        for name in required.split_whitespace() {
            assert!(names.contains(name), "{kind} without {name}: {names:?}");
        }
    }
}

/// The adapter and the fake talking over real pipes.
struct Run {
    adapter: Box<dyn Adapter>,
    fake: Fake,
    /// Every line the fake wrote.
    heard: Vec<Value>,
}

impl Run {
    fn start(sandbox: &Sandbox, open: Open) -> Self {
        let pi = tool(Family::Pi);
        let fake = Fake::spawn(sandbox, &pi.arguments(&open));
        let mut run = Self {
            adapter: pi.open(open),
            fake,
            heard: Vec::new(),
        };
        run.give(Input::Started);
        run
    }

    /// One step, with its writes done.
    fn give(&mut self, input: Input<'_>) -> Vec<Event> {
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
    fn until(&mut self, last: impl Fn(&Event) -> bool) -> Vec<Event> {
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

    fn instruct(&mut self, id: &str, text: &str) -> Vec<Event> {
        self.give(Input::Do(Command::Instruct {
            id: id.into(),
            content: ChatContent::Text { text: text.into() },
            settings: ChosenSettings::default(),
        }))
    }

    /// `Close`, the rest of its lines and the end of the process.
    fn end(&mut self) -> Option<i32> {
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

fn ended(event: &Event) -> bool {
    matches!(event, Event::TurnEnded { .. })
}

fn end_of(events: &[Event]) -> &TurnEnd {
    let end = events.iter().find_map(|event| match event {
        Event::TurnEnded { end, .. } => Some(end),
        _ => None,
    });
    end.expect("an end")
}

fn opened(events: &[Event]) -> (&str, bool) {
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

#[test]
fn a_conversation_is_stopped_and_opened_again() {
    let sandbox = Sandbox::new();
    let open = Open {
        generation: 1,
        folder: sandbox.path("work"),
        fresh: FRESH.into(),
        client: "0.0.0".into(),
        ..Open::default()
    };
    let mut run = Run::start(&sandbox, open.clone());
    let events = run.until(|event| matches!(event, Event::Opened { .. }));
    let conversation = opened(&events).0.to_owned();

    run.instruct("i1", "run: echo x >> marker");
    let events = run.until(ended);
    assert_eq!(end_of(&events), &TurnEnd::Completed);

    run.instruct("i2", "ask");
    let events = run.until(|event| {
        matches!(event, Event::Item(update) if matches!(update.body, ChatItemBody::Request(_)))
    });
    let request = events.iter().find_map(|event| match event {
        Event::Item(update) => match &update.body {
            ChatItemBody::Request(request) => Some(request.id.clone()),
            _ => None,
        },
        _ => None,
    });
    run.give(Input::Do(Command::Answer {
        request: request.expect("a request"),
        answer: ChatAnswer::Choice {
            choice: ChatChoice::Accept,
        },
    }));
    let events = run.until(ended);
    assert_eq!(end_of(&events), &TurnEnd::Completed);

    run.instruct("i3", "slow: 30");
    let events = run.until(|event| {
        matches!(event, Event::Item(update) if matches!(update.body, ChatItemBody::Command { .. }))
    });
    let turn = events.iter().find_map(|event| match event {
        Event::TurnStarted { turn, .. } => Some(turn.clone()),
        _ => None,
    });
    let stopped = Instant::now();
    run.give(Input::Do(Command::Interrupt {
        turn: turn.expect("a turn"),
    }));
    let events = run.until(ended);
    assert_eq!(end_of(&events), &TurnEnd::Interrupted);
    assert!(stopped.elapsed() < Duration::from_secs(15));
    assert_eq!(run.end(), Some(0));
    drop(run);

    let open = Open {
        generation: 2,
        conversation: Some(Conversation {
            id: conversation.clone(),
            used: true,
        }),
        fresh: "b1111111-2222-4333-8444-555555555555".into(),
        ..open
    };
    let mut run = Run::start(&sandbox, open);
    let events = run.until(|event| matches!(event, Event::Opened { .. }));
    assert_eq!(opened(&events), (conversation.as_str(), false));
    let count = run.heard[0]["data"]["messageCount"].as_u64();
    assert!(count.is_some_and(|count| count > 0), "{:?}", run.heard[0]);
    assert_eq!(run.end(), Some(0));
    let marker = std::fs::read_to_string(sandbox.path("work").join("marker")).expect("a marker");
    assert_eq!(marker, "x\n");
}
