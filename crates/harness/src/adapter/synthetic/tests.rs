//! The wire form: every command and event as a line. The adapter's own rules and the runs with
//! `tool.py` have their own files.

mod rules;
mod runs;

use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(super) fn open(folder: &Path) -> Open {
    Open {
        generation: 1,
        folder: folder.to_owned(),
        conversation: None,
        fresh: "f-1".into(),
        settings: ChosenSettings::default(),
        reported: ReportedSettings::default(),
        tokens: None,
        trust: FolderSettings::NotAsked,
        shown: Vec::new(),
        unsettled: Vec::new(),
        ignored: Vec::new(),
        client: "0.0.0".into(),
        program: String::new(),
        unsure: false,
        pi_home: None,
        from_terminal: false,
        delegate: None,
    }
}

pub(super) fn adapter() -> Box<dyn Adapter> {
    tool(Family::Synthetic).open(open(Path::new("/w")))
}

pub(super) fn out(bytes: &[u8]) -> Input<'_> {
    Input::Line {
        stream: Stream::Out,
        bytes,
    }
}

pub(super) fn err(bytes: &[u8]) -> Input<'_> {
    Input::Line {
        stream: Stream::Err,
        bytes,
    }
}

pub(super) fn written(step: &Step) -> Vec<Value> {
    step.writes
        .iter()
        .map(|write| {
            let line = write.bytes.strip_suffix(b"\n").expect("a line feed");
            serde_json::from_slice(line).expect("JSON")
        })
        .collect()
}

pub(super) fn content() -> ChatContent {
    ChatContent::Text {
        text: "secret words".into(),
        images: vec![],
    }
}

pub(super) fn instruct(id: &str) -> Command {
    Command::Instruct {
        id: id.into(),
        content: content(),
        settings: ChosenSettings::default(),
        images: vec![],
    }
}

#[test]
fn every_command_goes_out_as_a_line() {
    let text = json!({"type": "text", "text": "secret words"});
    let table = [
        (
            instruct("i"),
            json!({"type": "instruct", "id": "i", "content": text, "settings": {}}),
        ),
        (
            Command::Steer {
                id: "i".into(),
                turn: "t".into(),
                content: content(),
            },
            json!({"type": "steer", "id": "i", "turn": "t", "content": text}),
        ),
        (
            Command::Instruct {
                id: "i".into(),
                content: ChatContent::Command {
                    name: "n".into(),
                    args: "a".into(),
                },
                settings: ChosenSettings {
                    model: Some("m".into()),
                    ..ChosenSettings::default()
                },
                images: vec![],
            },
            json!({"type": "instruct", "id": "i", "content": {"type": "command", "name": "n", "args": "a"},
                "settings": {"model": "m"}}),
        ),
        (
            Command::Answer {
                request: "r".into(),
                answer: ChatAnswer::Choice {
                    choice: ChatChoice::AllowOnce,
                },
            },
            json!({"type": "answer", "request": "r", "answer": {"type": "choice", "choice": "allowOnce"}}),
        ),
        (
            Command::Interrupt { turn: "t".into() },
            json!({"type": "interrupt", "turn": "t"}),
        ),
        (
            Command::Set {
                key: SettingKey::Effort,
                value: Some("high".into()),
            },
            json!({"type": "set", "key": "effort", "value": "high"}),
        ),
        (
            Command::Set {
                key: SettingKey::Model,
                value: None,
            },
            json!({"type": "set", "key": "model"}),
        ),
        (Command::Compact, json!({"type": "compact"})),
        (
            Command::EndWork { work: "w".into() },
            json!({"type": "endWork", "work": "w"}),
        ),
    ];
    let mut adapter = adapter();
    for (command, expected) in table {
        let step = adapter.step(Input::Do(command.clone()));
        assert_eq!(written(&step), vec![json!({"command": expected})]);
        assert_eq!(
            serde_json::from_value::<Command>(expected).expect("read back"),
            command
        );
    }
}

#[test]
fn every_event_comes_in_as_a_line() {
    let s = String::from;
    let tokens = TokenCount {
        input: 1,
        output: 2,
        cache_read: 3,
        cache_write: 4,
    };
    let failed = TurnEnd::Failed {
        reason: FailReason::ContextFull,
        message: s("m"),
    };
    let event = |kind: &str, value: Value| json!({"type": kind, "value": value});
    let mut table = vec![
        (
            Event::Opened {
                conversation: s("c"),
                version: Some(s("1")),
                replaced: true,
            },
            event(
                "opened",
                json!({"conversation": "c", "version": "1", "replaced": true}),
            ),
        ),
        (Event::OpenWaits, json!({"type": "openWaits"})),
        (
            Event::Reported(ReportedSettings {
                model: Some(s("m")),
                ..ReportedSettings::default()
            }),
            event("reported", json!({"model": "m"})),
        ),
        (
            Event::SettingRefused {
                key: SettingKey::Model,
                message: s("m"),
            },
            event("settingRefused", json!({"key": "model", "message": "m"})),
        ),
        (
            Event::TurnStarted {
                turn: s("t"),
                by: TurnBy::Tool,
                quiet: true,
            },
            event(
                "turnStarted",
                json!({"turn": "t", "by": "tool", "quiet": true}),
            ),
        ),
        (
            Event::TurnEnded {
                turn: s("t"),
                end: failed,
            },
            event(
                "turnEnded",
                json!({"turn": "t", "end": {"type": "failed", "reason": "contextFull", "message": "m"}}),
            ),
        ),
        (
            Event::Waiting {
                instruction: s("i"),
            },
            event("waiting", json!({"instruction": "i"})),
        ),
        (
            Event::Accepted {
                instruction: s("i"),
            },
            event("accepted", json!({"instruction": "i"})),
        ),
        (
            Event::Refused {
                instruction: s("i"),
                message: s("m"),
            },
            event("refused", json!({"instruction": "i", "message": "m"})),
        ),
        (
            Event::Returned {
                instruction: s("i"),
            },
            event("returned", json!({"instruction": "i"})),
        ),
        (
            Event::Finished {
                instruction: s("i"),
            },
            event("finished", json!({"instruction": "i"})),
        ),
        (
            Event::Item(ItemUpdate {
                key: s("k"),
                turn: Some(s("t")),
                open: true,
                body: ChatItemBody::Plan {
                    text: s("p"),
                    steps: None,
                },
            }),
            event(
                "item",
                json!({"key": "k", "turn": "t", "open": true, "body": {"kind": "plan", "text": "p"}}),
            ),
        ),
        (
            Event::Append {
                key: s("k"),
                text: s("x"),
            },
            event("append", json!({"key": "k", "text": "x"})),
        ),
        (
            Event::Closed {
                key: s("k"),
                status: ItemStatus::Refused,
            },
            event("closed", json!({"key": "k", "status": "refused"})),
        ),
        (
            Event::RequestClosed { request: s("r") },
            event("requestClosed", json!({"request": "r"})),
        ),
        (
            Event::AnswerFailed { request: s("r") },
            event("answerFailed", json!({"request": "r"})),
        ),
        (
            Event::InterruptFailed { turn: s("t") },
            event("interruptFailed", json!({"turn": "t"})),
        ),
        (
            Event::CompactFailed { message: s("m") },
            event("compactFailed", json!({"message": "m"})),
        ),
        (
            Event::Context {
                used: Some(1),
                size: Some(2),
            },
            event("context", json!({"used": 1, "size": 2})),
        ),
        (
            Event::Context {
                used: None,
                size: Some(2),
            },
            event("context", json!({"size": 2})),
        ),
        (
            Event::Chose {
                key: SettingKey::Permission,
                value: Some(s("wide")),
            },
            event("chose", json!({"key": "permission", "value": "wide"})),
        ),
        (
            Event::Chose {
                key: SettingKey::Model,
                value: None,
            },
            event("chose", json!({"key": "model"})),
        ),
        (
            Event::Tokens(tokens),
            event(
                "tokens",
                json!({"input": 1, "output": 2, "cacheRead": 3, "cacheWrite": 4}),
            ),
        ),
        (
            Event::Commands(vec![ChatCommand {
                name: s("n"),
                description: s("d"),
            }]),
            event("commands", json!([{"name": "n", "description": "d"}])),
        ),
        (
            Event::Work(Some(vec![ChatWork {
                can_cancel: None,
                subagent: false,
                id: s("w"),
                command: s("c"),
                turn: None,
                process: false,
            }])),
            event(
                "work",
                json!([{"id": "w", "command": "c", "process": false}]),
            ),
        ),
        (
            Event::Work(Some(vec![ChatWork {
                can_cancel: None,
                subagent: false,
                id: s("w"),
                command: s("c"),
                turn: None,
                process: true,
            }])),
            event(
                "work",
                json!([{"id": "w", "command": "c", "process": true}]),
            ),
        ),
        (Event::Work(None), event("work", Value::Null)),
        (
            Event::Features(ChatFeatures {
                stops_subagents: false,
                steer: true,
                compact: false,
                slash_text: true,
                work: false,
                images: false,
            }),
            event(
                "features",
                json!({"steer": true, "compact": false, "slashText": true, "work": false, "images": false}),
            ),
        ),
        (
            Event::Models(vec![ChatModel {
                value: s("m"),
                label: s("M"),
                efforts: vec![s("low")],
                default_effort: Some(s("low")),
                is_default: true,
            }]),
            event(
                "models",
                json!([{"value": "m", "label": "M", "efforts": ["low"], "defaultEffort": "low",
                    "isDefault": true}]),
            ),
        ),
    ];
    for (end, word) in [
        (TurnEnd::Completed, "completed"),
        (TurnEnd::Interrupted, "interrupted"),
        (TurnEnd::Quiet, "quiet"),
    ] {
        let expected = event("turnEnded", json!({"turn": "t", "end": {"type": word}}));
        table.push((Event::TurnEnded { turn: s("t"), end }, expected));
    }
    use FailReason as R;
    for (reason, word) in [
        (R::UsageLimit, "usageLimit"),
        (R::SignIn, "signIn"),
        (R::Network, "network"),
        (R::Server, "server"),
        (R::Other, "other"),
    ] {
        let end = TurnEnd::Failed {
            reason,
            message: s(""),
        };
        let sent = json!({"type": "failed", "reason": word, "message": ""});
        table.push((
            Event::TurnEnded { turn: s("t"), end },
            event("turnEnded", json!({"turn": "t", "end": sent})),
        ));
    }
    use OpenFailure as F;
    for (failure, sent) in [
        (F::SignIn, json!({"type": "signIn"})),
        (F::Gone, json!({"type": "gone"})),
        (F::InUse, json!({"type": "inUse"})),
        (F::OtherConversation, json!({"type": "otherConversation"})),
        (F::OtherSettings, json!({"type": "otherSettings"})),
        (
            F::FolderFiles {
                files: vec![PathBuf::from("/a")],
            },
            json!({"type": "folderFiles", "files": ["/a"]}),
        ),
        (
            F::TooOld { version: s("1") },
            json!({"type": "tooOld", "version": "1"}),
        ),
        (
            F::Tool { message: s("m") },
            json!({"type": "tool", "message": "m"}),
        ),
    ] {
        table.push((Event::OpenFailed(failure), event("openFailed", sent)));
    }
    let mut adapter = adapter();
    for (expected, sent) in table {
        let line = json!({"event": sent}).to_string();
        let step = adapter.step(out(line.as_bytes()));
        assert_eq!(step.events, vec![expected.clone()], "{line}");
        assert_eq!(serde_json::to_value(&expected).expect("write"), sent);
    }
    // As the tool writes an event that has no value.
    let line = br#"{"event":{"type":"openWaits","value":null}}"#;
    assert_eq!(adapter.step(out(line)).events, [Event::OpenWaits]);
}

#[test]
fn work_without_the_later_field_is_inside_the_tool() {
    let line = br#"{"event":{"type":"work","value":[{"id":"w","command":"c"}]}}"#;
    let step = adapter().step(out(line));
    let [Event::Work(Some(work))] = &step.events[..] else {
        panic!("{step:?}");
    };
    assert!(!work[0].process);
}

#[test]
fn a_wake_ends_an_open_quiet_turn_also_after_a_load() {
    let mut adapter = adapter();
    let started =
        br#"{"event":{"type":"turnStarted","value":{"turn":"t","by":"tool","quiet":true}}}"#;
    adapter.step(out(started));
    let mut loaded = super::Synthetic.load(&adapter.save()).expect("loaded");
    let ended = Event::TurnEnded {
        turn: "t".into(),
        end: TurnEnd::Quiet,
    };
    assert_eq!(loaded.step(Input::Wake).events, vec![ended]);
    assert_eq!(loaded.step(Input::Wake), Step::default());
}

#[test]
fn process_and_wake_lines_are_followed_and_others_ignored() {
    let mut adapter = adapter();
    assert_eq!(adapter.wake(), None);
    for (line, process) in [
        (r#"{"process":"closeInput"}"#, ProcessStep::CloseInput),
        (r#"{"process":"terminate"}"#, ProcessStep::Terminate),
        (r#"{"process":"kill"}"#, ProcessStep::Kill),
    ] {
        assert_eq!(adapter.step(out(line.as_bytes())).process, Some(process));
    }
    assert_eq!(adapter.step(out(br#"{"wakeMs":500}"#)), Step::default());
    assert_eq!(adapter.wake(), Some(Duration::from_millis(500)));
    let ignored = [
        out(b"not json"),
        out(br#"{"event":{"type":"later","value":1}}"#),
        out(br#"{"other":1}"#),
        err(br#"{"process":"terminate"}"#),
        Input::TooLong {
            stream: Stream::Out,
        },
        Input::Lost,
        Input::Wake,
    ];
    for input in ignored {
        assert_eq!(adapter.step(input), Step::default());
    }
    assert_eq!(adapter.wake(), Some(Duration::from_millis(500)));
    adapter.step(out(br#"{"wakeMs":0}"#));
    assert_eq!(adapter.wake(), None);
}

#[test]
fn an_answer_to_a_request_the_tool_closed_is_not_reopened() {
    let mut adapter = adapter();
    let answer = Command::Answer {
        request: "r".into(),
        answer: ChatAnswer::Choice {
            choice: ChatChoice::Refuse,
        },
    };
    let id = adapter.step(Input::Do(answer)).writes[0].id;
    adapter.step(out(
        br#"{"event":{"type":"requestClosed","value":{"request":"r"}}}"#,
    ));
    assert_eq!(adapter.step(Input::NotWritten(id)), Step::default());
}

#[test]
fn the_probe_is_one_line_and_takes_the_answer_as_it_is() {
    let synthetic = tool(Family::Synthetic);
    let (arguments, mut probe) = synthetic.probe("0.0.0");
    assert!(arguments.is_empty());
    let line = r#"{"probe":true}"#.to_owned();
    assert_eq!(
        probe.step(ProbeInput::Started),
        ProbeStep::Write(vec![line])
    );
    let noise = probe.step(ProbeInput::Line(b"noise"));
    assert_eq!(noise, ProbeStep::Write(Vec::new()));
    let reply = br#"{"probed":{"type":"old","version":"1","needs":"2"}}"#;
    let old = Probed::Old {
        version: "1".into(),
        needs: "2".into(),
    };
    assert_eq!(probe.step(ProbeInput::Line(reply)), ProbeStep::Done(old));
    let ended = probe.step(ProbeInput::Ended { stderr: "gone" });
    let message = "gone".into();
    assert_eq!(ended, ProbeStep::Done(Probed::Failed { message }));
    assert_eq!(synthetic.ignored(&["--any".into()]), []);
    assert_eq!(synthetic.probe_limit(), Duration::from_secs(10));
}
