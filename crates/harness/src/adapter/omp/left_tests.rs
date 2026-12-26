//! An extension may take omp to another conversation, and no line says so.

use super::open_tests::{Drive, FRESH, state, written};
use super::turn_tests::read::{chat, command, fed, instruct, response};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};
use std::time::Duration;

const OTHER: &str = "c1111111-2222-4333-8444-555555555555";
const MOVED: &str = "도구가 다른 대화로 넘어가서 멈췄습니다.";

/// The response to the one command `step` wrote, with this data.
fn answer(step: &Step, data: Value) -> Value {
    let mut line = response(step);
    line["data"] = data;
    line
}

/// `/new`, done without a run: the step asks for the state.
fn handled(drive: &mut Drive, id: &str) -> Step {
    let step = instruct(drive, id, "/new");
    fed(drive, answer(&step, json!({"agentInvoked": false})))
}

fn begun(drive: &mut Drive) -> Step {
    let step = instruct(drive, "i1", "go");
    fed(drive, response(&step));
    fed(drive, json!({"type": "agent_start"}));
    step
}

fn accepted(id: &str) -> Event {
    Event::Accepted {
        instruction: id.into(),
    }
}

fn finished(id: &str) -> Event {
    Event::Finished {
        instruction: id.into(),
    }
}

fn returned(id: &str) -> Event {
    Event::Returned {
        instruction: id.into(),
    }
}

/// The step ends the conversation: its turn failed and omp is asked to end.
fn moved(step: &Step) {
    let failed = |event: &Event| {
        matches!(event, Event::TurnEnded { end: TurnEnd::Failed { reason, message }, .. }
            if *reason == FailReason::Other && message == MOVED)
    };
    assert!(step.events.iter().any(failed), "{step:?}");
    assert_eq!(step.process, Some(ProcessStep::Terminate));
    assert_eq!(step.writes, []);
}

#[test]
fn another_conversation_is_left_at_once() {
    let mut drive = chat();
    let step = handled(&mut drive, "i1");
    assert_eq!(step.events, [accepted("i1")]);
    let step = fed(&mut drive, answer(&step, state(OTHER)));
    let [
        Event::TurnStarted {
            turn,
            by: TurnBy::Tool,
            quiet: false,
        },
        Event::TurnEnded { .. },
    ] = &step.events[..]
    else {
        panic!("{step:?}");
    };
    let turn = turn.clone();
    moved(&step);

    let content = || ChatContent::Text {
        text: "x".into(),
        images: vec![],
    };
    let id = |id: &str| id.to_owned();
    let cases = [
        (
            Command::Instruct {
                id: id("i2"),
                content: content(),
                settings: ChosenSettings::default(),
                images: vec![],
            },
            vec![returned("i2")],
        ),
        (
            Command::Steer {
                id: id("s1"),
                turn: turn.clone(),
                content: content(),
            },
            vec![returned("s1")],
        ),
        (
            Command::Set {
                key: SettingKey::Model,
                value: Some("mock/mock-b".into()),
            },
            vec![Event::SettingRefused {
                key: SettingKey::Model,
                message: String::new(),
            }],
        ),
        (
            Command::Compact,
            vec![Event::CompactFailed {
                message: String::new(),
            }],
        ),
        (
            Command::Interrupt { turn: turn.clone() },
            vec![Event::InterruptFailed { turn: turn.clone() }],
        ),
        (
            Command::Answer {
                request: id("g1-u1"),
                answer: ChatAnswer::Choice {
                    choice: ChatChoice::Refuse,
                },
            },
            vec![],
        ),
        (Command::EndWork { work: id("w") }, vec![]),
    ];
    for (given, expected) in cases {
        let step = command(&mut drive, given);
        assert_eq!(step.events, expected);
        assert_eq!(step.writes, []);
    }
    // No line is read, and Close asks nothing more.
    for input in [Input::Lost, Input::Close] {
        assert_eq!(drive.step(input), Step::default());
    }
    assert_eq!(
        fed(&mut drive, json!({"type": "agent_start"})),
        Step::default()
    );
    assert_eq!(drive.adapter.wake(), Some(Duration::from_secs(10)));
    let step = drive.step(Input::Wake);
    assert_eq!(step.process, Some(ProcessStep::Kill));
    assert_eq!(drive.adapter.wake(), None);
    assert_eq!(drive.step(Input::Wake), Step::default());
    drive.end();
}

#[test]
fn what_is_open_is_closed_when_the_conversation_is_left() {
    let mut drive = chat();
    begun(&mut drive);
    let background = json!({"type": "tool_execution_end", "toolCallId": "c0",
        "toolName": "bash", "isError": false, "result": {"content": [],
        "details": {"async": {"state": "running", "jobId": "j1"}}}});
    for line in [
        json!({"type": "tool_execution_start", "toolCallId": "c0", "toolName": "bash",
            "args": {"command": "sleep 9"}}),
        background,
        json!({"type": "tool_execution_start", "toolCallId": "c1", "toolName": "bash",
            "args": {"command": "ls"}}),
        json!({"type": "extension_ui_request", "id": "u1", "method": "confirm", "title": "t"}),
    ] {
        fed(&mut drive, line);
    }
    let content = ChatContent::Text {
        text: "also".into(),
        images: vec![],
    };
    let (id, turn) = ("s1".into(), String::new());
    let steer = command(&mut drive, Command::Steer { id, turn, content });
    let queue = json!({"type": "queue_update", "steering": ["also"], "followUp": []});
    fed(&mut drive, queue.clone());
    fed(&mut drive, response(&steer));
    let lost = drive.step(Input::Lost);
    // Told again, so it is known to stand in the queue still.
    fed(&mut drive, queue);
    let step = fed(&mut drive, answer(&lost, state(OTHER)));
    let [
        Event::Closed {
            status: ItemStatus::Stopped,
            ..
        },
        Event::Work(Some(work)),
        Event::RequestClosed { .. },
        Event::Closed {
            status: ItemStatus::Stopped,
            ..
        },
        Event::TurnEnded { .. },
    ] = &step.events[..]
    else {
        panic!("{step:?}");
    };
    assert!(work.is_empty());
    // The steer in its queue may still run, so it is not given back.
    moved(&step);
    drive.end();
}

#[test]
fn a_handled_instruction_ends_with_the_state() {
    let mut drive = chat();
    let asked = handled(&mut drive, "i1");
    assert_eq!(asked.events, [accepted("i1")]);
    assert_eq!(written(&asked)[0]["type"], "get_state");
    let step = fed(&mut drive, answer(&asked, state(FRESH)));
    assert_eq!(step.events, [finished("i1")]);

    // No later instruction is released on an error.
    let asked = handled(&mut drive, "i2");
    let mut failed = answer(&asked, Value::Null);
    failed["success"] = false.into();
    paused(&fed(&mut drive, failed));
}

fn paused(step: &Step) {
    assert!(step.events.iter().any(|event|matches!(event,Event::TurnEnded{end:TurnEnd::Failed{message,..},..} if !message.is_empty())));
    assert!(
        !step
            .events
            .iter()
            .any(|event| matches!(event, Event::Finished { .. }))
    );
    assert_eq!(step.process, Some(ProcessStep::Terminate));
}

#[test]
fn review_an_earlier_state_cannot_complete_a_later_command() {
    let mut drive = chat();
    let old = drive.step(Input::Lost);
    let asked = handled(&mut drive, "i1");
    let early = fed(&mut drive, answer(&old, state(FRESH)));
    assert!(
        !early
            .events
            .iter()
            .any(|event| matches!(event, Event::Finished { .. }))
    );
    paused(&fed(&mut drive, answer(&asked, json!({}))));
}

#[test]
fn review_timeout_pauses_the_queue() {
    let mut drive = chat();
    handled(&mut drive, "i1");
    assert!(drive.adapter.wake().is_some());
    paused(&drive.step(Input::Wake));
}

#[test]
fn review_an_end_waits_for_the_conversation_check() {
    let mut drive = chat();
    drive.delay_check = true;
    let sent = begun(&mut drive);
    fed(&mut drive, json!({"type": "agent_end", "yielded": true}));
    let result = json!({"type": "prompt_result", "id": written(&sent)[0]["id"],
        "status": "completed"});
    let step = fed(&mut drive, result);
    assert!(
        !step
            .events
            .iter()
            .any(|e| matches!(e, Event::TurnEnded { .. }))
    );
    assert_eq!(written(&step)[0]["type"], "get_session_stats");
    let step = fed(&mut drive, answer(&step, json!({"sessionId": OTHER})));
    assert!(matches!(step.events.first(), Some(Event::TurnEnded{turn,..}) if turn=="g1-t1"));
    moved(&step);
}

#[test]
fn look_an_ended_turn_cannot_be_steered_while_checking() {
    let mut drive = chat();
    drive.delay_check = true;
    let sent = begun(&mut drive);
    fed(&mut drive, json!({"type": "agent_end", "yielded": true}));
    let result = json!({"type": "prompt_result", "id": written(&sent)[0]["id"],
        "status": "completed"});
    let step = fed(&mut drive, result);
    let steer = command(
        &mut drive,
        Command::Steer {
            id: "s".into(),
            turn: "g1-t1".into(),
            content: ChatContent::Text {
                text: "private".into(),
                images: vec![],
            },
        },
    );
    assert!(steer.writes.is_empty());
    assert_eq!(steer.events, [returned("s")]);
    let moved_to = answer(&step, json!({"sessionId":OTHER}));
    moved(&fed(&mut drive, moved_to));
}

#[test]
fn look_a_compact_whose_start_was_lost_keeps_the_order() {
    let mut drive = chat();
    drive.delay_check = true;
    let compact = command(&mut drive, Command::Compact);
    let check = fed(&mut drive, answer(&compact, json!({})));
    assert!(
        matches!(
            check.events.as_slice(),
            [Event::TurnStarted { quiet: true, .. }]
        ),
        "{check:?}"
    );
    let confirmed = fed(&mut drive, answer(&check, json!({"sessionId":FRESH})));
    assert!(matches!(
        confirmed.events.as_slice(),
        [Event::TurnEnded { .. }]
    ));
}

#[test]
fn look_a_recovered_printed_command_needs_its_own_session_check() {
    let mut drive = chat();
    super::turn_tests::read::instruct_with(
        &mut drive,
        "i",
        ChatContent::Command {
            name: "green".into(),
            args: String::new(),
        },
    );
    let printed = fed(
        &mut drive,
        json!({"type":"command_output","text":"reviewing"}),
    );
    assert_eq!(printed.events[0], accepted("i"));
    let lost = drive.step(Input::Lost);
    let recovered = fed(&mut drive, answer(&lost, json!({"isSettled":true})));
    assert!(!recovered.events.contains(&finished("i")));
    assert_eq!(written(&recovered)[0]["type"], "get_state");
    paused(&fed(&mut drive, answer(&recovered, json!({}))));
}

#[test]
fn look_earlier_recovery_does_not_drain_a_later_command() {
    let mut drive = chat();
    let old = drive.step(Input::Lost);
    super::turn_tests::read::instruct_with(
        &mut drive,
        "i",
        ChatContent::Command {
            name: "green".into(),
            args: String::new(),
        },
    );
    fed(
        &mut drive,
        json!({"type":"command_output","text":"checking"}),
    );
    let state = json!({"isSettled":true,"sessionId":FRESH});
    let next = fed(&mut drive, answer(&old, state.clone()));
    assert!(!next.events.contains(&finished("i")));
    assert_eq!(written(&next)[0]["type"], "get_state");
    assert!(
        fed(&mut drive, answer(&next, state))
            .events
            .contains(&finished("i"))
    );
}
