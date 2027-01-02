//! The stand-in for `codex app-server` as a real process: it answers in the shape of the recorded
//! traces, and the adapter gets through a conversation with it.
#![cfg(unix)]

#[path = "fake_codex/delegate.rs"]
mod delegate;

use devbox_harness::adapter::*;
use devbox_harness::model::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::{BufRead, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command as Process, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

/// A line that does not come by then fails the test.
const PATIENCE: Duration = Duration::from_secs(20);

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/codex")
}

/// Owned folders for one test: the tool's home and the work folder.
struct Place {
    home: tempfile::TempDir,
    work: tempfile::TempDir,
}

impl Place {
    fn new() -> Self {
        Self {
            home: tempfile::tempdir().expect("fake codex"),
            work: tempfile::tempdir().expect("fake codex"),
        }
    }

    fn folder(&self) -> PathBuf {
        self.work.path().canonicalize().expect("fake codex")
    }
}

struct Live {
    adapter: Box<dyn Adapter>,
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    /// Every line the fake wrote, and every line it was given.
    got: Vec<Value>,
    given: Vec<Value>,
    events: Vec<Event>,
}

impl Drop for Live {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Live {
    fn open(place: &Place, conversation: Option<Conversation>, unsettled: Vec<String>) -> Self {
        Self::with_open(
            place,
            Open {
                conversation,
                unsettled,
                ..Open::default()
            },
        )
    }

    fn with_open(place: &Place, open: Open) -> Self {
        let mut child = Process::new("python3")
            .arg("-I")
            .arg(fixtures().join("fake-codex.py"))
            .arg("app-server")
            .current_dir(place.folder())
            .env("CODEX_HOME", place.home.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("python3");
        let stdout = BufReader::new(child.stdout.take().expect("fake codex"));
        let (send, lines) = channel();
        std::thread::spawn(move || {
            for line in stdout.lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        let adapter = tool(Family::Codex).open(Open {
            generation: 1,
            folder: place.folder(),
            fresh: "f-1".into(),
            trust: FolderSettings::NotAsked,
            client: "0.0.0".into(),
            ..open
        });
        let mut live = Self {
            adapter,
            stdin: child.stdin.take(),
            child,
            lines,
            got: Vec::new(),
            given: Vec::new(),
            events: Vec::new(),
        };
        live.step(Input::Started);
        live
    }

    fn step(&mut self, input: Input<'_>) {
        let mut queue = VecDeque::from([self.adapter.step(input)]);
        while let Some(step) = queue.pop_front() {
            self.events.extend(step.events);
            for write in step.writes {
                self.given
                    .push(serde_json::from_slice(&write.bytes).expect("fake codex"));
                let stdin = self.stdin.as_mut().expect("open");
                stdin.write_all(&write.bytes).expect("fake codex");
                queue.push_back(self.adapter.step(Input::Wrote(write.id)));
            }
        }
    }

    fn command(&mut self, command: Command) {
        self.step(Input::Do(command));
    }

    fn say(&mut self, id: &str, text: &str) {
        self.command(Command::Instruct {
            id: id.into(),
            content: ChatContent::Text {
                text: text.into(),
                images: vec![],
            },
            settings: ChosenSettings::default(),
            images: vec![],
        });
    }

    /// Reads until `found` gives something of the events, which are then forgotten.
    fn until<T>(&mut self, what: &str, found: impl Fn(&Event) -> Option<T>) -> T {
        loop {
            if let Some(at) = self.events.iter().position(|event| found(event).is_some()) {
                let found = found(&self.events[at]).expect("fake codex");
                self.events.drain(..=at);
                return found;
            }
            let line = self.lines.recv_timeout(PATIENCE);
            let line = line.unwrap_or_else(|_| panic!("no {what}: {:?}", self.events));
            self.got
                .push(serde_json::from_str(&line).expect("fake codex"));
            self.step(Input::Line {
                stream: Stream::Out,
                bytes: line.as_bytes(),
            });
        }
    }

    fn opened(&mut self) -> (String, bool) {
        self.until("Opened", |event| match event {
            Event::Opened {
                conversation,
                replaced,
                ..
            } => Some((conversation.clone(), *replaced)),
            _ => None,
        })
    }

    fn turn(&mut self) -> String {
        self.until("TurnStarted", |event| match event {
            Event::TurnStarted { turn, .. } => Some(turn.clone()),
            _ => None,
        })
    }

    fn end(&mut self) -> TurnEnd {
        self.until("TurnEnded", |event| match event {
            Event::TurnEnded { end, .. } => Some(end.clone()),
            _ => None,
        })
    }

    fn card(&mut self) -> ChatRequest {
        self.until("a request", |event| match event {
            Event::Item(update) => match &update.body {
                ChatItemBody::Request(card) => Some(card.as_ref().clone()),
                _ => None,
            },
            _ => None,
        })
    }

    fn allow(&mut self) {
        let card = self.card();
        self.command(Command::Answer {
            request: card.id,
            answer: ChatAnswer::Choice {
                choice: ChatChoice::AllowOnce,
            },
        });
    }

    fn work(&mut self) -> Vec<ChatWork> {
        self.until("Work", |event| match event {
            Event::Work(Some(work)) => Some(work.clone()),
            _ => None,
        })
    }

    /// Closes its input, after which it goes away by itself.
    fn close(&mut self) {
        self.step(Input::Close);
        self.stdin = None;
        for _ in 0..400 {
            if let Some(status) = self.child.try_wait().expect("fake codex") {
                assert!(status.success(), "{status}");
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("still there");
    }
}

/// An approved command, an interrupted turn, and the same instruction found in the history of the
/// reopened conversation.
#[test]
fn the_adapter_reopens_what_it_left_with_the_fake() {
    let place = Place::new();
    let mut live = Live::open(&place, None, Vec::new());
    let (conversation, _) = live.opened();
    live.say("i-1", "run: echo hi | tee out.txt");
    live.allow();
    assert_eq!(live.end(), TurnEnd::Completed);
    let out = place.work.path().join("out.txt");
    assert_eq!(std::fs::read_to_string(out).expect("fake codex"), "hi\n");

    live.say("i-2", "slow: 60");
    let turn = live.turn();
    live.command(Command::Interrupt { turn });
    assert_eq!(live.end(), TurnEnd::Interrupted);
    live.close();

    let conversation = Conversation {
        id: conversation,
        used: true,
    };
    let mut live = Live::open(&place, Some(conversation.clone()), vec!["i-2".into()]);
    assert_eq!(live.opened(), (conversation.id.clone(), false));
    live.until("Accepted", |event| {
        matches!(event, Event::Accepted { instruction } if instruction == "i-2").then_some(())
    });
    // A second server does not take the same thread.
    live.say("i-3", "hello");
    assert_eq!(live.end(), TurnEnd::Completed);
    let mut other = Live::open(&place, Some(conversation), Vec::new());
    let failure = other.until("OpenFailed", |event| match event {
        Event::OpenFailed(failure) => Some(failure.clone()),
        _ => None,
    });
    assert_eq!(failure, OpenFailure::InUse);
    other.close();
    live.close();
}

/// The names of the fields of `value`, as dotted paths.
fn paths(value: &Value, at: &str, out: &mut BTreeSet<String>) {
    match value {
        Value::Object(map) => {
            for (name, value) in map {
                let path = format!("{at}.{name}");
                // Codex's own settings, and answers whose names are ids.
                if !matches!(name.as_str(), "config" | "origins" | "answers") {
                    paths(value, &path, out);
                }
                out.insert(path);
            }
        }
        Value::Array(list) => {
            for value in list {
                paths(value, &format!("{at}[]"), out);
            }
        }
        _ => {}
    }
}

/// Collects the paths of what a server sent, by method. `client` are the lines it was given,
/// which name the method of a reply.
fn shapes(client: &[Value], server: &[Value], out: &mut BTreeMap<String, Vec<BTreeSet<String>>>) {
    let asked: BTreeMap<String, &str> = client
        .iter()
        .filter_map(|line| Some((line.get("id")?.to_string(), line["method"].as_str()?)))
        .collect();
    for line in server {
        let (name, body) = match line["method"].as_str() {
            Some(method) => (method.to_owned(), &line["params"]),
            None if line.get("error").is_some() => continue,
            None => match asked.get(&line["id"].to_string()) {
                Some(method) => (format!("reply {method}"), &line["result"]),
                None => continue,
            },
        };
        let mut found = BTreeSet::new();
        paths(body, "", &mut found);
        out.entry(name).or_default().push(found);
    }
}

fn recorded() -> BTreeMap<String, BTreeSet<String>> {
    let mut all = BTreeMap::new();
    for file in std::fs::read_dir(fixtures().join("0.180.0")).expect("fake codex") {
        let path = file.expect("fake codex").path();
        if path
            .extension()
            .is_none_or(|extension| extension != "jsonl")
        {
            continue;
        }
        let (mut client, mut server) = (Vec::new(), Vec::new());
        for line in std::fs::read_to_string(path).expect("fake codex").lines() {
            let mut line: Value = serde_json::from_str(line).expect("fake codex");
            let msg = line["msg"].take();
            if line["dir"] == "out" {
                client.push(msg);
            } else if msg.is_object() {
                server.push(msg);
            }
        }
        shapes(&client, &server, &mut all);
    }
    let mut all: BTreeMap<String, BTreeSet<String>> = all
        .into_iter()
        .map(|(name, sets)| (name, sets.into_iter().flatten().collect()))
        .collect();
    // An item has one shape, wherever it is told; no recorded page holds every kind of item.
    let items: Vec<String> = all["item/completed"]
        .iter()
        .filter(|path| path.starts_with(".item."))
        .map(|path| format!(".data[]{path}"))
        .collect();
    let pages = all.get_mut("reply thread/items/list").expect("fake codex");
    pages.extend(items);
    // A thread opens with the same reply either way; the recorded resumes had one sandbox each.
    let started = all["reply thread/start"].clone();
    all.get_mut("reply thread/resume")
        .expect("fake codex")
        .extend(started);
    all
}

/// What each line has to say at least.
const REQUIRED: [(&str, &[&str]); 27] = [
    ("reply initialize", &[".userAgent"]),
    ("reply account/read", &[".account", ".requiresOpenaiAuth"]),
    (
        "reply model/list",
        &[
            ".data[].model",
            ".data[].isDefault",
            ".data[].defaultReasoningEffort",
        ],
    ),
    ("reply config/read", &[".layers"]),
    ("reply skills/list", &[".data[].skills"]),
    (
        "reply thread/start",
        &[
            ".thread.id",
            ".model",
            ".approvalPolicy",
            ".approvalsReviewer",
            ".sandbox.type",
        ],
    ),
    (
        "reply thread/resume",
        &[".thread.id", ".model", ".approvalPolicy", ".sandbox.type"],
    ),
    ("reply turn/start", &[".turn.id", ".turn.status"]),
    ("reply turn/steer", &[".turnId"]),
    ("reply thread/read", &[".thread.status.type"]),
    ("reply thread/turns/list", &[".data[].id", ".data[].status"]),
    (
        "reply thread/items/list",
        &[
            ".data[].turnId",
            ".data[].item.type",
            ".data[].completedAtMs",
        ],
    ),
    (
        "reply thread/backgroundTerminals/list",
        &[".data[].itemId", ".data[].processId", ".data[].command"],
    ),
    (
        "reply thread/backgroundTerminals/terminate",
        &[".terminated"],
    ),
    ("turn/started", &[".threadId", ".turn.id"]),
    ("turn/completed", &[".threadId", ".turn.id", ".turn.status"]),
    ("item/started", &[".turnId", ".item.type", ".item.id"]),
    ("item/completed", &[".turnId", ".item.type", ".item.id"]),
    ("item/agentMessage/delta", &[".turnId", ".itemId", ".delta"]),
    (
        "item/commandExecution/outputDelta",
        &[".turnId", ".itemId", ".delta"],
    ),
    (
        "item/commandExecution/requestApproval",
        &[".turnId", ".itemId", ".command", ".cwd"],
    ),
    ("item/fileChange/requestApproval", &[".turnId", ".itemId"]),
    (
        "item/tool/requestUserInput",
        &[".turnId", ".questions[].id", ".questions[].question"],
    ),
    ("serverRequest/resolved", &[".requestId"]),
    (
        "thread/settings/updated",
        &[".threadSettings.model", ".threadSettings.sandboxPolicy"],
    ),
    (
        "thread/tokenUsage/updated",
        &[".tokenUsage.total", ".tokenUsage.last"],
    ),
    ("error", &[".error.message", ".willRetry", ".turnId"]),
];

#[test]
fn the_fake_answers_like_the_recorded_tool() {
    let place = Place::new();
    let mut live = Live::open(&place, None, Vec::new());
    let (conversation, _) = live.opened();

    live.say("i-1", "patch: a.txt");
    live.allow();
    assert_eq!(live.end(), TurnEnd::Completed);
    live.say("i-2", "ask");
    let card = live.card();
    live.command(Command::Answer {
        request: card.id,
        answer: ChatAnswer::Fields {
            fields: vec![FieldAnswer {
                name: "q1".into(),
                values: vec!["Red".into()],
            }],
        },
    });
    assert_eq!(live.end(), TurnEnd::Completed);
    live.say("i-3", "fail: usageLimitExceeded");
    assert!(matches!(
        live.end(),
        TurnEnd::Failed {
            reason: FailReason::UsageLimit,
            ..
        }
    ));
    live.command(Command::Compact);
    assert_eq!(live.end(), TurnEnd::Completed);

    live.say("i-4", "slow: 60");
    let turn = live.turn();
    live.command(Command::Steer {
        id: "i-5".into(),
        turn: turn.clone(),
        content: ChatContent::Text {
            text: "more".into(),
            images: vec![],
        },
    });
    live.step(Input::Lost);
    live.command(Command::Interrupt { turn });
    assert_eq!(live.end(), TurnEnd::Interrupted);

    live.say("i-8", "run: echo out");
    live.allow();
    assert_eq!(live.end(), TurnEnd::Completed);

    // A command of an interrupted turn is found running and ended.
    live.say("i-6", "run: sleep 60");
    let turn = live.turn();
    live.allow();
    // Until the tool says the command runs.
    live.until("the command", |event| match event {
        Event::RequestClosed { .. } => Some(()),
        _ => None,
    });
    live.command(Command::Interrupt { turn });
    assert_eq!(live.end(), TurnEnd::Interrupted);
    assert!(live.work().is_empty());
    live.until("the command's end", |event| match event {
        Event::Item(update) => match &update.body {
            ChatItemBody::Command { status, .. } => (*status == ItemStatus::Failed).then_some(()),
            _ => None,
        },
        _ => None,
    });

    // New rights are told back.
    live.command(Command::Instruct {
        id: "i-7".into(),
        content: ChatContent::Text {
            text: "hi".into(),
            images: vec![],
        },
        settings: ChosenSettings {
            permission: Some("full".into()),
            ..ChosenSettings::default()
        },
        images: vec![],
    });
    assert_eq!(live.end(), TurnEnd::Completed);
    let (mut given, mut got) = (live.given.clone(), live.got.clone());
    live.close();
    drop(live);

    let conversation = Conversation {
        id: conversation,
        used: true,
    };
    let mut live = Live::open(&place, Some(conversation), vec!["i-7".into()]);
    live.opened();
    live.until("Accepted", |event| {
        matches!(event, Event::Accepted { .. }).then_some(())
    });
    live.close();

    let mut sent = BTreeMap::new();
    shapes(&given, &got, &mut sent);
    (given, got) = (live.given.clone(), live.got.clone());
    shapes(&given, &got, &mut sent);

    let recorded = recorded();
    for (name, lines) in &sent {
        let known = recorded
            .get(name)
            .unwrap_or_else(|| panic!("no trace has {name}"));
        let required = REQUIRED.iter().find(|(required, _)| required == name);
        for line in lines {
            let extra: Vec<&String> = line.difference(known).collect();
            assert!(
                extra.is_empty(),
                "{name} says what no trace does: {extra:?}"
            );
            for path in required.map_or(&[][..], |(_, paths)| paths) {
                assert!(line.contains(*path), "{name} lacks {path}: {line:?}");
            }
        }
    }
    for (name, _) in REQUIRED {
        assert!(sent.contains_key(name), "the fake never sent {name}");
    }
    let record =
        std::fs::read_to_string(place.home.path().join("fake-received.jsonl")).expect("fake codex");
    let first: Value =
        serde_json::from_str(record.lines().next().expect("fake codex")).expect("fake codex");
    assert_eq!(first["args"], json!(["app-server"]));
    assert_eq!(first["cwd"], json!(place.folder()));
    let names = first["env"].as_array().expect("fake codex");
    assert!(names.contains(&json!("CODEX_HOME")));
}
