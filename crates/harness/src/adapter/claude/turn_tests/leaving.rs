//! A tool that goes to another conversation.

use super::*;

/// The trace `e9_clear` up to the line that moves to another conversation.
fn cleared(drive: &mut Drive) -> Step {
    let lines = trace("e9_clear");
    drive.command(instruct(
        "00000002-0000-4000-8000-000000000002",
        slash("clear", ""),
    ));
    let mut last = Step::default();
    for at in [19, 20, 21, 22, 23] {
        last = drive.line(&lines[at - 1]["msg"]);
    }
    last
}

#[test]
fn another_conversation_is_left_at_once() {
    let mut drive = opened();
    let step = cleared(&mut drive);
    assert_eq!(step.process, Some(ProcessStep::Terminate));
    assert_eq!(step.writes, []);
    let lines = trace("e9_clear");
    for at in 24..=38 {
        assert_eq!(drive.line(&lines[at - 1]["msg"]), Step::default(), "{at}");
    }
    let turn = "g1-t1".to_owned();
    for (command, events) in [
        (instruct("i", text("x")), vec![returned("i")]),
        (steer("s", text("x")), vec![returned("s")]),
        (
            Command::Set {
                key: SettingKey::Model,
                value: Some("sonnet".into()),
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
            vec![Event::InterruptFailed { turn }],
        ),
        (
            Command::Answer {
                request: "r".into(),
                answer: ChatAnswer::Fields { fields: Vec::new() },
            },
            vec![],
        ),
        (Command::EndWork { work: "w".into() }, vec![]),
    ] {
        let step = drive.command(command);
        assert_eq!(
            step,
            Step {
                events,
                ..Step::default()
            }
        );
    }
    assert_eq!(drive.input(Input::Close), Step::default());

    let other = json!({"type": "system", "subtype": "init", "session_id": "other"});
    let mut drive = given("u", text("first"));
    drive.line(&life("u", "started"));
    drive.command(steer("v", text("x")));
    drive.line(&life("v", "queued"));
    drive.command(steer("w", text("x")));
    drive.line(
        &json!({"type": "assistant", "session_id": ID, "message": {"id": "msg_1",
        "content": [{"type": "tool_use", "id": "toolu_1", "name": "Bash",
            "input": {"command": "sleep 9"}}]}}),
    );
    let step = drive.line(&other);
    let left = failed(FailReason::Other, "도구가 다른 대화로 넘어가서 멈췄습니다.");
    let closed = Event::Closed {
        key: "g1-t1/toolu_1".into(),
        status: ItemStatus::Stopped,
    };
    // Neither `v`, which waits in the tool's line, nor `w`: either may still run.
    assert_eq!(step.events, [closed, ended("g1-t1", left.clone())]);
    assert_eq!(step.process, Some(ProcessStep::Terminate));

    let mut drive = opened();
    let step = drive.line(&other);
    assert_eq!(
        step.events,
        [started("g1-t1", TurnBy::Tool), ended("g1-t1", left)]
    );

    // It says so itself first, still under our id.
    let mut drive = opened();
    let reset = json!({"type": "conversation_reset", "session_id": "other"});
    assert_eq!(drive.line(&reset), Step::default());
}

#[test]
fn a_tool_that_left_and_does_not_end_is_stopped() {
    let ten = Some(Duration::from_secs(10));
    let mut drive = opened();
    assert_eq!(drive.adapter.wake(), None);
    cleared(&mut drive);
    assert_eq!(drive.adapter.wake(), ten);
    let saved = drive.adapter.save();
    drive.adapter = Claude.load(&saved).expect("loads");
    assert_eq!(drive.adapter.wake(), ten);
    let step = drive.input(Input::Wake);
    let stop = Step {
        process: Some(ProcessStep::Kill),
        ..Step::default()
    };
    assert_eq!(step, stop);
    assert_eq!(drive.adapter.wake(), None);
    let saved = drive.adapter.save();
    drive.adapter = Claude.load(&saved).expect("loads");
    assert_eq!(drive.adapter.wake(), None);
    assert_eq!(drive.input(Input::Wake), Step::default());

    let mut drive = opened();
    cleared(&mut drive);
    let step = drive.input(Input::Ended {
        code: Some(0),
        signal: None,
    });
    assert_eq!(step, Step::default());
    assert_eq!(drive.adapter.wake(), None);

    let mut drive = given("one", text("hi"));
    drive.line(&life("one", "started"));
    assert_eq!(drive.adapter.wake(), None);
    assert_eq!(drive.input(Input::Wake), Step::default());
}

/// The tool may run what stands in its line before it ends, and one given back is sent again.
#[test]
fn nothing_the_tool_had_is_given_back() {
    let left = failed(FailReason::Other, "도구가 다른 대화로 넘어가서 멈췄습니다.");
    for line in [
        json!({"type": "command_lifecycle", "command_uuid": "v", "state": "queued",
            "session_id": "other"}),
        json!({"type": "command_lifecycle", "command_uuid": "v", "state": "started",
            "session_id": "other"}),
        json!({"type": "system", "subtype": "init", "user_message_uuids": ["v"],
            "session_id": "other"}),
    ] {
        let mut drive = given("u", text("first"));
        drive.line(&life("u", "started"));
        drive.command(steer("v", text("x")));
        drive.line(&life("v", "queued"));
        let step = drive.line(&line);
        assert_eq!(step.events, [ended("g1-t1", left.clone())], "{line}");
    }

    // One that certainly did not reach the tool still is.
    let mut drive = given("u", text("first"));
    drive.line(&life("u", "started"));
    let given = drive.unconfirmed(Input::Do(steer("v", text("x"))));
    let other = json!({"type": "system", "subtype": "init", "session_id": "other"});
    assert_eq!(drive.line(&other).events, [ended("g1-t1", left)]);
    let step = drive.unconfirmed(Input::NotWritten(given.writes[0].id));
    assert_eq!(step.events, [returned("v")]);
}
