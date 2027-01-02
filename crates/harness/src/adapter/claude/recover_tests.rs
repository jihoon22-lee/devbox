//! Lines that are missing, and closing: on recorded traces and on lines made by hand.

use super::open_tests::{Drive, ID, initialized, open_of};
use super::replay::{Play, Replay, replay};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// What a line says of turns, instructions and requests.
pub(super) fn told(replay: &Replay, line: usize) -> Vec<Event> {
    let kept = |event: &&Event| match event {
        Event::Item(update) => matches!(update.body, ChatItemBody::Request(_)),
        Event::Tokens(_) | Event::Context { .. } | Event::Append { .. } => false,
        _ => true,
    };
    replay.at(line).iter().filter(kept).cloned().collect()
}

pub(super) fn check(name: &str, play: &Play<'_>, rows: &[(usize, Vec<Event>)]) -> Replay {
    let played = replay(name, None, play);
    for (line, wanted) in rows {
        assert_eq!(&told(&played, *line), wanted, "{name}:{line}");
    }
    played
}

/// The requests of ours written on a line, but for the question of the context.
fn wrote(replay: &Replay, line: usize) -> Vec<String> {
    let of_line = replay.writes.iter().filter(|(at, _)| *at == line);
    of_line
        .filter_map(|(_, sent)| sent["request"]["subtype"].as_str())
        .filter(|subtype| *subtype != "get_context_usage")
        .map(str::to_owned)
        .collect()
}

pub(super) fn started(turn: &str, by: TurnBy) -> Event {
    Event::TurnStarted {
        turn: turn.into(),
        by,
        quiet: false,
    }
}

pub(super) fn ended(turn: &str, end: TurnEnd) -> Event {
    Event::TurnEnded {
        turn: turn.into(),
        end,
    }
}

pub(super) fn accepted(id: &str) -> Event {
    Event::Accepted {
        instruction: id.into(),
    }
}

pub(super) fn returned(id: &str) -> Event {
    Event::Returned {
        instruction: id.into(),
    }
}

fn closed(key: &str, status: ItemStatus) -> Event {
    Event::Closed {
        key: key.into(),
        status,
    }
}

pub(super) fn losing(lose: &[usize]) -> Play<'_> {
    Play {
        lose,
        ..Play::default()
    }
}

fn closing(close: usize) -> Play<'static> {
    Play {
        close,
        ..Play::default()
    }
}

fn closes_at(line: usize) -> BTreeMap<usize, ProcessStep> {
    BTreeMap::from([(line, ProcessStep::CloseInput)])
}

#[test]
fn every_gap_gives_these_events() {
    let lost = losing(&[9]);
    let played = check("permio_init_after_reconnect", &lost, &[]);
    assert_eq!(wrote(&played, 9), ["initialize"]);
    let [Event::Item(card)] = &told(&played, 11)[..] else {
        panic!("{:?}", played.at(11));
    };
    let request = card.key.clone();
    assert_eq!(told(&played, 12), [Event::RequestClosed { request }]);
    assert!(
        matches!(played.at(14), [Event::Item(update)] if update.key == "g1-t1/toolu_1_0"
            && matches!(update.body, ChatItemBody::Command { status: ItemStatus::Done, .. })),
        "{:?}",
        played.at(14)
    );
    assert_eq!(told(&played, 16), [ended("g1-t1", TurnEnd::Completed)]);

    let second = "00000002-0000-4000-8000-000000000002";
    let work = vec![
        ChatWork {
            can_cancel: None,
            subagent: false,
            id: "bc8v47gjc".into(),
            command: "sleep 6; echo bg".into(),
            turn: Some("g1-t1".into()),
            process: true,
        },
        ChatWork {
            can_cancel: None,
            subagent: false,
            id: "cron:ec45631d".into(),
            command: "0 5 * * * · do it".into(),
            turn: None,
            process: false,
        },
    ];
    check(
        "e16_work",
        &losing(&[36]),
        &[
            // The schedules are in the answer to the question of the gap too.
            (
                39,
                vec![ended("g1-t1", TurnEnd::Quiet), Event::Work(Some(work))],
            ),
            (43, vec![accepted(second), started("g1-t2", TurnBy::User)]),
        ],
    );

    let played = check(
        "e52_bg_sub",
        &losing(&[29]),
        &[
            (32, vec![]),
            (
                45,
                vec![
                    closed("g1-t1/toolu_1_0", ItemStatus::Done),
                    ended("g1-t1", TurnEnd::Quiet),
                ],
            ),
            (48, vec![started("g1-t2", TurnBy::Tool)]),
        ],
    );
    assert_eq!(wrote(&played, 29), ["initialize"]);
    // The gap is asked about again, and once settled the schedules.
    assert_eq!(wrote(&played, 45), ["initialize", "initialize"]);

    let queued = "00000001-0000-4000-8000-000000000001";
    let played = check(
        "e33_interrupt_queued",
        &closing(6),
        &[
            (7, vec![returned(queued)]),
            (8, vec![]),
            (10, vec![returned("00000002-0000-4000-8000-000000000002")]),
        ],
    );
    assert_eq!(wrote(&played, 6), ["interrupt"]);
    assert_eq!(played.process, closes_at(8));

    let played = check(
        "int_ctl_command",
        &closing(19),
        &[
            (21, vec![closed("g1-t1/toolu_1_0", ItemStatus::Stopped)]),
            (23, vec![ended("g1-t1", TurnEnd::Interrupted)]),
        ],
    );
    assert_eq!(wrote(&played, 19), ["interrupt"]);
    assert_eq!(played.process, closes_at(23));

    let played = check("end_eof_idle", &closing(8), &[(8, vec![])]);
    assert_eq!(wrote(&played, 8), Vec::<String>::new());
    assert_eq!(played.process, closes_at(8));
}

pub(super) fn system(subtype: &str, mut more: Value) -> Value {
    more["type"] = json!("system");
    more["subtype"] = json!(subtype);
    more["session_id"] = json!(ID);
    more
}

pub(super) fn requesting(ids: &[&str]) -> Value {
    let status = json!({"status": "requesting", "user_message_uuids": ids});
    system("status", status)
}

pub(super) fn streamed(event: Value) -> Value {
    json!({"type": "stream_event", "session_id": ID, "parent_tool_use_id": null, "event": event})
}

pub(super) fn message_start() -> Value {
    streamed(json!({"type": "message_start", "message": {"id": "msg_1"}}))
}

pub(super) fn life(id: &str, state: &str) -> Value {
    json!({"type": "command_lifecycle", "command_uuid": id, "state": state, "session_id": ID})
}

pub(super) fn result() -> Value {
    json!({"type": "result", "subtype": "success", "is_error": false, "session_id": ID})
}

pub(super) fn asks(id: &str, tool: &str, input: Value) -> Value {
    json!({"type": "control_request", "request_id": id, "request":
        {"subtype": "can_use_tool", "tool_name": tool, "input": input}})
}

fn instruct(id: &str, content: ChatContent) -> Command {
    Command::Instruct {
        id: id.into(),
        content,
        settings: ChosenSettings::default(),
        images: vec![],
    }
}

pub(super) fn text(id: &str) -> Command {
    instruct(
        id,
        ChatContent::Text {
            text: "hi".into(),
            images: vec![],
        },
    )
}

fn slash(id: &str) -> Command {
    let content = ChatContent::Command {
        name: "cost".into(),
        args: String::new(),
    };
    instruct(id, content)
}

pub(super) fn answer(id: &str, choice: ChatChoice) -> Command {
    Command::Answer {
        request: format!("g1-{id}"),
        answer: ChatAnswer::Choice { choice },
    }
}

pub(super) fn opened() -> Drive {
    Drive::opened(open_of("/w"))
}

/// The id of the last request of `subtype` written.
pub(super) fn last(drive: &Drive, subtype: &str) -> String {
    let mut sent = drive.sent.iter().rev();
    let line = sent.find(|line| line["request"]["subtype"] == subtype);
    let id = line.expect("a request")["request_id"].as_str();
    id.expect("an id").into()
}

/// The answer to the question after a gap, `id` naming which.
pub(super) fn what_is_so(id: &str, state: &str, background: u64, waiting: &[Value]) -> Value {
    let mut body = initialized();
    body["session_state"] = json!(state);
    body["work_in_flight"] = json!({"background_tasks": background, "session_cron_list": []});
    json!({"type": "control_response", "response": {"subtype": "success", "request_id": id,
        "response": body, "pending_permission_requests": waiting}})
}

pub(super) fn settle(drive: &mut Drive, state: &str, waiting: &[Value]) -> Step {
    let id = last(drive, "initialize");
    drive.line(&what_is_so(&id, state, 0, waiting))
}

pub(super) fn subtypes(step: &Step) -> Vec<String> {
    let lines = step.writes.iter().map(|write| {
        let line: Value = serde_json::from_slice(&write.bytes).expect("JSON");
        line["request"]["subtype"]
            .as_str()
            .unwrap_or("-")
            .to_owned()
    });
    lines.collect()
}

#[test]
fn nothing_is_settled_before_the_answer() {
    let too_long = |stream| Input::TooLong { stream };
    for gap in [Input::Lost, too_long(Stream::Out)] {
        let mut drive = opened();
        drive.line(&requesting(&[]));
        let step = drive.input(gap);
        assert_eq!(step.events, []);
        assert_eq!(subtypes(&step), ["initialize"]);
        let id = last(&drive, "initialize");
        let failed = json!({"type": "control_response", "response":
            {"subtype": "error", "request_id": id, "error": "no"}});
        assert_eq!(drive.line(&failed), Step::default());
    }
    let mut drive = opened();
    assert_eq!(drive.input(too_long(Stream::Err)), Step::default());
    let mut drive = Drive::new(open_of("/w"));
    assert_eq!(drive.input(Input::Lost), Step::default());
}

#[test]
fn idle_ends_what_was_open() {
    let gap = |drive: &mut Drive| {
        drive.input(Input::Lost);
        let step = settle(drive, "idle", &[]);
        let kept = |event: &Event| !matches!(event, Event::Item(_) | Event::Closed { .. });
        step.events.into_iter().filter(kept).collect::<Vec<_>>()
    };

    let mut drive = opened();
    drive.line(&requesting(&[]));
    assert_eq!(gap(&mut drive), [ended("g1-t1", TurnEnd::Quiet)]);

    let mut drive = opened();
    drive.line(&requesting(&[]));
    drive.command(Command::Interrupt {
        turn: "g1-t1".into(),
    });
    assert_eq!(gap(&mut drive), [ended("g1-t1", TurnEnd::Interrupted)]);

    let mut drive = opened();
    drive.command(slash("c"));
    drive.line(&life("c", "started"));
    let finished = Event::Finished {
        instruction: "c".into(),
    };
    assert_eq!(gap(&mut drive), [finished]);

    let mut drive = opened();
    drive.command(Command::Compact);
    let id = drive.sent.last().expect("a line")["uuid"].clone();
    drive.line(&life(id.as_str().expect("an id"), "started"));
    let quiet = Event::TurnStarted {
        turn: "g1-t1".into(),
        by: TurnBy::User,
        quiet: true,
    };
    assert_eq!(gap(&mut drive), [quiet, ended("g1-t1", TurnEnd::Quiet)]);

    for state in [None, Some("queued")] {
        let mut drive = opened();
        drive.command(text("i"));
        if let Some(state) = state {
            drive.line(&life("i", state));
        }
        assert_eq!(gap(&mut drive), []);
        let step = drive.line(&life("i", "started"));
        assert_eq!(step.events, [accepted("i"), started("g1-t1", TurnBy::User)]);
        drive.line(&result());
    }
}

#[test]
fn running_is_not_a_turn() {
    for instructed in [false, true] {
        let mut drive = opened();
        if instructed {
            drive.command(text("i"));
        }
        drive.input(Input::Lost);
        assert_eq!(settle(&mut drive, "running", &[]).events, []);
        let step = drive.line(&requesting(&[]));
        assert_eq!(step.events, [started("g1-t1", TurnBy::Tool)]);
        drive.line(&result());
        if instructed {
            drive.line(&life("i", "started"));
            drive.line(&result());
        }
    }

    let mut drive = opened();
    drive.command(text("i"));
    drive.input(Input::Lost);
    settle(&mut drive, "running", &[]);
    let step = drive.line(&message_start());
    assert_eq!(step.events, [started("g1-t1", TurnBy::User)]);
    assert_eq!(drive.line(&requesting(&["i"])).events, [accepted("i")]);

    let mut drive = opened();
    drive.line(&requesting(&[]));
    drive.input(Input::Lost);
    let id = last(&drive, "initialize");
    assert_eq!(drive.line(&what_is_so(&id, "running", 1, &[])).events, []);
    let ask_again = |drive: &mut Drive| {
        let done = system("task_notification", json!({"task_id": "t"}));
        let step = drive.line(&done);
        assert_eq!(subtypes(&step), ["initialize"]);
        let id = last(drive, "initialize");
        drive.line(&what_is_so(&id, "requires_action", 1, &[]));
    };
    ask_again(&mut drive);
    drive.command(Command::Interrupt {
        turn: "g1-t1".into(),
    });
    let step = drive.reply("interrupt", json!({}));
    assert_eq!(subtypes(&step), ["initialize"]);
    ask_again(&mut drive);
    drive.line(&streamed(json!({"type": "message_stop"})));
    let done = system("task_notification", json!({"task_id": "t"}));
    assert_eq!(drive.line(&done).writes, []);
}

#[test]
fn a_plan_after_a_gap_names_no_permission() {
    let mut drive = opened();
    drive.line(&requesting(&[]));
    drive.input(Input::Lost);
    let step = drive.line(&asks("p", "ExitPlanMode", json!({"plan": "do it"})));
    let said = format!("{:?}", step.events);
    assert!(said.contains("계획 전에 쓰던 것입니다."), "{said}");
}

#[test]
fn a_missed_request_is_opened_and_a_gone_one_closed() {
    let bash = |id: &str| asks(id, "Bash", json!({"command": "ls"}));
    let gone = |id: &str| Event::RequestClosed {
        request: format!("g1-{id}"),
    };

    let mut drive = opened();
    drive.line(&requesting(&[]));
    drive.line(&bash("a"));
    drive.input(Input::Lost);
    let step = settle(&mut drive, "requires_action", &[bash("b")]);
    let [closed, Event::Item(card)] = &step.events[..] else {
        panic!("{:?}", step.events);
    };
    assert_eq!((closed, card.key.as_str()), (&gone("a"), "g1-b"));

    // Answered and closed after the question: the tool had read the question first.
    let mut drive = opened();
    drive.line(&requesting(&[]));
    drive.line(&bash("a"));
    drive.input(Input::Lost);
    drive.command(answer("a", ChatChoice::Refuse));
    let step = settle(&mut drive, "requires_action", &[bash("a")]);
    assert_eq!((step.events, step.writes), (vec![], vec![]));

    let mut drive = opened();
    drive.line(&requesting(&[]));
    drive.line(&bash("a"));
    let answered = drive.unconfirmed(Input::Do(answer("a", ChatChoice::Refuse)));
    drive.input(Input::Lost);
    let step = settle(&mut drive, "running", &[]);
    assert_eq!(step.events, [gone("a")]);
    let late = drive.input(Input::Wrote(answered.writes[0].id));
    assert_eq!(late.events, []);
}

#[test]
fn the_questions_after_a_turn_are_asked_again() {
    let mut drive = opened();
    drive.line(&requesting(&[]));
    drive.line(&result());
    let first = last(&drive, "get_context_usage");
    drive.input(Input::Lost);
    drive.line(&requesting(&[]));
    let step = drive.line(&result());
    assert_eq!(subtypes(&step), ["get_context_usage", "initialize"]);
    let late = json!({"type": "control_response", "response": {"subtype": "success",
        "request_id": first, "response": {"totalTokens": 1, "maxTokens": 2}}});
    assert_eq!(drive.line(&late).events, []);
}

#[test]
fn what_runs_is_stopped_before_the_tool_is_closed() {
    let mut drive = opened();
    let step = drive.input(Input::Close);
    assert_eq!(step.process, Some(ProcessStep::CloseInput));
    assert_eq!(step.writes, []);
    assert_eq!(drive.input(Input::Close).process, None);

    let mut drive = Drive::new(open_of("/w"));
    let step = drive.input(Input::Close);
    assert_eq!(step.process, Some(ProcessStep::CloseInput));

    type Busy = fn(&mut Drive);
    let turn: Busy = |drive| {
        drive.line(&requesting(&[]));
    };
    let request: Busy = |drive| {
        let mut line = asks("a", "Bash", json!({"command": "ls"}));
        line["request"]["agent_id"] = json!("x");
        drive.line(&line);
    };
    let queued: Busy = |drive| {
        drive.command(text("i"));
        drive.line(&life("i", "queued"));
    };
    let held: Busy = |drive| {
        drive.command(slash("c"));
        drive.line(&life("c", "started"));
    };
    let cancel = json!({"type": "control_cancel_request", "request_id": "a"});
    let ends = [
        (turn, result()),
        (request, cancel),
        (queued, life("i", "cancelled")),
        (held, result()),
    ];
    for (row, (busy, end)) in ends.iter().enumerate() {
        for answer_first in [true, false] {
            let mut drive = opened();
            busy(&mut drive);
            let step = drive.input(Input::Close);
            assert_eq!(subtypes(&step), ["interrupt"], "{row}");
            assert_eq!(step.process, None, "{row}");
            let first = if answer_first {
                drive.reply("interrupt", json!({}))
            } else {
                drive.line(end)
            };
            assert_eq!(first.process, None, "{row} {answer_first}");
            let then = if answer_first {
                drive.line(end)
            } else {
                drive.error("interrupt", "no")
            };
            assert_eq!(then.process, Some(ProcessStep::CloseInput), "{row}");
            assert_eq!(drive.line(&life("z", "completed")).process, None, "{row}");
        }
    }
}

#[test]
fn after_a_close_nothing_new_goes_out() {
    let mut drive = opened();
    drive.line(&requesting(&[]));
    for id in ["a", "b"] {
        drive.line(&asks(id, "Bash", json!({"command": "ls"})));
    }
    drive.input(Input::Close);
    let steer = Command::Steer {
        id: "s".into(),
        turn: "g1-t1".into(),
        content: ChatContent::Text {
            text: "no".into(),
            images: vec![],
        },
    };
    let key = SettingKey::Effort;
    let set = Command::Set { key, value: None };
    let message = String::new();
    for (command, event) in [
        (text("i"), returned("i")),
        (steer, returned("s")),
        (set, Event::SettingRefused { key, message }),
        (
            Command::Compact,
            Event::CompactFailed {
                message: String::new(),
            },
        ),
    ] {
        let step = drive.command(command);
        assert_eq!((step.events, step.writes), (vec![event], vec![]));
    }
    // Closing stops the turn: a refusal still goes out, an allow does not.
    let step = drive.command(answer("a", ChatChoice::AllowOnce));
    let request = "g1-a".into();
    assert_eq!(step.events, [Event::AnswerFailed { request }]);
    assert_eq!(step.writes, []);
    let step = drive.command(answer("a", ChatChoice::Refuse));
    assert_eq!(step.writes.len(), 1);
}
