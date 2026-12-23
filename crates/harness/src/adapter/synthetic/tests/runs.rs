mod needs;

use super::{content, instruct, open};
use crate::adapter::tests::Contract;
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;
use tempfile::TempDir;

/// The adapter and `tool.py` talking over real pipes.
struct Run {
    adapter: Box<dyn Adapter>,
    contract: Contract,
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<(Stream, Vec<u8>)>,
    script: PathBuf,
    /// The last process step the adapter asked for.
    process: Option<ProcessStep>,
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        // Every run is held to the contract, however far it got.
        if !std::thread::panicking() {
            self.contract.finish().expect("contract");
        }
    }
}

impl Run {
    fn script(dir: &Path, script: &Value) -> PathBuf {
        let path = dir.join("script.json");
        std::fs::write(&path, script.to_string()).expect("script");
        path
    }

    /// Asks the tool what it needs in the order the daemon does.
    fn start(script: PathBuf, mut open: Open) -> Self {
        let synthetic = tool(Family::Synthetic);
        let folder = open.folder.clone();
        let place = Place {
            folder: &folder,
            home: &folder,
            var: &|_| None,
            command: "tool",
        };
        synthetic.recall(&mut open, &place).expect("recall");
        let arguments = synthetic.arguments(&open);
        let environment = synthetic.environment(&place, &open).expect("environment");
        let program = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/synthetic/tool.py");
        let mut child = std::process::Command::new("python3")
            .arg(program)
            .arg(&script)
            .args(arguments)
            .envs(environment)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("python3");
        let stdin = child.stdin.take().expect("stdin");
        let (send, lines) = channel();
        let pipes: [(Stream, Box<dyn Read + Send>); 2] = [
            (Stream::Out, Box::new(child.stdout.take().expect("stdout"))),
            (Stream::Err, Box::new(child.stderr.take().expect("stderr"))),
        ];
        for (stream, pipe) in pipes {
            let send = send.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(pipe).split(b'\n') {
                    if line.is_err() || send.send((stream, line.unwrap_or_default())).is_err() {
                        break;
                    }
                }
            });
        }
        let adapter = synthetic.open(open);
        let mut run = Self {
            adapter,
            contract: Contract::default(),
            child,
            stdin,
            lines,
            script,
            process: None,
        };
        run.give(Input::Started);
        run
    }

    /// One step, with its writes done.
    fn give(&mut self, input: Input<'_>) -> Vec<Event> {
        let step = self.adapter.step(input.clone());
        self.contract.see(&input, &step).expect("contract");
        self.process = step.process.or(self.process);
        let mut events = step.events;
        for write in step.writes {
            self.stdin.write_all(&write.bytes).expect("write");
            events.extend(self.give(Input::Wrote(write.id)));
        }
        events
    }

    /// The events up to the one that `last` accepts.
    fn until(&mut self, last: impl Fn(&Event) -> bool) -> Vec<Event> {
        let mut events = Vec::new();
        while !events.iter().any(&last) {
            let (stream, bytes) = self
                .lines
                .recv_timeout(Duration::from_secs(10))
                .unwrap_or_else(|_| panic!("the tool is silent after {events:?}"));
            events.extend(self.give(Input::Line {
                stream,
                bytes: &bytes,
            }));
        }
        events
    }

    /// Both pipes closed and the process gone.
    fn end(&mut self) -> Option<i32> {
        loop {
            match self.lines.recv_timeout(Duration::from_secs(10)) {
                Ok((stream, bytes)) => self.give(Input::Line {
                    stream,
                    bytes: &bytes,
                }),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                Err(_) => panic!("the tool did not end"),
            };
        }
        let code = self.child.wait().expect("wait").code();
        assert_eq!(self.give(Input::Ended { code, signal: None }), vec![]);
        self.contract.finish().expect("contract");
        code
    }

    fn received(&self) -> Vec<Value> {
        let path = format!("{}.received.jsonl", self.script.display());
        let text = std::fs::read_to_string(path).expect("received");
        text.lines()
            .map(|line| serde_json::from_str(line).expect("JSON"))
            .collect()
    }
}

fn is_opened(event: &Event) -> bool {
    matches!(event, Event::Reported(_) | Event::OpenFailed(_))
}

fn turn_ended(event: &Event) -> bool {
    matches!(event, Event::TurnEnded { .. })
}

fn opened(conversation: &str, replaced: bool) -> Event {
    let version = Some("1.0.0".into());
    Event::Opened {
        conversation: conversation.into(),
        version,
        replaced,
    }
}

fn reported(model: &str) -> Event {
    Event::Reported(ReportedSettings {
        model: Some(model.into()),
        ..ReportedSettings::default()
    })
}

fn accepted(instruction: &str) -> Event {
    Event::Accepted {
        instruction: instruction.into(),
    }
}

fn echo(id: &str, turn: &str) -> Vec<Event> {
    let body = ChatItemBody::Answer {
        text: "echo: secret words".into(),
        questions: Vec::new(),
    };
    let key = format!("{turn}-answer");
    vec![
        accepted(id),
        Event::TurnStarted {
            turn: turn.into(),
            by: TurnBy::User,
            quiet: false,
        },
        Event::Item(ItemUpdate {
            key,
            turn: Some(turn.into()),
            open: false,
            body,
        }),
        Event::TurnEnded {
            turn: turn.into(),
            end: TurnEnd::Completed,
        },
    ]
}

#[test]
fn a_real_run_opens_answers_interrupts_and_closes() {
    let dir = TempDir::new().expect("folder");
    // The first instruction gets the default, the second starts a turn and leaves it open.
    let script = Run::script(
        dir.path(),
        &json!([
            {"on": "instruct", "do": [
                {"event": {"type": "accepted", "value": {"instruction": "$id"}}},
                {"event": {"type": "turnStarted", "value": {"turn": "$turn", "by": "user", "quiet": false}}},
                {"event": {"type": "item", "value": {"key": "$turn-answer", "turn": "$turn", "open": false,
                    "body": {"kind": "answer", "text": "echo: $text"}}}},
                {"event": {"type": "turnEnded", "value": {"turn": "$turn", "end": {"type": "completed"}}}}
            ]},
            {"on": "instruct", "do": [
                {"event": {"type": "accepted", "value": {"instruction": "$id"}}},
                {"event": {"type": "turnStarted", "value": {"turn": "$turn", "by": "user", "quiet": false}}}
            ]}
        ]),
    );
    let mut run = Run::start(script, open(dir.path()));
    assert_eq!(
        run.until(is_opened),
        vec![opened("f-1", false), reported("synthetic")]
    );
    run.give(Input::Do(instruct("i1")));
    assert_eq!(run.until(turn_ended), echo("i1", "g1-t1"));
    // The third has no script left.
    run.give(Input::Do(instruct("i2")));
    let started = |e: &Event| matches!(e, Event::TurnStarted { .. });
    assert_eq!(run.until(started).len(), 2);
    run.give(Input::Do(Command::Interrupt {
        turn: "g1-t2".into(),
    }));
    let interrupted = Event::TurnEnded {
        turn: "g1-t2".into(),
        end: TurnEnd::Interrupted,
    };
    assert_eq!(run.until(turn_ended), vec![interrupted]);
    run.give(Input::Do(instruct("i3")));
    assert_eq!(run.until(turn_ended), echo("i3", "g1-t3"));
    assert_eq!(run.give(Input::Close), vec![]);
    assert_eq!(run.end(), Some(0));

    let received = run.received();
    assert_eq!(received[0]["argv"][1], "--session-id");
    assert_eq!(received[0]["argv"][2], "f-1");
    assert_eq!(received[1]["open"]["trust"], "notAsked");
    let count = |kind: &str| {
        received
            .iter()
            .filter(|r| r["command"]["type"] == kind)
            .count()
    };
    assert_eq!((count("instruct"), count("interrupt")), (3, 1));
    assert_eq!(received.last(), Some(&json!({"close": true})));
}

#[test]
fn the_defaults_keep_the_contract_for_every_command() {
    let dir = TempDir::new().expect("folder");
    let mut run = Run::start(Run::script(dir.path(), &json!([])), open(dir.path()));
    run.until(is_opened);
    run.give(Input::Do(instruct("i1")));
    assert_eq!(run.until(turn_ended), echo("i1", "g1-t1"));
    let steer = Command::Steer {
        id: "s1".into(),
        turn: "g1-t1".into(),
        content: content(),
    };
    run.give(Input::Do(steer));
    // A steer that lands after the turn is followed by its own turn.
    assert_eq!(run.until(turn_ended), echo("s1", "g1-t2"));
    let answer = ChatAnswer::Choice {
        choice: ChatChoice::Refuse,
    };
    run.give(Input::Do(Command::Answer {
        request: "r".into(),
        answer,
    }));
    let closed = Event::RequestClosed {
        request: "r".into(),
    };
    assert_eq!(run.until(|e| *e == closed), vec![closed.clone()]);
    run.give(Input::Do(Command::Set {
        key: SettingKey::Effort,
        value: Some("high".into()),
    }));
    let effort = ReportedSettings {
        effort: Some("high".into()),
        ..ReportedSettings::default()
    };
    assert_eq!(run.until(is_opened), vec![Event::Reported(effort)]);
    run.give(Input::Do(Command::Compact));
    let compacted = run.until(turn_ended);
    assert!(
        matches!(compacted[0], Event::TurnStarted { quiet: true, .. }),
        "{compacted:?}"
    );
    run.give(Input::Do(Command::EndWork { work: "w".into() }));
    assert_eq!(
        run.until(|e| matches!(e, Event::Work(_))),
        vec![Event::Work(Some(vec![]))]
    );
    run.give(Input::Close);
    assert_eq!(run.end(), Some(0));
}

#[test]
fn a_loaded_adapter_goes_on_with_the_same_run() {
    let dir = TempDir::new().expect("folder");
    let script = Run::script(
        dir.path(),
        &json!([{"on": "open", "do": [
            {"raw": "{\"wakeMs\":500}"},
            {"event": {"type": "opened", "value": {"conversation": "$id", "version": "1.0.0", "replaced": false}}},
            {"event": {"type": "reported", "value": {"model": "synthetic"}}}
        ]}]),
    );
    let mut run = Run::start(script, open(dir.path()));
    assert_eq!(
        run.until(is_opened),
        vec![opened("f-1", false), reported("synthetic")]
    );
    let loaded = tool(Family::Synthetic)
        .load(&run.adapter.save())
        .expect("load");
    assert_eq!(loaded.wake(), Some(Duration::from_millis(500)));
    run.adapter = loaded;
    run.give(Input::Do(instruct("i1")));
    assert_eq!(run.until(turn_ended), echo("i1", "g1-t1"));
    assert_eq!(run.adapter.wake(), Some(Duration::from_millis(500)));
}

/// Runs one conversation with one instruction and closes it.
fn talk(script: &Path, open: Open) -> Vec<Event> {
    let mut run = Run::start(script.to_owned(), open);
    let mut events = run.until(is_opened);
    if matches!(events[0], Event::Opened { .. }) {
        run.give(Input::Do(instruct("i1")));
        events.extend(run.until(turn_ended));
    }
    run.give(Input::Close);
    run.end();
    events
}

#[test]
fn opening_again_remembers_the_conversation() {
    let dir = TempDir::new().expect("folder");
    let script = Run::script(dir.path(), &json!([]));
    talk(&script, open(dir.path()));

    let again = |conversation: &str, used: bool| Open {
        generation: 2,
        fresh: "f-2".into(),
        conversation: Some(Conversation {
            id: conversation.into(),
            used,
        }),
        reported: ReportedSettings {
            model: Some("synthetic".into()),
            ..ReportedSettings::default()
        },
        unsettled: vec!["i1".into(), "never".into()],
        ..open(dir.path())
    };
    let mut run = Run::start(script.clone(), again("f-1", true));
    let events = run.until(|e| matches!(e, Event::Accepted { .. }));
    assert_eq!(
        events,
        vec![opened("f-1", false), reported("synthetic"), accepted("i1")]
    );
    drop(run);

    let gone = talk(&script, again("unknown", true));
    assert_eq!(gone, vec![Event::OpenFailed(OpenFailure::Gone)]);

    let state = PathBuf::from(format!("{}.state.json", script.display()));
    let mut kept: Value =
        serde_json::from_str(&std::fs::read_to_string(&state).expect("state")).expect("JSON");
    kept["model"] = json!("another");
    std::fs::write(&state, kept.to_string()).expect("state");
    let other = talk(&script, again("f-1", true));
    assert_eq!(other, vec![Event::OpenFailed(OpenFailure::OtherSettings)]);

    let replaced = talk(&script, again("unknown", false));
    assert_eq!(replaced[..2], [opened("f-2", true), reported("synthetic")]);
}

/// Stands in for a tool's input once the real end has been dropped.
fn closed_pipe() -> ChildStdin {
    let mut child = std::process::Command::new("true")
        .stdin(Stdio::piped())
        .spawn()
        .expect("true");
    let stdin = child.stdin.take().expect("stdin");
    child.wait().expect("wait");
    stdin
}

#[test]
fn a_script_can_flood_complain_spawn_hang_and_exit() {
    let dir = TempDir::new().expect("folder");
    let script = Run::script(
        dir.path(),
        &json!([
            {"on": "instruct", "do": [
                {"event": {"type": "accepted", "value": {"instruction": "$id"}}},
                {"event": {"type": "turnStarted", "value": {"turn": "$turn", "by": "user", "quiet": false}}},
                {"event": {"type": "item", "value": {"key": "a", "turn": "$turn", "open": true,
                    "body": {"kind": "answer", "text": ""}}}},
                {"flood": 100000},
                {"sleep": 10},
                {"stderr": "noise"},
                {"raw": "not json"},
                {"spawn": ["true"]},
                {"event": {"type": "closed", "value": {"key": "a", "status": "done"}}},
                {"event": {"type": "turnEnded", "value": {"turn": "$turn", "end": {"type": "completed"}}}}
            ]},
            {"on": "interrupt", "do": [{"hang": true}, {"raw": "{\"process\":\"terminate\"}"}]},
            {"on": "compact", "do": [{"exit": 3}]}
        ]),
    );
    let mut run = Run::start(script.clone(), open(dir.path()));
    run.until(is_opened);
    run.give(Input::Do(instruct("i1")));
    let flooded: usize = run
        .until(turn_ended)
        .iter()
        .map(|event| match event {
            Event::Append { key, text } if key == "a" => text.len(),
            _ => 0,
        })
        .sum();
    assert_eq!(flooded, 100_000);
    assert!(run.received().iter().any(|r| r["spawned"].is_u64()));
    run.give(Input::Do(Command::Compact));
    assert_eq!(run.end(), Some(3));
    drop(run);

    let mut run = Run::start(script, open(dir.path()));
    run.until(is_opened);
    run.give(Input::Do(Command::Interrupt { turn: "t".into() }));
    while run.process.is_none() {
        let (stream, bytes) = run
            .lines
            .recv_timeout(Duration::from_secs(10))
            .expect("a line");
        run.give(Input::Line {
            stream,
            bytes: &bytes,
        });
    }
    assert_eq!(run.process, Some(ProcessStep::Terminate));
    let pid = rustix::process::Pid::from_child(&run.child);
    rustix::process::kill_process(pid, rustix::process::Signal::TERM).expect("signal");
    run.give(Input::Close);
    // Neither SIGTERM, the close line nor the end of its input stops it.
    drop(std::mem::replace(&mut run.stdin, closed_pipe()));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(run.child.try_wait().expect("state"), None);
    run.child.kill().expect("kill");
    assert_eq!(run.end(), None);
}

/// An accepted instruction and its turn, then what the case adds.
fn turn_with(rest: Value) -> Value {
    let mut actions = vec![
        json!({"event": {"type": "accepted", "value": {"instruction": "$id"}}}),
        json!({"event": {"type": "turnStarted", "value": {"turn": "$turn", "by": "user", "quiet": false}}}),
    ];
    actions.extend(rest.as_array().expect("actions").iter().cloned());
    json!({"on": "instruct", "do": actions})
}

fn answer_item(key: &str, open: bool) -> Value {
    json!({"event": {"type": "item", "value": {"key": key, "turn": "$turn", "open": open,
        "body": {"kind": "answer", "text": ""}}}})
}

fn closed_item(key: &str) -> Value {
    json!({"event": {"type": "closed", "value": {"key": key, "status": "done"}}})
}

fn completed() -> Value {
    json!({"event": {"type": "turnEnded", "value": {"turn": "$turn", "end": {"type": "completed"}}}})
}

#[test]
fn an_interrupt_closes_what_is_open_and_ends_only_the_open_turn() {
    let dir = TempDir::new().expect("folder");
    let request = json!({"event": {"type": "item", "value": {"key": "r", "turn": "$turn", "open": true,
        "body": {"kind": "request", "id": "r", "complete": true, "state": {"type": "open"},
            "ask": {"type": "question", "text": "q"}, "answers": ["refuse"]}}}});
    let script = Run::script(
        dir.path(),
        &json!([turn_with(json!([
            answer_item("a", true),
            answer_item("b", false),
            {"flood": 3},
            answer_item("c", true),
            request
        ]))]),
    );
    let mut run = Run::start(script, open(dir.path()));
    run.until(is_opened);
    run.give(Input::Do(instruct("i1")));
    run.until(|e| matches!(e, Event::Item(item) if item.key == "r"));
    let interrupt = || {
        Input::Do(Command::Interrupt {
            turn: "g1-t1".into(),
        })
    };
    run.give(interrupt());
    let stopped = |key: &str| Event::Closed {
        key: key.into(),
        status: ItemStatus::Stopped,
    };
    let interrupted = Event::TurnEnded {
        turn: "g1-t1".into(),
        end: TurnEnd::Interrupted,
    };
    let request = Event::RequestClosed {
        request: "r".into(),
    };
    assert_eq!(
        run.until(turn_ended),
        vec![stopped("a"), stopped("c"), request, interrupted]
    );
    // One that crosses the end of its turn does nothing.
    run.give(interrupt());
    run.give(Input::Do(Command::Compact));
    let next = run.until(turn_ended);
    assert!(matches!(next[0], Event::TurnStarted { .. }), "{next:?}");
}

#[test]
fn a_flood_only_goes_to_an_open_item() {
    let dir = TempDir::new().expect("folder");
    let script = Run::script(
        dir.path(),
        &json!([
            turn_with(json!([answer_item("a", true), closed_item("a"), completed()])),
            turn_with(json!([{"flood": 10}, closed_item("$turn-flood"), completed()])),
            turn_with(json!([
                answer_item("k", true),
                answer_item("n", false),
                {"flood": 7},
                closed_item("k"),
                completed()
            ])),
            {"on": "endWork", "do": [{"flood": 5}]}
        ]),
    );
    let mut run = Run::start(script, open(dir.path()));
    run.until(is_opened);
    let appended = |events: &[Event]| -> Vec<(String, usize)> {
        let appends = events.iter().filter_map(|event| match event {
            Event::Append { key, text } => Some((key.clone(), text.len())),
            _ => None,
        });
        appends.collect()
    };
    for (id, expected) in [
        ("i1", vec![]),
        ("i2", vec![("g1-t2-flood".to_owned(), 10)]),
        ("i3", vec![("k".to_owned(), 7)]),
    ] {
        run.give(Input::Do(instruct(id)));
        assert_eq!(appended(&run.until(turn_ended)), expected, "{id}");
    }
    run.give(Input::Do(Command::EndWork { work: "w".into() }));
    let events = run.until(|e| matches!(e, Event::Append { .. }));
    let [Event::Item(item), Event::Append { key, .. }] = &events[..] else {
        panic!("{events:?}");
    };
    assert_eq!((item.turn.as_deref(), item.open), (None, true));
    assert_eq!(&item.key, key);
    assert!(!key.contains("None"), "{key}");
}
