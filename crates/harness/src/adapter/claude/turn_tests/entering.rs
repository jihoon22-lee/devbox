//! How an instruction is written, and when it is in the conversation.

use super::*;

#[test]
fn an_instruction_is_written_as_the_tool_reads_it() {
    let mut drive = opened();
    for (command, priority, wanted) in [
        (instruct("a", text("do it")), "later", "do it"),
        (instruct("b", slash("cost", "")), "later", "/cost"),
        (
            instruct("c", slash("hello", "you two")),
            "later",
            "/hello you two",
        ),
        (steer("d", text("also")), "next", "also"),
    ] {
        let id = match &command {
            Command::Instruct { id, .. } | Command::Steer { id, .. } => id.clone(),
            other => panic!("{other:?}"),
        };
        drive.command(command);
        let line = json!({"type": "user",
            "message": {"role": "user", "content": [{"type": "text", "text": wanted}]},
            "parent_tool_use_id": null, "session_id": "", "uuid": id, "priority": priority});
        assert_eq!(drive.sent.last(), Some(&line));
    }

    let step = drive.unconfirmed(Input::Do(instruct("e", text("x"))));
    let step = drive.input(Input::NotWritten(step.writes[0].id));
    assert_eq!(step.events, [returned("e")]);
    assert_eq!(drive.line(&life("e", "started")).events, []);

    drive.input(Input::Close);
    let step = drive.command(instruct("f", text("late")));
    assert_eq!(step.events, [returned("f")]);
    assert_eq!(step.writes, []);
}

#[test]
fn what_entered_is_accepted_once() {
    let one = "one";
    let lines = [
        life(one, "started"),
        system("init", json!({"user_message_uuids": [one]})),
        requesting(&[one]),
        json!({"type": "stream_event", "session_id": ID, "parent_tool_use_id": null,
            "user_message_uuids": [one], "event": {"type": "message_start"}}),
        said(json!({"user_message_uuids": [one]})),
        result(json!({"user_message_uuids": [one]})),
    ];
    for skipped in 0..lines.len() {
        let mut drive = given(one, text("hi"));
        drive.events.clear();
        for line in &lines[skipped..] {
            drive.line(line);
        }
        let entered: Vec<&Event> = (drive.events.iter())
            .filter(|e| matches!(e, Event::Accepted { .. } | Event::TurnStarted { .. }))
            .collect();
        let wanted = [accepted(one), started("g1-t1", TurnBy::User)];
        assert_eq!(entered, wanted.iter().collect::<Vec<_>>(), "{skipped}");
    }

    let mut drive = given(one, text("hi"));
    let step = drive.line(&lines[5]);
    assert_eq!(
        step.events,
        [
            accepted(one),
            started("g1-t1", TurnBy::User),
            completed("g1-t1")
        ]
    );

    let mut drive = given(one, text("hi"));
    let step = drive.line(&life(one, "completed"));
    assert_eq!(
        step.events,
        [
            accepted(one),
            started("g1-t1", TurnBy::User),
            ended("g1-t1", TurnEnd::Quiet)
        ]
    );
    assert_eq!(drive.line(&life(one, "started")).events, []);

    let mut drive = given(one, slash("cost", ""));
    let step = drive.line(&life(one, "completed"));
    assert_eq!(step.events, [accepted(one), finished(one)]);

    // The command is done for the tool before its result is here.
    let mut drive = given(one, slash("cost", ""));
    drive.line(&life(one, "started"));
    assert_eq!(drive.line(&life(one, "completed")).events, []);
    let step = drive.line(&result(json!({"result": ""})));
    assert_eq!(step.events, [finished(one)]);
}

#[test]
fn only_work_starts_a_turn_of_the_tool() {
    let mut drive = opened();
    let synthetic = json!({"message": {"id": "s", "model": "<synthetic>", "content": []}});
    for line in [
        system("init", json!({})),
        life("x", "queued"),
        life("x", "started"),
        life("x", "completed"),
        result(json!({"model_usage_since_last_result": {"m": {"inputTokens": 1}}})),
        json!({"type": "stream_event", "session_id": ID, "parent_tool_use_id": "toolu_1",
            "event": {"type": "message_start"}}),
        said(json!({"parent_tool_use_id": "toolu_1"})),
        said(synthetic),
        said(json!({"local_command_source": "<x>"})),
    ] {
        let step = drive.line(&line);
        assert_eq!((step.events, step.writes), (vec![], vec![]), "{line}");
    }
    let step = drive.line(&requesting(&[]));
    assert_eq!(step.events, [started("g1-t1", TurnBy::Tool)]);
    assert_eq!(drive.line(&requesting(&[])).events, []);
}

#[test]
fn an_instruction_taken_back_is_not_run() {
    let mut drive = given("one", text("hi"));
    assert_eq!(drive.line(&life("one", "queued")).events, [waiting("one")]);
    assert_eq!(drive.line(&life("one", "queued")).events, []);
    assert_eq!(
        drive.line(&life("one", "cancelled")).events,
        [returned("one")]
    );
    assert_eq!(drive.line(&life("one", "cancelled")).events, []);

    let mut drive = given("two", text("hi"));
    drive.line(&life("two", "started"));
    assert_eq!(drive.line(&life("two", "cancelled")).events, []);
}

#[test]
fn an_id_of_any_form_is_ours() {
    let long = "x".repeat(200);
    for id in [
        "req-1",
        "AAAAAAAA-0000-4000-8000-00000000000A",
        long.as_str(),
    ] {
        let mut drive = given(id, text("hi"));
        assert_eq!(drive.sent.last().expect("a line")["uuid"], id);
        let step = drive.line(&life(id, "started"));
        assert_eq!(step.events[0], accepted(id));
    }
}
