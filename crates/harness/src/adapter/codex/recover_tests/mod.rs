//! Interrupt, compaction, what runs on after a turn, and writes that do not arrive. Reopening and
//! lost lines are in `reopen.rs` and `lost.rs`.

mod gap;
mod lost;
mod reopen;

use super::open_tests::{Drive, hi, open_of};
use super::replay::{Play, Replay, replay};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};

pub(super) fn played(name: &str) -> Replay {
    replay(name, &Play::default())
}

pub(super) fn notice(method: &str, mut params: Value) -> Value {
    params["threadId"] = json!("t-1");
    json!({"method": method, "params": params})
}

pub(super) fn instruct(drive: &mut Drive, id: &str) -> Step {
    drive.command(Command::Instruct {
        id: id.into(),
        content: hi(),
        settings: ChosenSettings::default(),
        images: vec![],
    })
}

pub(super) fn started(turn: &str) -> Value {
    notice("turn/started", json!({"turn": {"id": turn}}))
}

pub(super) fn completed(turn: &str, status: &str) -> Value {
    notice(
        "turn/completed",
        json!({"turn": {"id": turn, "status": status}}),
    )
}

pub(super) fn item(method: &str, turn: &str, item: Value) -> Value {
    notice(method, json!({"turnId": turn, "item": item}))
}

fn command_item(turn: &str, id: &str, process: &str) -> Value {
    item(
        "item/started",
        turn,
        json!({"type": "commandExecution", "id": id, "processId": process, "command": "sleep",
            "status": "inProgress"}),
    )
}

/// An open conversation with the turn `u-1` running.
pub(super) fn running() -> Drive {
    let mut drive = Drive::opened(open_of("/w"));
    instruct(&mut drive, "i-1");
    drive.line(&started("u-1"));
    drive
}

fn listed(entries: &[(&str, &str, &str)]) -> Value {
    let data: Vec<Value> = entries
        .iter()
        .map(|(item, process, command)| {
            json!({"itemId": item, "processId": process, "command": command, "cwd": "/w"})
        })
        .collect();
    json!({"data": data, "nextCursor": null})
}

fn work(id: &str, command: &str, turn: &str) -> ChatWork {
    ChatWork {
        can_cancel: None,
        subagent: false,
        id: id.into(),
        command: command.into(),
        turn: Some(turn.into()),
        process: true,
    }
}

fn closed(key: &str) -> Event {
    Event::Closed {
        key: key.into(),
        status: ItemStatus::Stopped,
    }
}

fn ended(turn: &str, end: TurnEnd) -> Event {
    Event::TurnEnded {
        turn: turn.into(),
        end,
    }
}

fn writes(replay: &Replay, line: usize) -> Vec<&Value> {
    let writes = replay.writes.iter();
    writes
        .filter(|(at, _)| *at == line)
        .map(|(_, sent)| sent)
        .collect()
}

fn item_status(events: &[Event]) -> Vec<(&'static str, ItemStatus)> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::Item(update) => match &update.body {
                ChatItemBody::Command { status, .. } => Some(("command", *status)),
                ChatItemBody::Compaction { status } => Some(("compaction", *status)),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

#[test]
fn the_recorded_interrupt_of_a_command_ends_that_command() {
    let replay = played("04-interrupt-command");
    let turn = "01a2a2aa-bdcd-7032-bdec-6f5c1e2cab37";
    assert!(replay.at(20).contains(&ended(turn, TurnEnd::Interrupted)));
    assert!(!replay.at(20).contains(&closed(&format!("{turn}/c1"))));
    assert_eq!(
        writes(&replay, 20)[0]["method"],
        "thread/backgroundTerminals/list"
    );
    let terminate = writes(&replay, 22);
    assert_eq!(
        terminate[0]["method"],
        "thread/backgroundTerminals/terminate"
    );
    assert_eq!(terminate[0]["params"]["processId"], "20807");
}

#[test]
fn the_recorded_interrupt_of_an_approval_refuses_it() {
    let replay = played("04-interrupt-approval");
    assert_eq!(
        item_status(replay.at(21)),
        [("command", ItemStatus::Refused)]
    );
    assert!(matches!(
        replay.at(26),
        [
            ..,
            Event::TurnEnded {
                end: TurnEnd::Interrupted,
                ..
            }
        ]
    ));
    assert!(matches!(replay.at(27), [Event::RequestClosed { .. }]));
    assert!(replay.at(28).is_empty() && writes(&replay, 28).is_empty());
}

#[test]
fn the_recorded_server_that_runs_on_is_work() {
    let replay = played("11-background-danger-full-access");
    assert!(matches!(
        replay.at(34),
        [
            ..,
            Event::TurnEnded {
                end: TurnEnd::Completed,
                ..
            }
        ]
    ));
    assert_eq!(
        writes(&replay, 34)[0]["method"],
        "thread/backgroundTerminals/list"
    );
    let [Event::Work(Some(told))] = replay.at(36) else {
        panic!("{:?}", replay.at(36));
    };
    assert_eq!(told.len(), 1);
    assert!(told[0].process && told[0].command.starts_with("cat > srv.py"));
    assert_eq!(told[0].id, "84506");
    assert_eq!(
        item_status(replay.at(57)),
        [("command", ItemStatus::Failed)]
    );
    assert!(replay.at(57).contains(&Event::Work(Some(Vec::new()))));
}

#[test]
fn the_recorded_compactions_are_quiet_turns() {
    let replay = played("09-tokens-and-compaction");
    assert!(matches!(
        replay.at(41),
        [Event::TurnStarted {
            by: TurnBy::User,
            quiet: true,
            ..
        }]
    ));
    assert_eq!(
        item_status(replay.at(42)),
        [("compaction", ItemStatus::Running)]
    );
    for (line, used) in [(43, 2010), (45, 3040), (47, 6696)] {
        assert!(
            replay.at(line).iter().any(|event| matches!(event,
                Event::Context { used: Some(said), .. } if *said == used)),
            "{line}: {:?}",
            replay.at(line)
        );
    }
    assert_eq!(
        item_status(replay.at(49)),
        [("compaction", ItemStatus::Done)]
    );
    assert!(matches!(replay.at(51), [Event::TurnEnded { .. }]));
    for line in [99, 103] {
        assert!(matches!(replay.at(line), [Event::Refused { .. }]), "{line}");
    }
    assert!(matches!(
        replay.at(123),
        [
            Event::Closed {
                status: ItemStatus::Stopped,
                ..
            },
            Event::TurnEnded {
                end: TurnEnd::Interrupted,
                ..
            }
        ]
    ));
}

#[test]
fn the_recorded_change_of_settings_is_reported() {
    let replay = played("08-settings");
    assert!(replay.at(36).iter().any(|event| matches!(event,
        Event::Reported(said) if said.model.as_deref() == Some("gpt-5.6-sol")
            && said.effort.as_deref() == Some("high"))));
    assert_eq!(
        item_status(replay.at(40)),
        [("compaction", ItemStatus::Running)]
    );
    let accepted = Event::Accepted {
        instruction: "line-35".into(),
    };
    assert!(replay.at(48).contains(&accepted));
}

#[test]
fn an_interrupt_that_fails_is_said() {
    let mut drive = running();
    let interrupt = Command::Interrupt { turn: "u-1".into() };
    drive.command(interrupt.clone());
    let sent = drive.asked("turn/interrupt")["params"].clone();
    assert_eq!(sent, json!({"threadId": "t-1", "turnId": "u-1"}));
    let failed = Event::InterruptFailed { turn: "u-1".into() };
    let step = drive.error("turn/interrupt", "no active turn to interrupt");
    assert_eq!(step.events, std::slice::from_ref(&failed));

    drive.command(interrupt.clone());
    let id = drive.asked("turn/interrupt")["id"].clone();
    // It answers `{}`.
    let step = drive.line(&json!({"id": id, "result": {}}));
    assert!(step.events.is_empty() && step.writes.is_empty());

    let step = drive.unconfirmed(Input::Do(interrupt));
    let step = drive.unconfirmed(Input::NotWritten(step.writes[0].id));
    assert_eq!(step.events, [failed]);
    assert!(step.writes.is_empty());
}

#[test]
fn a_compaction_that_fails_is_said_and_the_next_turn_is_not_one() {
    let failed = |events: &[Event]| matches!(events, [Event::CompactFailed { .. }]);
    let mut drive = Drive::opened(open_of("/w"));
    drive.command(Command::Compact);
    assert_eq!(
        drive.asked("thread/compact/start")["params"],
        json!({"threadId": "t-1"})
    );
    let step = drive.error("thread/compact/start", "not now");
    assert!(failed(&step.events), "{step:?}");

    let step = drive.unconfirmed(Input::Do(Command::Compact));
    let step = drive.unconfirmed(Input::NotWritten(step.writes[0].id));
    assert!(failed(&step.events), "{step:?}");

    let step = drive.line(&started("u-1"));
    assert!(matches!(
        step.events[..],
        [Event::TurnStarted {
            by: TurnBy::Tool,
            quiet: false,
            ..
        }]
    ));
}

#[test]
fn an_instruction_or_answer_that_does_not_arrive_comes_back() {
    let mut drive = Drive::opened(open_of("/w"));
    let step = drive.unconfirmed(Input::Do(Command::Instruct {
        id: "i-1".into(),
        content: hi(),
        settings: ChosenSettings::default(),
        images: vec![],
    }));
    let step = drive.unconfirmed(Input::NotWritten(step.writes[0].id));
    let back = Event::Returned {
        instruction: "i-1".into(),
    };
    assert_eq!(step.events, [back]);

    let mut drive = running();
    drive.line(&json!({"id": 7, "method": "item/commandExecution/requestApproval",
        "params": {"threadId": "t-1", "turnId": "u-1", "itemId": "c", "command": "ls", "cwd": "/w"}}));
    let step = drive.unconfirmed(Input::Do(Command::Answer {
        request: "g1-7".into(),
        answer: ChatAnswer::Choice {
            choice: ChatChoice::Refuse,
        },
    }));
    let step = drive.unconfirmed(Input::NotWritten(step.writes[0].id));
    let failed = Event::AnswerFailed {
        request: "g1-7".into(),
    };
    assert_eq!(step.events.first(), Some(&failed));
}

#[test]
fn what_an_interrupted_turn_started_is_ended_and_the_rest_is_work() {
    let mut drive = running();
    drive.line(&command_item("u-1", "old", "p1"));
    drive.line(&completed("u-1", "completed"));
    let step = drive.reply(
        "thread/backgroundTerminals/list",
        listed(&[("old", "p1", "rm\u{202e}x")]),
    );
    let kept = work("p1", "rm\\u{202e}x", "u-1");
    assert_eq!(step.events, [Event::Work(Some(vec![kept.clone()]))]);

    instruct(&mut drive, "i-2");
    drive.line(&started("u-2"));
    drive.line(&command_item("u-2", "new", "p2"));
    drive.line(&command_item("u-2", "gone", "p3"));
    drive.line(&completed("u-2", "interrupted"));
    let step = drive.reply(
        "thread/backgroundTerminals/list",
        listed(&[("old", "p1", "rm\u{202e}x"), ("new", "p2", "sleep")]),
    );
    assert_eq!(
        step.events,
        [closed("u-2/gone"), Event::Work(Some(vec![kept.clone()]))]
    );
    let sent = drive.asked("thread/backgroundTerminals/terminate");
    assert_eq!(
        sent["params"],
        json!({"threadId": "t-1", "processId": "p2"})
    );
    assert_eq!(
        drive
            .sent
            .iter()
            .filter(|line| line["method"] == "thread/backgroundTerminals/terminate")
            .count(),
        1
    );
    // It could not be ended, so it is work like the rest.
    let step = drive.reply(
        "thread/backgroundTerminals/terminate",
        json!({"terminated": false}),
    );
    let stayed = work("p2", "sleep", "u-2");
    assert_eq!(step.events, [Event::Work(Some(vec![kept, stayed]))]);

    drive.command(Command::EndWork { work: "p1".into() });
    let sent = drive.asked("thread/backgroundTerminals/terminate");
    assert_eq!(sent["params"]["processId"], "p1");
}

#[test]
fn a_command_without_a_process_is_never_ended_by_its_item_id() {
    let mut drive = running();
    drive.line(&command_item("u-1", "c1", "p1"));
    drive.line(&completed("u-1", "completed"));
    drive.reply(
        "thread/backgroundTerminals/list",
        listed(&[("c1", "p1", "one")]),
    );
    instruct(&mut drive, "i-2");
    drive.line(&started("u-2"));
    drive.line(&item(
        "item/started",
        "u-2",
        json!({"type": "commandExecution", "id": "c1", "command": "two", "status": "inProgress"}),
    ));
    drive.line(&completed("u-2", "interrupted"));
    drive.reply(
        "thread/backgroundTerminals/list",
        listed(&[("c1", "p1", "one")]),
    );
    let ended = drive.sent.iter();
    let mut ended = ended.filter(|line| line["method"] == "thread/backgroundTerminals/terminate");
    assert!(ended.next().is_none(), "{:?}", drive.sent);
}

#[test]
fn without_the_list_of_work_every_command_is_closed() {
    let mut drive = running();
    drive.line(&command_item("u-1", "c", "p1"));
    drive.line(&completed("u-1", "completed"));
    let step = drive.error("thread/backgroundTerminals/list", "no");
    assert_eq!(step.events, [closed("u-1/c"), Event::Work(None)]);
}

#[test]
fn the_list_of_work_is_read_to_its_end() {
    let mut drive = running();
    drive.line(&command_item("u-1", "a", "p1"));
    drive.line(&command_item("u-1", "b", "p2"));
    drive.line(&completed("u-1", "completed"));
    let mut first = listed(&[("a", "p1", "one")]);
    first["nextCursor"] = json!("more");
    let step = drive.reply("thread/backgroundTerminals/list", first);
    assert!(step.events.is_empty());
    let sent = drive.asked("thread/backgroundTerminals/list");
    assert_eq!(sent["params"]["cursor"], "more");
    let step = drive.reply(
        "thread/backgroundTerminals/list",
        listed(&[("b", "p2", "two")]),
    );
    let told = vec![work("p1", "one", "u-1"), work("p2", "two", "u-1")];
    assert_eq!(step.events, [Event::Work(Some(told))]);
}
