//! Stopping a turn and compacting the context, on recorded traces and on lines made by hand.

use super::open_tests::{Drive, ID, open_of};
use super::replay::{Play, Replay, replay};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};

/// What a line says, without the counts and with compaction items only when the line has others.
fn told(replay: &Replay, line: usize) -> Vec<Event> {
    let kept = |event: &&Event| !matches!(event, Event::Tokens(_) | Event::Context { .. });
    replay.at(line).iter().filter(kept).cloned().collect()
}

fn check(name: &str, rows: &[(usize, Vec<Event>)]) -> Replay {
    let played = replay(name, None, &Play::default());
    for (line, wanted) in rows {
        assert_eq!(&told(&played, *line), wanted, "{name}:{line}");
    }
    played
}

fn started(turn: &str, quiet: bool) -> Event {
    Event::TurnStarted {
        turn: turn.into(),
        by: TurnBy::User,
        quiet,
    }
}

fn ended(turn: &str, end: TurnEnd) -> Event {
    Event::TurnEnded {
        turn: turn.into(),
        end,
    }
}

fn completed(turn: &str) -> Event {
    ended(turn, TurnEnd::Completed)
}

fn failed(message: &str) -> TurnEnd {
    TurnEnd::Failed {
        reason: FailReason::Other,
        message: message.into(),
    }
}

fn compaction(turn: &str, number: u32) -> Event {
    Event::Item(ItemUpdate {
        key: format!("{turn}/compaction-{number}"),
        turn: Some(turn.into()),
        open: true,
        body: ChatItemBody::Compaction {
            status: ItemStatus::Running,
        },
    })
}

fn closed(key: &str, status: ItemStatus) -> Event {
    Event::Closed {
        key: key.into(),
        status,
    }
}

fn not_compacted(message: &str) -> Event {
    Event::CompactFailed {
        message: message.into(),
    }
}

fn not_stopped(turn: &str) -> Event {
    Event::InterruptFailed { turn: turn.into() }
}

#[test]
fn every_line_gives_these_events() {
    use ItemStatus::{Done, Failed, Stopped};
    let manual = check(
        "cmp_manual",
        &[
            (18, vec![]),
            (19, vec![]),
            (20, vec![started("g1-t3", true), compaction("g1-t3", 1)]),
            (21, vec![]),
            (22, vec![]),
            (23, vec![closed("g1-t3/compaction-1", Done)]),
            (24, vec![]),
            (25, vec![]),
            (26, vec![completed("g1-t3")]),
        ],
    );
    let count = Event::Tokens(TokenCount {
        input: 6000,
        output: 160,
        cache_read: 1200,
        cache_write: 800,
    });
    assert!(manual.at(26).contains(&count), "{:?}", manual.at(26));

    check(
        "acc_kinds",
        &[
            (51, vec![started("g1-t4", true), compaction("g1-t4", 1)]),
            (54, vec![closed("g1-t4/compaction-1", Done)]),
            (55, vec![]),
            (56, vec![]),
            (57, vec![]),
            (58, vec![]),
            (59, vec![]),
            (60, vec![completed("g1-t4")]),
        ],
    );

    let failing = check(
        "cmp_fail",
        &[
            (21, vec![closed("g1-t3/compaction-1", Failed)]),
            (23, vec![]),
        ],
    );
    let [
        Event::TurnEnded {
            turn,
            end: TurnEnd::Failed { reason, message },
        },
    ] = &told(&failing, 24)[..]
    else {
        panic!("{:?}", failing.at(24));
    };
    assert_eq!((turn.as_str(), *reason), ("g1-t3", FailReason::Other));
    let start = "Error during compaction: API Error: 500 ";
    assert!(message.starts_with(start), "{message}");

    check(
        "cmp_nothing",
        &[
            (8, vec![not_compacted("Error: No messages to compact")]),
            (21, vec![started("g1-t2", true), compaction("g1-t2", 1)]),
            (24, vec![closed("g1-t2/compaction-1", Done)]),
            (27, vec![completed("g1-t2")]),
            (33, vec![started("g1-t3", true), compaction("g1-t3", 2)]),
            (34, vec![closed("g1-t3/compaction-2", Failed)]),
            (
                37,
                vec![ended("g1-t3", failed("Not enough messages to compact."))],
            ),
        ],
    );

    let stopped = check(
        "cmp_interrupt",
        &[
            (15, vec![closed("g1-t2/compaction-1", Stopped)]),
            (18, vec![ended("g1-t2", TurnEnd::Interrupted)]),
        ],
    );
    let next = "ecd7a359-cf47-4da3-9705-cd5000a2cf74";
    let wanted = [
        Event::Accepted {
            instruction: next.into(),
        },
        started("g1-t3", false),
    ];
    assert_eq!(told(&stopped, 22), wanted);

    check(
        "cmp_auto_env",
        &[
            (21, vec![compaction("g1-t3", 1)]),
            (23, vec![closed("g1-t3/compaction-1", Done)]),
            (26, vec![completed("g1-t3")]),
        ],
    );

    let output = check(
        "int_ctl_output",
        &[(25, vec![ended("g1-t1", TurnEnd::Interrupted)])],
    );
    let [Event::Item(update)] = &told(&output, 20)[..] else {
        panic!("{:?}", output.at(20));
    };
    assert_eq!((update.key.as_str(), update.open), ("g1-t1/1:0", false));
    let ChatItemBody::Answer { text, .. } = &update.body else {
        panic!("{update:?}");
    };
    assert!(text.starts_with("long answer chunk0 "), "{text}");

    check(
        "int_ctl_command",
        &[
            (20, vec![]),
            (21, vec![closed("g1-t1/toolu_1_0", Stopped)]),
            (23, vec![ended("g1-t1", TurnEnd::Interrupted)]),
            (24, vec![]),
        ],
    );

    let second = "b2b1804b-d36e-4c89-909b-0eca538e27ac";
    let queued = check(
        "q_interrupt_cancel",
        &[
            (
                10,
                vec![Event::Returned {
                    instruction: second.into(),
                }],
            ),
            (11, vec![]),
            (15, vec![ended("g1-t1", TurnEnd::Interrupted)]),
            (16, vec![]),
        ],
    );
    assert!(
        matches!(&told(&queued, 13)[..], [Event::Item(update)] if !update.open
            && matches!(update.body, ChatItemBody::Answer { .. })),
        "{:?}",
        queued.at(13)
    );
}

/// The stop is the only line a stopped card makes; the tool withdraws the card itself.
#[test]
fn a_stop_with_an_open_card_writes_only_the_stop() {
    let played = replay("int_ctl_perm", None, &Play::default());
    let written: Vec<&Value> = (played.writes.iter())
        .filter(|(line, _)| (17..=24).contains(line))
        .map(|(_, sent)| &sent["request"])
        // The questions after the turn are not of the stop.
        .filter(|request| {
            request["subtype"] != "get_context_usage" && request["subtype"] != "initialize"
        })
        .collect();
    assert_eq!(
        written,
        [&json!({"subtype": "interrupt", "cancel_queued": true})]
    );
}

fn system(subtype: &str, mut more: Value) -> Value {
    more["type"] = json!("system");
    more["subtype"] = json!(subtype);
    more["session_id"] = json!(ID);
    more
}

fn status(more: Value) -> Value {
    system("status", more)
}

fn compacting() -> Value {
    status(json!({"status": "compacting"}))
}

fn compact_failed(error: &str) -> Value {
    status(json!({"status": null, "compact_result": "failed", "compact_error": error}))
}

fn requesting() -> Value {
    status(json!({"status": "requesting"}))
}

fn life(id: &str, state: &str) -> Value {
    json!({"type": "command_lifecycle", "command_uuid": id, "state": state, "session_id": ID})
}

fn result(text: Option<&str>) -> Value {
    let mut line = json!({"type": "result", "subtype": "success", "is_error": false,
        "session_id": ID});
    if let Some(text) = text {
        line["result"] = json!(text);
    }
    line
}

fn said(uuid: &str, content: Value) -> Value {
    json!({"type": "assistant", "session_id": ID, "parent_tool_use_id": null, "uuid": uuid,
        "message": {"id": "msg_1", "model": "claude-opus-5-6", "content": content}})
}

/// The id of the compaction the adapter wrote last.
fn asked(drive: &Drive) -> String {
    let line = drive.sent.iter().rev().find(|line| line["type"] == "user");
    let uuid = line.expect("a compaction")["uuid"].as_str();
    uuid.expect("a uuid").into()
}

/// Opened, with a compaction written.
fn asked_to_compact() -> (Drive, String) {
    let mut drive = Drive::opened(open_of("/w"));
    drive.command(Command::Compact);
    let id = asked(&drive);
    (drive, id)
}

/// Opened, compacting by our request in the quiet turn `g1-t1`.
fn in_compaction() -> (Drive, String) {
    let (mut drive, id) = asked_to_compact();
    drive.line(&life(&id, "started"));
    drive.line(&compacting());
    (drive, id)
}

fn stop(turn: &str) -> Command {
    Command::Interrupt { turn: turn.into() }
}

#[test]
fn a_compaction_has_an_id_of_its_own() {
    let mut open = open_of("/w");
    open.generation = 3;
    let mut drive = Drive::opened(open);
    drive.command(Command::Compact);
    let first = asked(&drive);
    let step = drive.command(Command::Compact);
    let line: Value = serde_json::from_slice(&step.writes[0].bytes).expect("JSON");
    assert_eq!(line["uuid"], "00000003-c0de-4000-8000-000000000002");
    assert_eq!(line["priority"], "later");
    assert_eq!(line["message"]["content"][0]["text"], "/compact");
    for id in [first, asked(&drive)] {
        drive.line(&life(&id, "queued"));
        drive.line(&life(&id, "started"));
        drive.line(&compacting());
        drive.line(&system("compact_boundary", json!({})));
        drive.line(&result(None));
        drive.line(&life(&id, "completed"));
    }
    let events = format!("{:?}", drive.events);
    assert!(!events.contains("-c0de-"), "{events}");
}

#[test]
fn a_compaction_is_one_item() {
    let (mut drive, id) = asked_to_compact();
    assert_eq!(drive.line(&life(&id, "started")).events, []);
    // While it is held, nothing the model does starts a turn.
    assert_eq!(drive.line(&requesting()).events, []);
    let step = drive.line(&compacting());
    assert_eq!(
        step.events,
        [started("g1-t1", true), compaction("g1-t1", 1)]
    );
    let again = status(json!({"status": "compacting", "compact_output_chars": 40}));
    assert_eq!(drive.line(&again).events, []);
}

#[test]
fn a_compaction_that_did_not_start_says_so() {
    let mut drive = Drive::opened(open_of("/w"));
    let step = drive.unconfirmed(Input::Do(Command::Compact));
    let lost = drive.unconfirmed(Input::NotWritten(step.writes[0].id));
    assert_eq!(lost.events, [not_compacted("")]);
    assert_eq!(drive.line(&result(Some("x"))).events, []);

    let (mut drive, id) = asked_to_compact();
    assert_eq!(drive.line(&life(&id, "queued")).events, []);
    let cancelled = drive.line(&life(&id, "cancelled"));
    assert_eq!(cancelled.events, [not_compacted("")]);
    assert_eq!(drive.line(&result(Some("x"))).events, []);

    let (mut drive, id) = asked_to_compact();
    drive.line(&life(&id, "started"));
    assert_eq!(drive.line(&result(None)).events, [not_compacted("")]);
    assert_eq!(drive.line(&life(&id, "completed")).events, []);

    let (mut drive, id) = asked_to_compact();
    let only = drive.line(&life(&id, "completed"));
    assert_eq!(
        only.events,
        [started("g1-t1", true), ended("g1-t1", TurnEnd::Quiet)]
    );

    let other = json!({"type": "system", "subtype": "status", "session_id": "other"});
    let (mut drive, id) = asked_to_compact();
    drive.line(&life(&id, "queued"));
    let left = drive.line(&other);
    let failures = (left.events.iter()).filter(|e| **e == not_compacted(""));
    assert_eq!(failures.count(), 1, "{:?}", left.events);
    assert_eq!(left.process, Some(ProcessStep::Terminate));
    drive.input(Input::Wake);

    let (mut drive, id) = asked_to_compact();
    drive.line(&life(&id, "started"));
    let left = drive.line(&other);
    let message = "도구가 다른 대화로 넘어가서 멈췄습니다.";
    assert_eq!(
        left.events,
        [started("g1-t1", true), ended("g1-t1", failed(message))]
    );
    drive.input(Input::Wake);
}

#[test]
fn old_messages_are_not_told_again() {
    let (mut drive, _) = in_compaction();
    let boundary = system(
        "compact_boundary",
        json!({"compact_metadata": {"preserved_messages": {"all_uuids": ["kept-1", "kept-2"]}}}),
    );
    drive.line(&boundary);
    let content = json!([{"type": "text", "text": "again"},
        {"type": "tool_use", "id": "toolu_9", "name": "Bash", "input": {"command": "ls"}}]);
    assert_eq!(drive.line(&said("kept-1", content.clone())).events, []);
    let user = json!({"type": "user", "session_id": ID, "parent_tool_use_id": null,
        "uuid": "kept-2", "message": {"role": "user",
        "content": [{"type": "tool_result", "tool_use_id": "toolu_1", "content": "done"}]}});
    // A call of this turn is open and an old result of the same id does not end it.
    let call = json!([{"type": "tool_use", "id": "toolu_1", "name": "Bash",
        "input": {"command": "ls"}}]);
    drive.line(&said("new-1", call));
    assert_eq!(drive.line(&user).events, []);
    let fresh = drive.line(&said("new-2", content));
    let items = (fresh.events.iter()).filter(|e| matches!(e, Event::Item(_)));
    assert_eq!(items.count(), 2, "{:?}", fresh.events);
    drive.line(&result(None));
    let saved = drive.adapter.save().state;
    assert!(!saved.contains("kept-"), "{saved}");
}

#[test]
fn a_compaction_the_user_typed_is_an_instruction() {
    let mut drive = Drive::opened(open_of("/w"));
    drive.command(Command::Instruct {
        id: "i".into(),
        content: ChatContent::Command {
            name: "compact".into(),
            args: String::new(),
        },
        settings: ChosenSettings::default(),
        images: vec![],
    });
    let accepted = Event::Accepted {
        instruction: "i".into(),
    };
    assert_eq!(drive.line(&life("i", "started")).events, [accepted]);
    let step = drive.line(&compacting());
    assert_eq!(
        step.events,
        [started("g1-t1", false), compaction("g1-t1", 1)]
    );
    drive.line(&compact_failed("too short"));
    let step = drive.line(&result(None));
    assert_eq!(step.events, [ended("g1-t1", failed("too short"))]);
}

#[test]
fn a_stop_is_for_its_own_turn() {
    let mut drive = Drive::opened(open_of("/w"));
    let step = drive.command(stop("g1-t1"));
    assert_eq!(
        (step.events, step.writes),
        (vec![not_stopped("g1-t1")], vec![])
    );
    drive.line(&requesting());
    drive.line(&result(None));
    drive.line(&requesting());
    let step = drive.command(stop("g1-t1"));
    assert_eq!(
        (step.events, step.writes),
        (vec![not_stopped("g1-t1")], vec![])
    );
}

#[test]
fn a_stop_that_failed_stops_nothing() {
    for lost in [false, true] {
        let (mut drive, _) = in_compaction();
        let step = drive.unconfirmed(Input::Do(stop("g1-t1")));
        let failure = if lost {
            drive.unconfirmed(Input::NotWritten(step.writes[0].id))
        } else {
            drive.input(Input::Wrote(step.writes[0].id));
            drive.error("interrupt", "no")
        };
        assert_eq!(failure.events, [not_stopped("g1-t1")], "{lost}");
        let step = drive.line(&compact_failed("boom"));
        assert_eq!(
            step.events,
            [closed("g1-t1/compaction-1", ItemStatus::Failed)]
        );
        let step = drive.line(&result(None));
        assert_eq!(step.events[..1], [ended("g1-t1", failed("boom"))]);
    }
}

/// The card stays open until the tool withdraws it; only a refusal may still go out.
#[test]
fn nothing_is_allowed_after_a_stop() {
    let asks = |id: &str| {
        json!({"type": "control_request", "request_id": id, "request":
            {"subtype": "can_use_tool", "tool_name": "Bash", "input": {"command": "ls"}}})
    };
    let answer = |id: &str, choice| Command::Answer {
        request: format!("g1-{id}"),
        answer: ChatAnswer::Choice { choice },
    };
    let failure = |id: &str| Event::AnswerFailed {
        request: format!("g1-{id}"),
    };
    let mut drive = Drive::opened(open_of("/w"));
    drive.line(&requesting());
    for id in ["a", "b", "c"] {
        drive.line(&asks(id));
    }
    let refused = drive.command(answer("a", ChatChoice::RefuseAndStop));
    assert_eq!(refused.writes.len(), 1);
    let late = drive.command(answer("b", ChatChoice::AllowOnce));
    assert_eq!((late.events, late.writes), (vec![failure("b")], vec![]));
    let refused = drive.command(answer("b", ChatChoice::Refuse));
    assert_eq!(refused.writes.len(), 1);
    // A stop that failed stops nothing.
    drive.error("interrupt", "no");
    let allowed = drive.command(answer("c", ChatChoice::AllowOnce));
    assert_eq!(allowed.writes.len(), 1);
    // Neither does one that never reached the tool.
    drive.line(&asks("d"));
    drive.line(&asks("e"));
    let step = drive.unconfirmed(Input::Do(answer("d", ChatChoice::RefuseAndStop)));
    drive.unconfirmed(Input::NotWritten(step.writes[0].id));
    let allowed = drive.command(answer("e", ChatChoice::AllowOnce));
    assert_eq!(allowed.writes.len(), 1);
}
