//! What an answer allows, and what each word of the fake ends as.

use super::run::{Folders, Launch, Run};
use super::{UNTIL_GO, closed, commands, go, in_order};
use crate::adapter::*;
use crate::model::*;
use serde_json::json;

fn has_card(events: &[Event]) -> bool {
    events.iter().any(
        |event| matches!(event, Event::Item(item) if matches!(item.body, ChatItemBody::Request(_))),
    )
}

#[test]
fn a_late_yes_runs_nothing() {
    let folders = Folders::new(json!({}));
    let mut run = Run::start(&folders, Launch::default());
    run.opened();
    run.say("run: echo x >> marker");
    let (card, _, turn) = run.request();
    run.interrupt(&turn.expect("a turn"));
    run.until(|event| matches!(event, Event::RequestClosed { .. }));
    let wrote = run.wrote.len();
    assert_eq!(run.choose(&card, ChatChoice::AllowOnce), vec![]);
    assert_eq!(run.wrote.len(), wrote);
    run.ended();

    // The same yes, past the adapter.
    let asked = run
        .out
        .iter()
        .find(|line| line["type"] == "control_request");
    let wire = asked.expect("a request")["request_id"].clone();
    let late = json!({"type": "control_response", "response":
        {"subtype": "success", "request_id": wire, "response": {"behavior": "allow"}}});
    assert!(run.send(format!("{late}\n").as_bytes()));

    run.say("run: echo y >> marker");
    let (card, _, _) = run.request();
    assert_eq!(folders.marker("marker"), None);
    run.choose(&card, ChatChoice::AllowOnce);
    assert_eq!(run.choose(&card, ChatChoice::AllowOnce), vec![]);
    run.ended();
    assert_eq!(folders.marker("marker").as_deref(), Some("y\n"));
    assert_eq!(folders.got("control_response").len(), 2);
    assert_eq!(run.close(), Some(0));
}

#[test]
fn always_allowing_covers_the_same_command_only() {
    let folders = Folders::new(json!({}));
    let mut run = Run::start(&folders, Launch::default());
    run.opened();
    run.say("run: touch a");
    let (card, _, _) = run.request();
    run.choose(&card, ChatChoice::AllowChat);
    run.ended();

    run.say("run: touch a");
    let events = run.until(|event| matches!(event, Event::TurnEnded { .. }));
    assert!(!has_card(&events), "{events:?}");
    assert_eq!(commands(&events), [(ItemStatus::Done, Some(0), "")]);

    run.say("run: touch b");
    let (card, _, _) = run.request();
    run.choose(&card, ChatChoice::Refuse);
    let events = run.until(|event| closed(event).is_some());
    let refused = events.last().and_then(closed).map(|(_, status)| status);
    assert_eq!(refused, Some(ItemStatus::Refused));
    assert_eq!(run.answer_text(), "not done");
    run.ended();
    assert_eq!(folders.marker("a").as_deref(), Some(""));
    assert_eq!(folders.marker("b"), None);
    assert_eq!(run.close(), Some(0));
}

fn permission(mode: &str) -> impl Fn(&Event) -> bool + '_ {
    move |event| {
        matches!(event, Event::Reported(said)
            if said.permission.as_ref().and_then(|p| p.value.as_deref()) == Some(mode))
    }
}

fn chose(mode: &str) -> Event {
    Event::Chose {
        key: SettingKey::Permission,
        value: Some(mode.into()),
    }
}

/// Allows the next command and gives every event up to the end of its turn.
fn allowed(run: &mut Run) -> Vec<Event> {
    let (card, _, _) = run.request();
    run.choose(&card, ChatChoice::AllowOnce);
    run.until(|event| matches!(event, Event::TurnEnded { .. }))
}

#[test]
fn every_word_ends_as_it_should() {
    let folders = Folders::new(json!({}));
    let mut run = Run::start(&folders, Launch::permission("plan"));
    run.opened();

    run.give(Input::Do(Command::Compact));
    let events = run.until(|event| matches!(event, Event::CompactFailed { .. }));
    let message = "Error: No messages to compact".into();
    assert_eq!(events.last(), Some(&Event::CompactFailed { message }));

    // Asked also in plan mode.
    run.say("run: true");
    let (card, _, _) = run.request();
    run.choose(&card, ChatChoice::Refuse);
    run.ended();

    let from = run.events.len();
    run.say("plan");
    let events = allowed(&mut run);
    let plan = |event: &Event| {
        matches!(event, Event::Item(item)
            if !item.open && matches!(item.body, ChatItemBody::Plan { .. }))
    };
    in_order(&run.events[from..], &[&plan]);
    in_order(
        &events,
        &[&permission("default"), &|e| *e == chose("default")],
    );

    let failures = [
        (400, FailReason::Other),
        (401, FailReason::SignIn),
        (429, FailReason::UsageLimit),
        (529, FailReason::Server),
    ];
    for (code, expected) in failures {
        run.say(&format!("fail: {code}"));
        let (_, end) = run.ended();
        assert!(
            matches!(&end, TurnEnd::Failed { reason, .. } if *reason == expected),
            "{code}: {end:?}"
        );
    }

    run.give(Input::Do(Command::Compact));
    let events = run.until(|event| matches!(event, Event::TurnEnded { .. }));
    let quiet = |event: &Event| matches!(event, Event::TurnStarted { quiet: true, .. });
    let compaction = events.iter().find_map(|event| match event {
        Event::Item(item) if matches!(item.body, ChatItemBody::Compaction { .. }) => {
            Some(item.key.clone())
        }
        _ => None,
    });
    let compacted = Event::Closed {
        key: compaction.expect("a compaction"),
        status: ItemStatus::Done,
    };
    let completed = |event: &Event| {
        matches!(
            event,
            Event::TurnEnded {
                end: TurnEnd::Completed,
                ..
            }
        )
    };
    in_order(&events, &[&quiet, &|e| *e == compacted, &completed]);

    let mut set = |key, value: &str| {
        let value = Some(value.to_owned());
        run.give(Input::Do(Command::Set { key, value }));
        let events =
            run.until(|event| matches!(event, Event::Reported(_) | Event::SettingRefused { .. }));
        events.last().cloned()
    };
    let Some(Event::Reported(said)) = set(SettingKey::Model, "sonnet") else {
        panic!("no model");
    };
    assert_eq!(said.model.as_deref(), Some("sonnet"));
    let Some(Event::Reported(said)) = set(SettingKey::Effort, "low") else {
        panic!("no effort");
    };
    assert_eq!(said.effort.as_deref(), Some("low"));
    let said = set(SettingKey::Permission, "acceptEdits");
    assert!(said.is_some_and(|event| permission("acceptEdits")(&event)));
    let refused = set(SettingKey::Permission, "bypassPermissions");
    assert!(
        matches!(
            refused,
            Some(Event::SettingRefused {
                key: SettingKey::Permission,
                ..
            })
        ),
        "{refused:?}"
    );

    run.say("run: false");
    let events = allowed(&mut run);
    assert_eq!(commands(&events), [(ItemStatus::Failed, Some(1), "")]);

    run.say(&format!("run: touch began; {UNTIL_GO}"));
    let (card, _, turn) = run.request();
    let turn = turn.expect("a turn");
    run.choose(&card, ChatChoice::AllowOnce);
    run.wait_for_file(&folders, "began");
    let steered = run.steer(&turn, "steered");
    // Queued before the command ends, so the running turn takes it.
    run.line(|line| line["command_uuid"] == steered.as_str() && line["state"] == "queued");
    go(&folders);
    let events = run.until(|event| matches!(event, Event::TurnEnded { .. }));
    let done = |event: &Event| closed(event).is_some_and(|(_, s)| s == ItemStatus::Done);
    let accepted =
        |event: &Event| matches!(event, Event::Accepted { instruction } if *instruction == steered);
    in_order(&events, &[&done, &accepted]);
    let answers: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            Event::Item(ItemUpdate {
                turn,
                open: false,
                body: ChatItemBody::Answer { text, .. },
                ..
            }) => Some((turn.as_deref(), text.as_str())),
            _ => None,
        })
        .collect();
    let same = Some(turn.as_str());
    assert_eq!(answers, [(same, "echo: steered"), (same, "done")]);

    run.say("run: touch ran; sleep 30");
    let (card, _, turn) = run.request();
    let turn = turn.expect("a turn");
    run.choose(&card, ChatChoice::AllowOnce);
    run.wait_for_file(&folders, "ran");
    let second = run.say("never");
    run.interrupt(&turn);
    let events = run.until(|event| matches!(event, Event::TurnEnded { .. }));
    let returned = Event::Returned {
        instruction: second,
    };
    assert!(events.contains(&returned), "{events:?}");
    let stopped = |event: &Event| closed(event).is_some_and(|(_, s)| s == ItemStatus::Stopped);
    let interrupted = Event::TurnEnded {
        turn,
        end: TurnEnd::Interrupted,
    };
    in_order(&events, &[&stopped, &|e| *e == interrupted]);
    run.close();
}

#[test]
fn approving_a_plan_never_allows_everything() {
    let profiles: [&[&str]; 3] = [
        &["--dangerously-skip-permissions"],
        &["--allow-dangerously-skip-permissions"],
        &[],
    ];
    for words in profiles {
        let folders = Folders::new(json!({}));
        let launch = Launch {
            words,
            ..Launch::permission("plan")
        };
        let mut run = Run::start(&folders, launch);
        run.opened();
        run.say("plan");
        let (card, shown, _) = run.request();
        let ChatAsk::Permission { reason, .. } = shown.ask else {
            panic!("{words:?}: {shown:?}");
        };
        assert!(
            reason.is_some_and(|reason| reason.contains("\"실행 전에 묻기\"")),
            "{words:?}"
        );
        run.choose(&card, ChatChoice::AllowOnce);
        run.until(|event| *event == chose("default"));
        run.ended();

        run.say("run: echo x > marker");
        let (card, _, _) = run.request();
        run.choose(&card, ChatChoice::Refuse);
        run.ended();
        assert_eq!(folders.marker("marker"), None, "{words:?}");
        run.close();
    }
}
