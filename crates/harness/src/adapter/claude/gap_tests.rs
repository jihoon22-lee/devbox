//! What is not known after lost lines is not settled by a guess, and what a stop or `Close` took
//! back does not come again.

use super::open_tests::{Drive, settings};
use super::recover_tests::*;
use super::settings_tests::opened_without_asking;
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};

fn quiet(turn: &str) -> Event {
    Event::TurnStarted {
        turn: turn.into(),
        by: TurnBy::User,
        quiet: true,
    }
}

fn not_compacted() -> Event {
    Event::CompactFailed {
        message: String::new(),
    }
}

/// The tool says this of what went in once its turn was stopped or failed.
fn cancelled_idle(id: &str) -> Value {
    let mut line = life(id, "cancelled");
    line["idle"] = json!(true);
    line
}

fn elsewhere() -> Value {
    json!({"type": "system", "subtype": "init", "session_id": "another"})
}

fn compaction(drive: &mut Drive) -> String {
    drive.command(Command::Compact);
    let id = drive.sent.last().expect("a line")["uuid"].clone();
    id.as_str().expect("an id").into()
}

fn gap(drive: &mut Drive, state: &str) {
    drive.input(Input::Lost);
    settle(drive, state, &[]);
}

#[test]
fn a_cancelled_of_what_had_run_returns_nothing() {
    let first = "aa912b0d-5c3b-4956-b4df-7d954e95df3f";
    // Lines 5 to 15, but for what the user did on 7 and 9.
    let lost = [5, 6, 8, 10, 11, 12, 13, 14, 15];
    let wanted = [
        accepted(first),
        started("g1-t1", TurnBy::User),
        ended("g1-t1", TurnEnd::Quiet),
    ];
    check(
        "q_interrupt_cancel",
        &losing(&lost),
        &[(16, wanted.to_vec())],
    );

    let mut drive = opened();
    let id = compaction(&mut drive);
    gap(&mut drive, "running");
    let step = drive.line(&cancelled_idle(&id));
    assert_eq!(
        step.events,
        [quiet("g1-t1"), ended("g1-t1", TurnEnd::Quiet)]
    );
}

#[test]
fn leaving_after_a_gap_returns_nothing_that_was_in_line() {
    for state in [None, Some("running"), Some("idle")] {
        let mut drive = opened();
        drive.command(text("i"));
        drive.line(&life("i", "queued"));
        drive.input(Input::Lost);
        if let Some(state) = state {
            settle(&mut drive, state, &[]);
        }
        let step = drive.line(&elsewhere());
        let back = |event: &Event| matches!(event, Event::Returned { .. });
        assert!(!step.events.iter().any(back), "{state:?} {:?}", step.events);
    }
}

/// The lost line may be the one that told that the plan is over and the tool goes on in another mode.
#[test]
fn the_answer_after_a_gap_tells_the_permission() {
    let reported = |mode: &str| {
        Event::Reported(ReportedSettings {
            permission: Some(ReportedPermission {
                value: Some(mode.into()),
                detail: mode.into(),
            }),
            ..ReportedSettings::default()
        })
    };
    let chose = Event::Chose {
        key: SettingKey::Permission,
        value: Some("default".into()),
    };
    let over = [reported("default"), chose, ended("g1-t2", TurnEnd::Quiet)];
    check("e5_plan", &losing(&[52]), &[(52, over.to_vec())]);

    let answered = |drive: &mut Drive, mode: &str| {
        drive.input(Input::Lost);
        let mut line = what_is_so(&last(drive, "initialize"), "idle", 0, &[]);
        line["response"]["response"]["current_permission_mode"] = json!(mode);
        drive.line(&line).events
    };
    let mut drive = opened_without_asking();
    assert_eq!(answered(&mut drive, "plan"), [reported("plan")]);
    assert_eq!(answered(&mut drive, "plan"), []);
    // The answer to the change that waits tells it.
    drive.command(Command::Set {
        key: SettingKey::Permission,
        value: Some("acceptEdits".into()),
    });
    assert_eq!(answered(&mut drive, "acceptEdits"), []);
}

/// The answer may itself be the line that is too long: asked for again and again, it would never
/// end.
#[test]
fn the_question_after_a_gap_is_asked_once_more_at_most() {
    let too_long = |drive: &mut Drive| {
        let stream = Stream::Out;
        subtypes(&drive.input(Input::TooLong { stream }))
    };
    let mut drive = opened();
    drive.line(&requesting(&[]));
    drive.line(&result());
    drive.command(text("i"));
    assert_eq!(too_long(&mut drive), ["initialize"]);
    assert_eq!(too_long(&mut drive), ["initialize"]);
    for _ in 0..2 {
        assert_eq!(too_long(&mut drive), Vec::<String>::new());
    }
    // Lines are still known to be missing: one that names no instruction may answer ours.
    let step = drive.line(&message_start());
    assert_eq!(step.events, [started("g1-t2", TurnBy::User)]);
    // What followed that turn is asked again.
    assert_eq!(
        subtypes(&drive.line(&result())),
        ["get_context_usage", "initialize"]
    );

    // Other lines that are missing are asked about, and so is the next gap after an answer.
    drive.line(&requesting(&[]));
    assert_eq!(subtypes(&drive.input(Input::Lost)), ["initialize"]);
    assert_eq!(
        settle(&mut drive, "idle", &[]).events,
        [ended("g1-t3", TurnEnd::Quiet)]
    );
    for wanted in [1, 1, 0] {
        assert_eq!(too_long(&mut drive).len(), wanted);
    }
}

#[test]
fn an_answer_without_a_list_touches_no_card() {
    let mut drive = opened();
    drive.line(&requesting(&[]));
    drive.line(&asks("a", "Bash", json!({"command": "ls"})));
    drive.input(Input::Lost);
    let id = last(&drive, "initialize");
    let mut line = what_is_so(&id, "requires_action", 0, &[]);
    let response = line["response"].as_object_mut().expect("an object");
    response.remove("pending_permission_requests");
    let step = drive.line(&line);
    assert_eq!((step.events, step.writes), (vec![], vec![]));
}

/// The mark is of the turn: a stop that failed lifts it only when no other may still stop it.
#[test]
fn a_failed_stop_does_not_lift_another() {
    let stop = || Command::Interrupt {
        turn: "g1-t1".into(),
    };
    let with_cards = || {
        let mut drive = opened();
        drive.line(&requesting(&[]));
        for id in ["a", "b"] {
            drive.line(&asks(id, "Bash", json!({"command": "ls"})));
        }
        drive
    };
    let refused = |drive: &mut Drive| {
        let step = drive.command(answer("b", ChatChoice::AllowOnce));
        let request = "g1-b".into();
        assert_eq!(step.events, [Event::AnswerFailed { request }]);
        assert_eq!(step.writes, []);
    };

    // The first was accepted.
    for lost in [false, true] {
        let mut drive = with_cards();
        drive.command(stop());
        drive.reply("interrupt", json!({}));
        if lost {
            let second = Input::Do(answer("a", ChatChoice::RefuseAndStop));
            let step = drive.unconfirmed(second);
            drive.unconfirmed(Input::NotWritten(step.writes[0].id));
        } else {
            drive.command(answer("a", ChatChoice::RefuseAndStop));
            drive.error("interrupt", "no");
        }
        refused(&mut drive);
    }

    // The second is on its way.
    for lost in [false, true] {
        let mut drive = with_cards();
        let first = drive.unconfirmed(Input::Do(stop()));
        drive.command(answer("a", ChatChoice::RefuseAndStop));
        if lost {
            drive.unconfirmed(Input::NotWritten(first.writes[0].id));
        } else {
            drive.input(Input::Wrote(first.writes[0].id));
            drive.error("interrupt", "no");
        }
        refused(&mut drive);
    }

    // Neither: the card can be allowed again.
    let mut drive = with_cards();
    drive.command(stop());
    drive.command(stop());
    drive.error("interrupt", "no");
    drive.error("interrupt", "no");
    let step = drive.command(answer("b", ChatChoice::AllowOnce));
    assert_eq!(step.writes.len(), 1);
}

#[test]
fn a_set_in_progress_ends_at_a_close() {
    let rows = [
        (SettingKey::Model, None, 0, false),
        (SettingKey::Effort, Some("high"), 0, false),
        (SettingKey::Permission, Some("acceptEdits"), 0, false),
        // `apply_flag_settings` had gone out, `set_permission_mode` had not.
        (SettingKey::Permission, Some("acceptEdits"), 1, false),
        // The tool took these. What it made of them is not asked any more.
        (SettingKey::Effort, Some("high"), 1, true),
        (SettingKey::Model, None, 1, true),
    ];
    for (key, value, sent, taken) in rows {
        // A process that asked in plan mode already sets a permission with one line.
        let mut drive = if key == SettingKey::Permission {
            opened_without_asking()
        } else {
            opened()
        };
        let value = value.map(str::to_owned);
        drive.command(Command::Set { key, value });
        if sent == 1 {
            drive.reply("get_settings", settings());
        }
        drive.input(Input::Close);
        let step = match (sent, key) {
            (1, SettingKey::Model) => drive.reply("set_model", json!({})),
            (1, _) => drive.reply("apply_flag_settings", json!({})),
            _ => drive.reply("get_settings", settings()),
        };
        let message = String::new();
        let refused = [Event::SettingRefused { key, message }];
        // Without a word the choice stays, for the next opening.
        let wanted = if taken { &[][..] } else { &refused[..] };
        assert_eq!(step.events, wanted, "{key:?} {sent}");
        assert_eq!(step.writes, [], "{key:?} {sent}");
    }
}

/// Nobody knows then whether the tool took it, and nothing is asked of it any more.
#[test]
fn a_set_whose_answer_is_lost_after_a_close_is_not_refused() {
    for read in [false, true] {
        let mut drive = opened();
        drive.line(&requesting(&[]));
        let (key, value) = (SettingKey::Effort, Some("high".into()));
        drive.command(Command::Set { key, value });
        drive.reply("get_settings", settings());
        if read {
            drive.reply("apply_flag_settings", json!({}));
        }
        drive.input(Input::Close);
        let from = drive.requests().len();
        assert_eq!(drive.input(Input::Lost).events, []);
        let wrote = drive.requests().split_off(from);
        assert_eq!(wrote.len(), 1, "{wrote:?}");
        assert_eq!(wrote[0]["subtype"], "initialize");
    }
}

#[test]
fn a_compaction_that_starts_after_a_gap_is_ours() {
    let mut drive = opened();
    compaction(&mut drive);
    gap(&mut drive, "running");
    let status = json!({"status": "compacting"});
    let step = drive.line(&system("status", status));
    let [turn, Event::Item(item)] = &step.events[..] else {
        panic!("{:?}", step.events);
    };
    assert_eq!(
        (turn, item.key.as_str()),
        (&quiet("g1-t1"), "g1-t1/compaction-1")
    );
}

#[test]
fn a_turn_of_the_tool_after_a_lost_compaction_is_the_tools() {
    let held = || {
        let mut drive = opened();
        let id = compaction(&mut drive);
        drive.line(&life(&id, "started"));
        gap(&mut drive, "running");
        drive
    };
    let mut answered = result();
    answered["result"] = json!("words of the model");
    for first in [requesting(&[]), message_start()] {
        let mut drive = held();
        let step = drive.line(&first);
        assert_eq!(
            step.events,
            [not_compacted(), started("g1-t1", TurnBy::Tool)]
        );
        let step = drive.line(&answered);
        assert_eq!(step.events[0], ended("g1-t1", TurnEnd::Completed));
        assert!(!step.events.contains(&not_compacted()));
    }
    // All of the other turn is lost but its end.
    let step = held().line(&answered);
    assert_eq!(step.events[..1], [not_compacted()]);
}

/// The words of a result are the reason only when it names the compaction.
#[test]
fn a_compaction_fails_with_the_words_of_its_own_result() {
    let none = "Error: No messages to compact";
    for (own, words, message) in [
        (true, json!({"result": none}), none),
        (false, json!({"result": "words of the model"}), ""),
        (
            false,
            json!({"errors": ["of another turn"], "is_error": true}),
            "",
        ),
    ] {
        let mut drive = opened();
        let id = compaction(&mut drive);
        drive.line(&life(&id, "started"));
        gap(&mut drive, "running");
        let mut line = result();
        for (name, value) in words.as_object().expect("an object") {
            line[name] = value.clone();
        }
        if own {
            line["user_message_uuids"] = json!([id]);
        }
        let step = drive.line(&line);
        let message = message.into();
        assert_eq!(
            step.events[..1],
            [Event::CompactFailed { message }],
            "{line}"
        );
    }
}

/// Only its first line is lost, and the tool says that it still works.
#[test]
fn a_compaction_that_lost_its_start_is_still_told() {
    let key = || "g1-t1/compaction-1".to_owned();
    let running = || {
        let item = Event::Item(ItemUpdate {
            key: key(),
            turn: Some("g1-t1".into()),
            open: true,
            body: ChatItemBody::Compaction {
                status: ItemStatus::Running,
            },
        });
        vec![quiet("g1-t1"), item]
    };
    let end = |status| Event::Closed { key: key(), status };
    let held = || {
        let mut drive = opened();
        let id = compaction(&mut drive);
        drive.line(&life(&id, "started"));
        gap(&mut drive, "running");
        drive
    };
    let worked = system(
        "status",
        json!({"status": null, "compact_result": "success"}),
    );
    let boundary = system("compact_boundary", json!({}));

    let mut drive = held();
    assert_eq!(drive.line(&worked).events, running());
    assert_eq!(drive.line(&boundary).events, [end(ItemStatus::Done)]);
    let step = drive.line(&result());
    assert_eq!(step.events[..1], [ended("g1-t1", TurnEnd::Completed)]);

    let mut drive = held();
    let mut wanted = running();
    wanted.push(end(ItemStatus::Done));
    assert_eq!(drive.line(&boundary).events, wanted);

    let mut drive = held();
    let failed = json!({"status": null, "compact_result": "failed", "compact_error": "no room"});
    let mut wanted = running();
    wanted.push(end(ItemStatus::Failed));
    assert_eq!(drive.line(&system("status", failed)).events, wanted);
    let step = drive.line(&result());
    let end = TurnEnd::Failed {
        reason: FailReason::Other,
        message: "no room".into(),
    };
    assert_eq!(step.events[..1], [ended("g1-t1", end)]);
}

#[test]
fn a_compaction_fails_once_when_the_conversation_is_left() {
    let mut drive = opened();
    let step = drive.unconfirmed(Input::Do(Command::Compact));
    let left = drive.line(&elsewhere());
    assert!(left.events.contains(&not_compacted()), "{:?}", left.events);
    let late = drive.unconfirmed(Input::NotWritten(step.writes[0].id));
    assert_eq!(late.events, []);
}
