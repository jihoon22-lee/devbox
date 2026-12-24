//! How a process ends: a crash, a tool that cannot be opened and work in the background.

use super::run::{Folders, Launch, Run};
use super::{STAYS, UNTIL_GO, assert_gone, closed, go, in_order, pid};
use crate::adapter::*;
use crate::model::*;
use serde_json::json;

#[test]
fn an_instruction_taken_before_a_crash_is_not_sent_again() {
    // When it dies, whether the daemon had stored the conversation as used, and how it is opened.
    let cases = [
        ("history", false, "--resume="),
        ("started", false, "--session-id="),
        ("started", true, "--resume="),
    ];
    for (moment, used, flag) in cases {
        let case = format!("{moment}, used {used}");
        let folders = Folders::new(json!({"dieAfter": moment}));
        let mut run = Run::start(&folders, Launch::default());
        run.opened();
        let id = run.say("run: echo x >> marker");
        let events = run.until(|event| matches!(event, Event::TurnStarted { .. }));
        let waiting = Event::Waiting {
            instruction: id.clone(),
        };
        let accepted = Event::Accepted {
            instruction: id.clone(),
        };
        in_order(&events, &[&|e| *e == waiting, &|e| *e == accepted]);
        assert_eq!(run.finish(), (None, Some(9)), "{case}");

        folders.script(json!({}));
        let conversation = run.fresh.clone();
        let again = Launch {
            generation: 2,
            conversation: Some(Conversation {
                id: conversation.clone(),
                used,
            }),
            unsettled: vec![id.clone()],
            ..Launch::default()
        };
        let mut run = Run::start(&folders, again);
        let last = format!("{flag}{conversation}");
        assert_eq!(run.args.last(), Some(&last), "{case}");
        let events = run.opened();
        match (moment, used) {
            ("history", _) => {
                assert!(
                    matches!(events.last(), Some(Event::Opened { .. })),
                    "{case}"
                );
                // Said at the end of the step that opened.
                assert_eq!(run.events.last(), Some(&accepted), "{case}");
                run.close();
            }
            (_, false) => {
                assert!(
                    matches!(events.last(), Some(Event::Opened { .. })),
                    "{case}"
                );
                run.close();
                assert!(!run.events.contains(&accepted), "{case}");
            }
            _ => {
                run.finish();
                assert_eq!(run.events, [Event::OpenFailed(OpenFailure::Gone)], "{case}");
            }
        }
        let users = folders.got("user");
        let sent = users.iter().filter(|line| line["uuid"] == id.as_str());
        assert_eq!(sent.count(), 1, "{case}");
        assert_eq!(folders.marker("marker"), None, "{case}");
    }
}

fn failed(events: &[Event]) -> Vec<&OpenFailure> {
    let failures = events.iter().filter_map(|event| match event {
        Event::OpenFailed(failure) => Some(failure),
        _ => None,
    });
    failures.collect()
}

#[test]
fn a_tool_that_cannot_be_opened_says_why() {
    let tool = |message: &str| OpenFailure::Tool {
        message: message.into(),
    };
    let too_old = OpenFailure::TooOld {
        version: "2.1.356".into(),
    };
    let asked = [
        (json!({"signedIn": false}), OpenFailure::SignIn),
        (json!({"version": "2.1.356"}), too_old),
        (json!({"errors": {"initialize": "no"}}), tool("no")),
        (
            json!({"errors": {"get_settings": "no settings"}}),
            tool("no settings"),
        ),
    ];
    for (script, expected) in asked {
        let folders = Folders::new(script.clone());
        let mut run = Run::start(&folders, Launch::default());
        run.opened();
        assert_eq!(run.close(), Some(0), "{script}");
        assert_eq!(run.process, [ProcessStep::CloseInput], "{script}");
        assert_eq!(failed(&run.events), [&expected], "{script}");
    }

    // These two end by themselves.
    let error = "Error: broken settings";
    let gone = Launch {
        conversation: Some(Conversation {
            id: "33333333-2222-4333-8444-555555555555".into(),
            used: true,
        }),
        ..Launch::default()
    };
    let ends = [
        (json!({"startError": error}), Launch::default(), tool(error)),
        (json!({}), gone, OpenFailure::Gone),
    ];
    for (script, launch, expected) in ends {
        let folders = Folders::new(script.clone());
        let mut run = Run::start(&folders, launch);
        assert_eq!(run.finish(), (Some(1), None), "{script}");
        assert_eq!(failed(&run.events), [&expected], "{script}");
    }
}

fn is_work(event: &Event, listed: usize) -> bool {
    matches!(event, Event::Work(Some(work)) if work.len() == listed)
}

fn tool_turn(event: &Event) -> bool {
    matches!(event, Event::TurnStarted { turn, by: TurnBy::Tool, .. } if turn == "g1-t2")
}

#[test]
fn work_in_the_background_ends_with_the_tool() {
    let folders = Folders::new(json!({}));
    let mut run = Run::start(&folders, Launch::default());
    run.opened();
    run.say(&format!("background: {UNTIL_GO}"));
    let (card, _, _) = run.request();
    run.choose(&card, ChatChoice::AllowOnce);
    let over = |event: &Event| matches!(event, Event::TurnEnded { turn, .. } if turn == "g1-t1");
    let mut events = run.until(over);
    go(&folders);
    events.extend(run.until(tool_turn));

    let left = |event: &Event| {
        matches!(event, Event::Item(item)
            if item.open && item.turn.is_none()
                && matches!(item.body, ChatItemBody::Command { .. }))
    };
    let listed = |event: &Event| {
        matches!(event, Event::Work(Some(work))
            if matches!(&work[..], [one]
                if one.command == UNTIL_GO && one.turn.as_deref() == Some("g1-t1")))
    };
    let first_over = |event: &Event| matches!(event, Event::TurnEnded { turn, end: TurnEnd::Completed } if turn == "g1-t1");
    let done = |event: &Event| closed(event).is_some_and(|(_, s)| s == ItemStatus::Done);
    in_order(
        &events,
        &[
            &left,
            &listed,
            &first_over,
            &done,
            &|e| is_work(e, 0),
            &tool_turn,
        ],
    );
    run.ended();

    run.say("background: sleep 30");
    let (card, _, _) = run.request();
    run.choose(&card, ChatChoice::AllowOnce);
    run.ended();
    assert_eq!(run.close(), Some(143));
    assert_eq!(run.process, [ProcessStep::Terminate]);
}

#[test]
fn an_agent_asks_after_the_turn_is_over() {
    for answer in [
        ChatChoice::AllowOnce,
        ChatChoice::Refuse,
        ChatChoice::RefuseAndStop,
    ] {
        let folders = Folders::new(json!({}));
        let mut run = Run::start(&folders, Launch::default());
        run.opened();
        run.say("agent: echo x > marker");
        assert_eq!(run.ended(), ("g1-t1".into(), TurnEnd::Completed));

        let from = run.events.len();
        let (card, _, turn) = run.request();
        assert_eq!(turn, None, "{answer:?}");
        let command = run.events[from..].iter().any(|event| {
            matches!(event, Event::Item(item)
                if item.turn.is_none() && matches!(item.body, ChatItemBody::Command { .. }))
        });
        assert!(command, "{answer:?}");

        run.choose(&card, answer);
        if answer == ChatChoice::RefuseAndStop {
            let events = run.until(|event| is_work(event, 0));
            let stopped: Vec<_> = events.iter().filter_map(closed).collect();
            assert_eq!(stopped.len(), 2, "{events:?}");
            assert!(
                stopped.iter().all(|(_, s)| *s == ItemStatus::Stopped),
                "{stopped:?}"
            );
            // The tool starts no turn: the next instruction's is the second.
            run.say("hi");
            let events = run.until(|event| matches!(event, Event::TurnStarted { .. }));
            let ours = Event::TurnStarted {
                turn: "g1-t2".into(),
                by: TurnBy::User,
                quiet: false,
            };
            assert_eq!(events.last(), Some(&ours));
            run.ended();
            assert_eq!(folders.marker("marker"), None);
            run.close();
            continue;
        }

        let events = run.until(tool_turn);
        let (said, command) = if answer == ChatChoice::AllowOnce {
            ("agent done", ItemStatus::Done)
        } else {
            ("agent not done", ItemStatus::Refused)
        };
        let ran = |event: &Event| closed(event).is_some_and(|(_, s)| s == command);
        let appended = |event: &Event| matches!(event, Event::Append { text, .. } if text == said);
        let agent = |event: &Event| {
            closed(event).is_some_and(|(key, s)| key.starts_with("g1-t1/") && s == ItemStatus::Done)
        };
        in_order(
            &events,
            &[&ran, &appended, &agent, &|e| is_work(e, 0), &tool_turn],
        );
        run.ended();
        let marker = (answer == ChatChoice::AllowOnce).then(|| "x\n".to_owned());
        assert_eq!(folders.marker("marker"), marker, "{answer:?}");
        run.close();
    }
}

#[test]
fn the_command_of_an_agent_dies_with_it() {
    for way in ["SIGTERM", "interrupt", "stop_task"] {
        let folders = Folders::new(json!({}));
        let mut run = Run::start(&folders, Launch::default());
        run.opened();
        run.say(&format!("agent: {STAYS}"));
        run.ended();
        let (card, _, _) = run.request();
        run.choose(&card, ChatChoice::AllowOnce);
        let command = pid(&folders);
        match way {
            "SIGTERM" => {
                run.terminate();
                assert_eq!(run.finish(), (Some(143), None));
                assert_gone(command);
                continue;
            }
            "interrupt" => {
                run.say("slow: 5");
                run.until(|event| matches!(event, Event::Append { .. }));
                run.interrupt("g1-t2");
                run.ended();
            }
            _ => {
                let work = run.events.iter().find_map(|event| match event {
                    Event::Work(Some(work)) => work.first().map(|work| work.id.clone()),
                    _ => None,
                });
                let work = work.expect("the agent");
                run.give(Input::Do(Command::EndWork { work }));
                run.until(|event| is_work(event, 0));
            }
        }
        assert_gone(command);
        run.close();
    }
}
