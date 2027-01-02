//! Host records, replays and the end of the process.

use super::apply::{Change, Reached};
use super::apply_fixture::*;
use super::launch::raise_generation;
use super::model::*;
use super::test_fixture::Fixture;
use crate::state::AgentState;
use devbox_harness::{
    adapter::{Event, FolderSettings, Input, OpenFailure, Stream, TurnEnd},
    client::Received,
    model::{
        ChatAnswer, ChatChoice, ChatItemBody, ChatOutput, ItemStatus, NoticeCode, RequestState,
    },
    wire::Entry,
};
use std::path::PathBuf;

const STARTED: Entry = Entry::Started { pid: 1 };

fn command(key: &str) -> Change {
    let body = ChatItemBody::Command {
        command: "serve".into(),
        folder: None,
        output: ChatOutput::default(),
        exit_code: None,
        status: ItemStatus::Running,
    };
    item(key, None, true, body)
}

fn kinds(items: &[TimelineItem]) -> Vec<&'static str> {
    items.iter().map(|item| item.body.kind()).collect()
}

fn request_state(item: &TimelineItem) -> &RequestState {
    match &item.body {
        ChatItemBody::Request(request) => &request.state,
        other => panic!("not a request: {}", other.kind()),
    }
}

#[test]
fn a_record_is_taken_once_and_an_end_settles_the_writes() {
    let mut reached = Reached {
        seq: 0,
        sent: 5,
        written: 3,
        started: true,
    };
    let end = record(
        4,
        Entry::End {
            code: Some(0),
            signal: None,
        },
        "",
    );
    let inputs = reached.take(&end);
    let ended = Input::Ended {
        code: Some(0),
        signal: None,
    };
    assert_eq!(inputs, [Input::NotWritten(4), Input::NotWritten(5), ended]);
    assert_eq!((reached.seq, reached.written), (4, 5));
    assert!(reached.take(&end).is_empty());
}

#[test]
fn the_adapter_gets_nothing_before_started() {
    let mut reached = Reached::default();
    let lost = Entry::Lost { from: 1, to: 1 };
    let too_long = Entry::TooLong {
        stream: Stream::Out,
        bytes: 9,
    };
    let early = [Entry::Prep, lost, too_long, Entry::Err];
    for (seq, entry) in (1..).zip(early) {
        assert!(reached.take(&record(seq, entry, "x")).is_empty(), "{seq}");
    }
    let mut ended = reached;
    let end = Entry::End {
        code: None,
        signal: None,
    };
    assert!(ended.take(&record(5, end, "")).is_empty());
    assert_eq!(reached.take(&record(5, STARTED, "")), [Input::Started]);
    let line = record(6, Entry::Err, "warn");
    let expected = Input::Line {
        stream: Stream::Err,
        bytes: b"warn",
    };
    assert_eq!(reached.take(&line), [expected]);
    let wrote = record(7, Entry::Wrote { id: 1 }, "");
    assert_eq!(reached.take(&wrote), [Input::Wrote(1)]);
    let failed = record(8, Entry::WriteFailed { id: 2 }, "");
    assert_eq!(reached.take(&failed), [Input::NotWritten(2)]);
    assert_eq!(reached.written, 2);
}

/// Numbers the records from 1.
fn script(steps: Vec<(Entry, &str, Vec<Change>)>) -> Vec<(Received, Vec<Change>)> {
    (1..)
        .zip(steps)
        .map(|(seq, (entry, body, changes))| (record(seq, entry, body), changes))
        .collect()
}

#[tokio::test]
async fn a_bound_opening_requires_the_hosts_started_entry_even_after_setup_succeeds() {
    let f = Fixture::new();
    f.starting("a").await;
    f.write("a", |_, chat, _| {
        chat.record.bound_start_pending = true;
        chat.record.prepare = vec!["true".into()];
        Ok(())
    })
    .await;
    let end = Entry::PrepEnd {
        code: Some(0),
        signal: None,
    };
    let steps = script(vec![
        (
            Entry::Prep,
            "setup",
            vec![Change::Entry(record(1, Entry::Prep, "setup"))],
        ),
        (end.clone(), "", vec![Change::Entry(record(2, end, ""))]),
        (STARTED, "", vec![Change::Tool { process: None }]),
    ]);
    f.feed("a", &steps[..2]).await;
    let record = f.row("a").await.record;
    assert!(record.prepare.is_empty());
    assert!(record.check_reopen().is_err());
    let get = || crate::GetAgent { id: "a".into() };
    let restarted = f.again();
    let starting = restarted.conversation(get()).await.expect("preparing");
    assert!(!starting.needs_new_task);
    f.write("a", |_, chat, _| {
        chat.record.process = ChatProcess::Unknown;
        Ok(())
    })
    .await;
    let uncertain = restarted.conversation(get()).await.expect("unknown");
    assert!(uncertain.needs_new_task);
    // Attaching to the same host can recover Started even without a known pid.
    f.feed("a", &steps).await;
    let record = f.row("a").await.record;
    assert!(record.started);
    record.check_reopen().expect("reopening allowed");
    let saved = serde_json::to_value(record).expect("stored");
    assert!(saved.get("boundStartPending").is_none());
    let old: ChatRecord = serde_json::from_value(saved).expect("older record");
    old.check_reopen().expect("ordinary chat");
    let chat = restarted.conversation(get()).await.expect("reconnected");
    assert!(!chat.needs_new_task);
    assert!(
        serde_json::to_value(chat)
            .expect("wire")
            .get("needsNewTask")
            .is_none()
    );
}

#[tokio::test]
async fn the_same_records_change_nothing_a_second_time() {
    let f = Fixture::new();
    f.starting("a").await;
    for id in ["i1", "i2", "i3", "i4"] {
        f.instruct("a", id, InstructionState::Sending).await;
    }
    let prep_end = Entry::PrepEnd {
        code: Some(0),
        signal: None,
    };
    let lost = Entry::Lost { from: 6, to: 6 };
    let too_long = Entry::TooLong {
        stream: Stream::Out,
        bytes: 9,
    };
    let entry = |seq, entry: Entry, body| Change::Entry(record(seq, entry, body));
    let line = |of: Change| (Entry::Out, "{}", vec![of]);
    let instruction = |id: &str| id.to_owned();
    let failed = TurnEnd::Failed {
        reason: devbox_harness::adapter::FailReason::Server,
        message: "m".into(),
    };
    let mut steps = vec![
        (Entry::Prep, "one", vec![entry(1, Entry::Prep, "one")]),
        (prep_end.clone(), "", vec![entry(2, prep_end, "")]),
        (
            STARTED,
            "",
            vec![Change::Tool {
                process: Some((1, 2)),
            }],
        ),
        line(event(Event::Opened {
            conversation: "c".into(),
            version: Some("1.0.0".into()),
            replaced: true,
        })),
        line(event(Event::Reported(Default::default()))),
        (lost.clone(), "", vec![entry(6, lost, "")]),
        (too_long.clone(), "", vec![entry(7, too_long, "")]),
        line(event(Event::Tokens(Default::default()))),
    ];
    steps.extend(
        [
            event(Event::Accepted {
                instruction: instruction("i1"),
            }),
            started("t"),
            said("k", "t", true, ""),
            text("k", 1, "hi"),
            command("c"),
            approval("r", Some("t"), "ls"),
            closed_request("r"),
            event(Event::Closed {
                key: "k".into(),
                status: ItemStatus::Done,
            }),
            event(Event::Refused {
                instruction: instruction("i2"),
                message: "no".into(),
            }),
            event(Event::Returned {
                instruction: instruction("i3"),
            }),
            event(Event::Finished {
                instruction: instruction("i4"),
            }),
            completed("t"),
            started("u"),
            ended("u", TurnEnd::Interrupted),
            started("v"),
            ended("v", TurnEnd::Quiet),
            started("w"),
            ended("w", failed),
        ]
        .map(line),
    );
    steps.push((
        Entry::End {
            code: Some(1),
            signal: None,
        },
        "",
        vec![over(false)],
    ));
    let script = script(steps);
    f.feed("a", &script).await;
    let first = f.dump("a").await;
    f.feed("a", &script).await;
    assert_eq!(f.dump("a").await, first);

    f.starting("b").await;
    let refused = Change::Event {
        at_ms: 7,
        event: Event::OpenFailed(OpenFailure::Gone),
    };
    let script = self::script(vec![(STARTED, "", vec![refused, over(false)])]);
    f.feed("b", &script).await;
    let first = f.dump("b").await;
    f.feed("b", &script).await;
    assert_eq!(f.dump("b").await, first);
}

#[tokio::test]
async fn settings_that_cannot_be_found_twice_are_said_so() {
    let f = Fixture::new();
    f.starting("a").await;
    let files = vec![PathBuf::from("/work/.claude/settings.json")];
    let unshown = OpenFailure::FolderFiles { files };
    let unfound = OpenFailure::Tool {
        message: "도구가 작업 폴더의 설정을 읽었는데 Devbox는 그 파일을 찾지 못했습니다. \
                  보여 드리지 못한 설정으로는 열지 않습니다."
            .into(),
    };
    let found = |shown: &[&str]| UsedTrust {
        settings: FolderSettings::Use,
        shown: shown.iter().map(PathBuf::from).collect(),
    };
    // What the last look found, and what is told when the tool read something else.
    let openings = [
        (found(&[]), &unshown),
        (found(&[]), &unfound),
        (found(&[]), &unfound),
        (found(&["/work/.mcp.json"]), &unshown),
        (found(&["/work/.mcp.json"]), &unfound),
    ];
    let open = async |trust: UsedTrust| {
        f.write("a", move |_, chat, _| {
            raise_generation(chat, "/work".into(), "fresh".into());
            // The one the fixture writes.
            chat.generation = 1;
            chat.record.trust = Some(trust);
            Ok(())
        })
        .await;
    };
    for (at, (trust, told)) in openings.into_iter().enumerate() {
        open(trust).await;
        let failed = event(Event::OpenFailed(unshown.clone()));
        f.apply("a", vec![failed, over(false)]).await;
        let why = told.clone();
        let failure = f.row("a").await.record.failure;
        assert_eq!(failure, Some(ChatFailure::Open { why }), "{at}");
    }
    // It has opened in between: what was read then is not what is read now.
    open(found(&["/work/.mcp.json"])).await;
    let opened = event(Event::Opened {
        conversation: "c".into(),
        version: None,
        replaced: false,
    });
    f.apply("a", vec![opened, over(false)]).await;
    open(found(&["/work/.mcp.json"])).await;
    f.apply("a", vec![event(Event::OpenFailed(unshown.clone()))])
        .await;
    let failure = f.row("a").await.record.failure;
    assert_eq!(failure, Some(ChatFailure::Open { why: unshown }));
}

#[tokio::test]
async fn every_end_leaves_nothing_open() {
    let f = Fixture::new();
    f.running("a").await;
    f.apply("a", vec![approval("r", None, "ls"), command("c")])
        .await;
    assert_eq!(f.task("a").await.state, AgentState::Waiting);
    f.apply("a", vec![over(false)]).await;
    let items = f.items("a").await;
    assert_eq!(kinds(&items), ["request", "command"]);
    assert_eq!(request_state(&items[0]), &RequestState::Gone);
    assert!(items.iter().all(|item| !item.open));
    assert!(matches!(
        items[1].body,
        ChatItemBody::Command {
            status: ItemStatus::Stopped,
            ..
        }
    ));
    let task = f.task("a").await;
    assert_eq!((task.state, task.attention), (AgentState::Idle, None));
    let row = f.row("a").await;
    assert_eq!(row.record.process, ChatProcess::Off);
    assert_eq!(row.record.failure, None);
    // A second end changes nothing.
    let before = f.dump("a").await;
    f.apply("a", vec![over(false)]).await;
    assert_eq!(f.dump("a").await, before);
}

/// Leaves the conversation in the middle of one kind of work.
async fn working(f: &Fixture, id: &str, kind: &str) {
    f.running(id).await;
    let instruction = format!("i-{id}");
    match kind {
        "turn" => f.apply(id, vec![started("t")]).await,
        "sending" => {
            f.instruct(id, &instruction, InstructionState::Sending)
                .await;
            f.apply(id, vec![]).await;
        }
        "awaiting" => {
            f.instruct(id, &instruction, InstructionState::Sending)
                .await;
            let accepted = event(Event::Accepted { instruction });
            f.apply(id, vec![accepted]).await;
        }
        _ => {
            f.apply(id, vec![approval("r", None, "ls")]).await;
            f.write(id, |tx, chat, _| {
                let mut row = super::store::item(tx, &chat.id, "r")?.expect("request");
                let ChatItemBody::Request(request) = &mut row.stored.item else {
                    panic!("not a request")
                };
                request.state = RequestState::Answering {
                    answer: ChatAnswer::Choice {
                        choice: ChatChoice::AllowOnce,
                    },
                };
                super::store::put_item(tx, chat, "r", true, &row.stored)
            })
            .await;
            f.apply(id, vec![]).await;
        }
    }
}

#[tokio::test]
async fn a_tool_that_ends_while_it_works() {
    let f = Fixture::new();
    for kind in ["turn", "sending", "awaiting", "answering"] {
        for asked in [false, true] {
            let id = format!("{kind}-{asked}");
            working(&f, &id, kind).await;
            // An answer on its way, without a turn, is not running.
            let before = match kind {
                "answering" => AgentState::Idle,
                _ => AgentState::Running,
            };
            assert_eq!(f.task(&id).await.state, before, "{id}");
            let seq = f.task(&id).await.activity_seq;
            f.apply(&id, vec![over(asked)]).await;
            let task = f.task(&id).await;
            let items = f.items(&id).await;
            let ended = items.iter().filter(|item| {
                matches!(
                    item.body,
                    ChatItemBody::Notice {
                        code: NoticeCode::ToolEnded,
                        ..
                    }
                )
            });
            assert!(items.iter().all(|item| !item.open), "{id}");
            let record = f.row(&id).await.record;
            assert_eq!((record.turn, record.awaiting_turn), (None, None), "{id}");
            if kind == "sending" {
                let row = f.instruction(&format!("i-{id}")).await;
                assert_eq!(row.state, InstructionState::Unknown);
            }
            if asked {
                assert_eq!((task.state, task.attention), (AgentState::Idle, None));
                assert_eq!(ended.count(), 0, "{id}");
            } else {
                assert_eq!(task.state, AgentState::Failed, "{id}");
                assert_eq!(task.reason.as_deref(), Some("session_lost"));
                let note = task.attention.expect("note");
                assert_eq!(note.message, "답변 중에 도구가 종료되었습니다");
                assert_eq!(note.seq, Some(seq + 1), "{id}");
                assert_eq!(ended.count(), 1, "{id}");
            }
        }
    }
}

#[tokio::test]
async fn a_body_that_cannot_be_read_stays_as_it_is() {
    let f = Fixture::new();
    f.running("a").await;
    f.instruct("a", "i", InstructionState::Sending).await;
    f.apply("a", vec![command("c")]).await;
    f.write("a", |tx, _, _| {
        tx.execute("UPDATE agents_items SET body='{\"later\":1}'", [])?;
        tx.execute("UPDATE agents_instructions SET body='{\"later\":2}'", [])
    })
    .await;
    f.apply("a", vec![text("c", 1, "x"), over(true)]).await;
    let (item, instruction): ((String, bool), (String, String)) = f
        .svc
        .db
        .read(|tx| {
            let item = tx.query_row("SELECT body,open FROM agents_items", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
            let sql = "SELECT body,state FROM agents_instructions";
            let instruction = tx.query_row(sql, [], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok((item, instruction))
        })
        .await
        .expect("rows");
    assert_eq!(item, ("{\"later\":1}".into(), false));
    assert_eq!(instruction, ("{\"later\":2}".into(), "unknown".into()));
}

#[tokio::test]
async fn every_preparation_is_its_own_item() {
    let f = Fixture::new();
    f.starting("a").await;
    f.apply("a", vec![Change::Entry(record(1, Entry::Prep, "one"))])
        .await;
    f.apply("a", vec![text("g1:prepare", 1, "\nmore")]).await;
    let written = f
        .svc
        .chat_write("a", 1, |_, chat, _| {
            chat.generation = 2;
            Ok(())
        })
        .await;
    assert!(written.is_ok());
    let two = Change::Entry(record(2, Entry::Prep, "two\u{1b}[31m"));
    let written = f
        .svc
        .chat_write("a", 2, move |tx, chat, task| {
            super::apply::apply(tx, chat, task, vec![two])
        })
        .await;
    assert!(written.is_ok());
    let outputs: Vec<_> = f
        .items("a")
        .await
        .into_iter()
        .map(|item| match item.body {
            ChatItemBody::Preparation { output, .. } => output.text,
            other => panic!("{}", other.kind()),
        })
        .collect();
    assert_eq!(outputs, ["one\nmore", "two"]);
}

#[tokio::test]
async fn a_preparation_that_fails_fails_the_conversation() {
    let f = Fixture::new();
    for (id, code, signal, stored) in [
        ("code", Some(2), None, 2),
        ("signal", None, Some(15), 143),
        // Neither: it could not be started, and the last line says why.
        ("neither", None, None, -1),
    ] {
        f.starting(id).await;
        let end = Entry::PrepEnd { code, signal };
        f.apply(
            id,
            vec![
                Change::Entry(record(1, Entry::Prep, "why")),
                Change::Entry(record(2, end, "")),
                over(false),
            ],
        )
        .await;
        let task = f.task(id).await;
        assert_eq!(task.state, AgentState::Failed, "{id}");
        assert_eq!(task.reason, Some(format!("setup:{stored}")), "{id}");
        let message = task.attention.expect("note").message;
        assert_eq!(message, "대화를 시작하지 못했습니다");
        let item = &f.items(id).await[0];
        assert!(!item.open);
        assert_eq!(
            item.body,
            ChatItemBody::Preparation {
                output: ChatOutput {
                    text: "why".into(),
                    left_out: 0,
                },
                exit_code: Some(stored),
                status: ItemStatus::Failed,
            }
        );
    }
}

/// The records a host writes when the tool's program cannot be started.
#[tokio::test]
async fn a_tool_that_cannot_be_started_shows_the_hosts_words() {
    let f = Fixture::new();
    f.starting("a").await;
    let said = "프로그램을 시작하지 못했습니다: entity not found";
    let end = Entry::End {
        code: None,
        signal: None,
    };
    let err = record(1, Entry::Err, said);
    f.feed(
        "a",
        &[
            (err.clone(), vec![Change::Entry(err)]),
            (record(2, end, ""), vec![over(false)]),
        ],
    )
    .await;
    let failure = f.row("a").await.record.failure;
    assert_eq!(failure, Some(ChatFailure::Start { text: said.into() }));
    let task = f.task("a").await;
    assert_eq!(task.reason.as_deref(), Some("start_failed"));
    // Without the line the text is empty.
    f.starting("b").await;
    f.apply("b", vec![over(false)]).await;
    let failure = f.row("b").await.record.failure;
    let text = String::new();
    assert_eq!(failure, Some(ChatFailure::Start { text }));
}
