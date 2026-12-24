//! What is read back when lines are missing.

use super::*;

pub(super) const TURNS: &str = "thread/turns/list";
pub(super) const ITEMS: &str = "thread/items/list";
pub(super) const READ: &str = "thread/read";

pub(super) fn status(flags: &[&str]) -> Value {
    json!({"thread": {"id": "t-1", "status": {"type": "active", "activeFlags": flags}}})
}

pub(super) fn last(turn: &str, status: &str) -> Value {
    json!({"data": [{"id": turn, "status": status, "items": []}], "nextCursor": null})
}

pub(super) fn page(entries: &[(&str, Value)]) -> Value {
    let data: Vec<Value> = entries
        .iter()
        .map(|(turn, item)| json!({"turnId": turn, "item": item, "completedAtMs": 1}))
        .collect();
    json!({"data": data, "nextCursor": null})
}

pub(super) fn answer_item(text: &str) -> Value {
    json!({"type": "agentMessage", "id": "a", "text": text})
}

pub(super) fn said(client: &str) -> Value {
    json!({"type": "userMessage", "id": "m", "clientId": client, "content": []})
}

pub(super) fn ran(status: &str) -> Value {
    json!({"type": "commandExecution", "id": "c", "command": "ls", "status": status})
}

pub(super) fn answered(events: &[Event], text: &str) -> usize {
    let found = events.iter().filter(|event| {
        matches!(event, Event::Item(update)
            if matches!(&update.body, ChatItemBody::Answer { text: said, .. } if said == text))
    });
    found.count()
}

#[test]
fn a_lost_end_of_the_turn_is_read_back() {
    let mut drive = running();
    drive.line(&item("item/completed", "u-1", said("i-1")));
    drive.line(&command_item("u-1", "c", "p1"));
    let before = drive.sent.len();
    drive.input(Input::Lost);
    assert_eq!(
        drive.sent[before..]
            .iter()
            .map(|line| (line["method"].clone(), line["params"].clone()))
            .collect::<Vec<_>>(),
        [
            (
                json!(READ),
                json!({"threadId": "t-1", "includeTurns": false})
            ),
            (
                json!(TURNS),
                json!({"threadId": "t-1", "limit": 1, "sortDirection": "desc",
                    "itemsView": "notLoaded"})
            ),
        ]
    );
    drive.reply(READ, status(&[]));
    drive.reply(TURNS, last("u-1", "completed"));
    assert_eq!(
        drive.asked(ITEMS)["params"],
        json!({"threadId": "t-1", "turnId": "u-1", "limit": 100, "deferImages": true})
    );
    let step = drive.reply(
        ITEMS,
        page(&[
            ("u-1", said("i-1")),
            ("u-1", ran("completed")),
            ("u-1", answer_item("done")),
        ]),
    );
    assert_eq!(answered(&step.events, "done"), 1);
    assert_eq!(item_status(&step.events), [("command", ItemStatus::Done)]);
    assert_eq!(step.events.last(), Some(&ended("u-1", TurnEnd::Completed)));
    // It was accepted before the lines went missing.
    assert!(
        !step
            .events
            .iter()
            .any(|event| matches!(event, Event::Accepted { .. }))
    );
    // The late end says nothing more.
    assert!(drive.line(&completed("u-1", "completed")).events.is_empty());
}

#[test]
fn a_whole_lost_turn_starts_and_ends_once() {
    let mut drive = Drive::opened(open_of("/w"));
    instruct(&mut drive, "i-1");
    drive.input(Input::Lost);
    drive.reply(READ, status(&[]));
    let step = drive.reply(TURNS, last("u-9", "completed"));
    assert_eq!(
        step.events,
        [Event::TurnStarted {
            turn: "u-9".into(),
            by: TurnBy::User,
            quiet: false,
        }]
    );
    let step = drive.reply(
        ITEMS,
        page(&[("u-9", said("i-1")), ("u-9", answer_item("done"))]),
    );
    let [accepted, _, end] = &step.events[..] else {
        panic!("{step:?}");
    };
    assert_eq!(
        accepted,
        &Event::Accepted {
            instruction: "i-1".into()
        }
    );
    assert_eq!(answered(&step.events, "done"), 1);
    assert_eq!(end, &ended("u-9", TurnEnd::Completed));

    // Nothing of it is told again.
    drive.input(Input::Lost);
    drive.reply(READ, status(&[]));
    let before = drive.sent.len();
    let step = drive.reply(TURNS, last("u-9", "completed"));
    assert!(step.events.is_empty());
    assert_eq!(drive.sent.len(), before);
}

#[test]
fn a_running_turn_keeps_what_is_not_over() {
    let mut drive = running();
    drive.input(Input::Lost);
    drive.reply(READ, status(&[]));
    drive.reply(TURNS, last("u-1", "inProgress"));
    let mut entries = page(&[("u-1", ran("inProgress")), ("u-1", answer_item("half"))]);
    entries["data"][1]["completedAtMs"] = Value::Null;
    let step = drive.reply(ITEMS, entries);
    assert!(step.events.is_empty(), "{step:?}");
}

#[test]
fn a_waiting_request_that_was_lost_is_named_and_not_answered() {
    let mut drive = running();
    drive.input(Input::Lost);
    let step = drive.reply(READ, status(&["waitingOnApproval"]));
    let [Event::Item(update)] = &step.events[..] else {
        panic!("{step:?}");
    };
    assert_eq!(update.turn.as_deref(), Some("u-1"));
    assert!(matches!(
        &update.body,
        ChatItemBody::Notice {
            code: NoticeCode::RequestLost,
            ..
        }
    ));
    assert!(step.writes.is_empty());

    // With its card here nothing is missing.
    let mut drive = running();
    drive.line(&json!({"id": 7, "method": "item/commandExecution/requestApproval",
        "params": {"threadId": "t-1", "turnId": "u-1", "itemId": "c", "command": "ls", "cwd": "/w"}}));
    drive.input(Input::Lost);
    assert!(
        drive
            .reply(READ, status(&["waitingOnApproval"]))
            .events
            .is_empty()
    );
}

#[test]
fn a_dropped_line_that_ended_the_turn_is_made_up_for() {
    let mut drive = running();
    let before = drive.sent.len();
    drive.input(Input::TooLong {
        stream: Stream::Err,
    });
    assert_eq!(drive.sent.len(), before);
    drive.input(Input::TooLong {
        stream: Stream::Out,
    });
    drive.reply(READ, status(&[]));
    drive.reply(TURNS, last("u-1", "completed"));
    let step = drive.reply(ITEMS, page(&[("u-1", answer_item("done"))]));
    assert_eq!(answered(&step.events, "done"), 1);
    assert_eq!(step.events.last(), Some(&ended("u-1", TurnEnd::Completed)));
}

#[test]
fn an_earlier_turn_whose_end_was_lost_ends_before_the_new_one() {
    let mut drive = running();
    drive.input(Input::Lost);
    drive.reply(READ, status(&[]));
    drive.reply(TURNS, last("u-2", "inProgress"));
    assert_eq!(drive.asked(ITEMS)["params"]["turnId"], "u-1");
    let step = drive.reply(ITEMS, page(&[("u-1", answer_item("first"))]));
    assert_eq!(answered(&step.events, "first"), 1);
    assert_eq!(
        step.events[1..],
        [
            ended("u-1", TurnEnd::Interrupted),
            Event::TurnStarted {
                turn: "u-2".into(),
                by: TurnBy::Tool,
                quiet: false,
            },
        ]
    );
    assert_eq!(drive.asked(ITEMS)["params"]["turnId"], "u-2");
}
