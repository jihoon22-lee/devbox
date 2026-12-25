//! What the review of this module found.

use super::*;

const EXITED: &str = "language server exited unexpectedly";

fn returned(events: &[Event]) -> bool {
    events
        .iter()
        .any(|event| matches!(event, Event::Returned { .. }))
}

fn fail(talk: &mut Talk, id: &Value, message: &str) -> Step {
    talk.line(&json!({"id": id, "error": {"code": -32603, "message": message}}))
}

fn refuse(talk: &mut Talk, request: &str) -> Step {
    talk.feed(Input::Do(Command::Answer {
        request: request.into(),
        answer: ChatAnswer::Choice {
            choice: ChatChoice::RefuseAndStop,
        },
    }))
}

fn compaction(talk: &mut Talk, status: &str) -> Vec<Event> {
    let compaction =
        json!({"sessionUpdate": "compaction_update", "compactionId": "1", "status": status});
    update(talk, compaction)
}

fn compact(talk: &mut Talk) -> Step {
    talk.feed(Input::Do(Command::Compact))
}

#[test]
fn an_accepted_instruction_is_not_given_back_after_the_end() {
    // The reply that ends the process.
    let mut talk = opened(&Antigravity);
    let write = talk.give(instruct("i1", say("hi"))).writes[0].id;
    let id = prompts(&talk)[0].clone();
    let step = fail(&mut talk, &id, EXITED);
    assert!(step.events.contains(&accepted("i1")));
    assert_eq!(step.process, Some(ProcessStep::CloseInput));
    assert!(!returned(&talk.give(Input::NotWritten(write)).events));

    // A steering request that was taken.
    let mut talk = selfrun(&OpenCode);
    hide(&mut talk);
    let write = talk.give(Input::Do(Command::Steer {
        id: "s1".into(),
        turn: "g1-t1".into(),
        content: say("more"),
    }));
    let write = write.writes[0].id;
    let step = talk.reply(json!({"outcome": "injected"}));
    assert!(step.events.contains(&accepted("s1")));
    assert_eq!(stop(&mut talk).process, Some(ProcessStep::CloseInput));
    assert!(!returned(&talk.give(Input::NotWritten(write)).events));

    // One without any sign that certainly did not arrive is still given back.
    let mut talk = opened(&OpenCode);
    hide(&mut talk);
    let write = talk.give(instruct("i1", say("hi"))).writes[0].id;
    stop(&mut talk);
    assert!(returned(&talk.give(Input::NotWritten(write)).events));
}

#[test]
fn a_dead_process_is_noticed_in_the_reply_to_compact() {
    let mut talk = asked(&Antigravity);
    let id = prompts(&talk)[0].clone();
    reply(&mut talk, &id);
    compact(&mut talk);
    let id = prompts(&talk)[1].clone();
    let step = fail(&mut talk, &id, EXITED);
    assert_eq!(step.process, Some(ProcessStep::CloseInput));
    assert_eq!(turns(&step.events).len(), 1);
    let failed = |event: &Event| matches!(event, Event::CompactFailed { .. });
    assert!(!step.events.iter().any(failed), "{:?}", step.events);
    assert_eq!(talk.wake(), secs(10));
}

#[test]
fn a_lost_reply_does_not_block_compacting() {
    // To a prompt.
    let mut talk = running(&Plain);
    talk.feed(Input::Lost);
    wake(&mut talk);
    talk.feed(instruct("i2", say("next")));
    let id = prompts(&talk)[1].clone();
    reply(&mut talk, &id);
    assert_eq!(compact(&mut talk).writes.len(), 1);

    // To a steering request, with the turn closed by silence or answered.
    for quiet in [true, false] {
        let mut talk = running(&OpenCode);
        steer(&mut talk, "s1");
        talk.feed(Input::Lost);
        if quiet {
            wake(&mut talk);
        } else {
            let id = prompts(&talk)[0].clone();
            let events = reply(&mut talk, &id);
            assert!(turns(&events).contains(&ended("g1-t1", TurnEnd::Completed)));
        }
        assert_eq!(compact(&mut talk).writes.len(), 1, "{quiet}");
    }
}

#[test]
fn a_leftover_steering_instruction_opens_one_turn() {
    let parts: [&'static dyn Part; 2] = [&PlainSteers, &OpenCode];
    for part in parts {
        let mut talk = running(part);
        steer(&mut talk, "s1");
        talk.feed(Input::Lost);
        wake(&mut talk);
        let text = update(&mut talk, answer("m2", "rest"));
        assert_eq!(turns(&text)[0], by_user("g1-t2"));
        wake(&mut talk);
        let text = update(&mut talk, answer("m3", "more"));
        assert_eq!(turns(&text), [by_tool("g1-t3")]);
    }
}

#[test]
fn a_call_that_moves_takes_the_end_sign_back() {
    for status in ["in_progress", "completed"] {
        let mut talk = selfrun(&Antigravity);
        call(&mut talk, "c1", "in_progress", Value::Null);
        usage(&mut talk, Value::Null);
        call(&mut talk, "c1", status, Value::Null);
        call(&mut talk, "c1", "completed", Value::Null);
        assert_eq!(talk.wake(), secs(20), "{status}");
    }
}

/// It outlives its turn. That the model went on past it is said by the end sign, and a refusal ends
/// the turn without one.
#[test]
fn a_command_that_goes_on_holds_no_end_back() {
    let mut talk = selfrun(&Antigravity);
    call(&mut talk, "c1", "in_progress", Value::Null);
    assert_eq!(talk.wake(), None);
    usage(&mut talk, Value::Null);
    assert_eq!(talk.wake(), secs(2));
    let events = wake(&mut talk).events;
    assert_eq!(turns(&events), [ended("g1-t1", TurnEnd::Completed)]);
    let closed = |event: &Event| matches!(event, Event::Closed { .. });
    assert!(!events.iter().any(closed), "{events:?}");
    let events = call(&mut talk, "c1", "completed", Value::Null);
    assert!(
        matches!(&events[..], [Event::Item(item)] if item.key == "g1-t1/2" && !item.open),
        "{events:?}"
    );

    let mut talk = selfrun(&Antigravity);
    call(&mut talk, "c1", "in_progress", Value::Null);
    permission(&mut talk, 2);
    refuse(&mut talk, "g1-r1");
    call(&mut talk, "c2", "failed", Value::Null);
    assert_eq!(talk.wake(), secs(2));
    assert_eq!(
        turns(&wake(&mut talk).events),
        [ended("g1-t1", TurnEnd::Interrupted)]
    );

    // What is no command ends before the model goes on.
    let mut talk = selfrun(&Antigravity);
    let tool = json!({
        "sessionUpdate": "tool_call",
        "toolCallId": "t1",
        "status": "in_progress",
        "rawInput": {"a": 1},
    });
    update(&mut talk, tool);
    usage(&mut talk, Value::Null);
    assert_eq!(talk.wake(), None);
}

#[test]
fn an_open_notice_holds_back_the_quiet_end() {
    let mut talk = selfrun(&Plain);
    compaction(&mut talk, "in_progress");
    assert_eq!(talk.wake(), None);
    compaction(&mut talk, "completed");
    assert_eq!(talk.wake(), secs(20));

    let mut talk = selfrun(&OpenCode);
    let meta = json!({"opencode/retry": {"error": {"message": "busy"}}});
    update(
        &mut talk,
        json!({"sessionUpdate": "session_info_update", "_meta": meta}),
    );
    assert_eq!(talk.wake(), None);
}

#[test]
fn an_ended_process_that_is_gone_is_not_waited_for() {
    let mut talk = selfrun(&OpenCode);
    hide(&mut talk);
    stop(&mut talk);
    talk.feed(Input::Ended {
        code: Some(0),
        signal: None,
    });
    assert_eq!(talk.wake(), None);
    assert_eq!(wake(&mut talk).process, None);
}

#[test]
fn closing_the_conversation_after_close_only_ends_the_turn() {
    let mut talk = selfrun(&OpenCode);
    stop(&mut talk);
    talk.feed(Input::Close);
    let step = talk.reply(json!({}));
    assert_eq!(turns(&step.events), [ended("g1-t1", TurnEnd::Interrupted)]);
    assert_eq!(step.writes, []);
}

fn retrying(talk: &mut Talk) {
    let meta = json!({"opencode/retry": {"error": {"message": "busy"}}});
    update(
        talk,
        json!({"sessionUpdate": "session_info_update", "_meta": meta}),
    );
}

#[test]
fn a_lost_end_of_ours_is_not_held_back_by_a_notice() {
    let parts: [&'static dyn Part; 3] = [&Plain, &OpenCode, &Antigravity];
    for part in parts {
        let mut talk = asked(part);
        let id = prompts(&talk)[0].clone();
        reply(&mut talk, &id);
        compact(&mut talk);
        talk.feed(Input::Lost);
        assert_eq!(talk.wake(), secs(60));
        let events = wake(&mut talk).events;
        assert_eq!(turns(&events), [ended("g1-t2", TurnEnd::Quiet)]);
    }
    let mut talk = running(&OpenCode);
    retrying(&mut talk);
    talk.feed(Input::Lost);
    assert_eq!(talk.wake(), secs(60));
}

#[test]
fn a_steering_reply_lost_after_its_turn_does_not_block_compacting() {
    let mut talk = running(&OpenCode);
    steer(&mut talk, "s1");
    let id = prompts(&talk)[0].clone();
    reply(&mut talk, &id);
    talk.feed(Input::Lost);
    assert_eq!(compact(&mut talk).writes.len(), 1);
}

#[test]
fn the_run_after_an_answered_turn_is_the_tools() {
    let mut talk = running(&OpenCode);
    steer(&mut talk, "s1");
    talk.feed(Input::Lost);
    let id = prompts(&talk)[0].clone();
    reply(&mut talk, &id);
    let text = update(&mut talk, answer("m2", "rest"));
    assert_eq!(turns(&text), [by_tool("g1-t2")]);
    assert_eq!(talk.wake(), secs(20));
}

#[test]
fn a_lost_reply_while_stopping_a_run_ends_the_process() {
    for resuming in [false, true] {
        let mut talk = selfrun(&OpenCode);
        call(&mut talk, "c1", "in_progress", Value::Null);
        stop(&mut talk);
        if resuming {
            talk.reply(json!({}));
        }
        assert_eq!(talk.wake(), None);
        talk.feed(Input::Lost);
        assert_eq!(talk.wake(), secs(60), "{resuming}");
        let step = wake(&mut talk);
        assert_eq!(turns(&step.events), [ended("g1-t1", TurnEnd::Interrupted)]);
        assert_eq!(step.process, Some(ProcessStep::CloseInput));
    }
}

/// Our instruction took the place of the run that was being stopped, and the reply to closing the
/// conversation never came: that blocks no later stop.
#[test]
fn a_run_after_a_lost_reply_can_be_stopped() {
    let mut talk = selfrun(&OpenCode);
    stop(&mut talk);
    talk.feed(instruct("i1", say("hi")));
    talk.feed(Input::Lost);
    let id = prompts(&talk)[0].clone();
    reply(&mut talk, &id);
    let run = update(&mut talk, answer("m2", "again"));
    assert_eq!(turns(&run), [by_tool("g1-t3")]);
    let step = talk.feed(Input::Do(Command::Interrupt {
        turn: "g1-t3".into(),
    }));
    assert_eq!(turns(&step.events), [ended("g1-t3", TurnEnd::Interrupted)]);
    let said = notices(&step.events);
    assert!(
        matches!(said.as_slice(), [(_, _, text)] if text == CANNOT),
        "{said:?}"
    );
    assert_eq!(step.process, Some(ProcessStep::CloseInput));
}

/// The reply to closing the conversation may still come, and says nothing of a later run.
#[test]
fn a_stop_that_has_to_wait_for_another_is_told_as_failed() {
    let mut talk = selfrun(&OpenCode);
    stop(&mut talk);
    let close = talk.request()["id"].clone();
    talk.feed(instruct("i1", say("hi")));
    let id = prompts(&talk)[0].clone();
    reply(&mut talk, &id);
    update(&mut talk, answer("m2", "again"));
    let stop = |talk: &mut Talk| {
        let turn = "g1-t3".into();
        talk.feed(Input::Do(Command::Interrupt { turn }))
    };
    let step = stop(&mut talk);
    let failed = Event::InterruptFailed {
        turn: "g1-t3".into(),
    };
    assert_eq!((step.events, step.writes), (vec![failed], vec![]));
    // The conversation is open again.
    talk.line(&json!({"id": close, "result": {}}));
    talk.reply(json!({}));
    assert_eq!(stop(&mut talk).events, []);
    assert_eq!(talk.asked(), "session/close");
}

/// The word that it was written, or its reply, may be among the missing lines.
#[test]
fn a_prompt_without_a_turn_is_not_waited_for_forever() {
    let begun = |compacts: bool| {
        let mut talk = asked(&Plain);
        let id = prompts(&talk)[0].clone();
        reply(&mut talk, &id);
        let step = if compacts {
            talk.give(Input::Do(Command::Compact))
        } else {
            talk.give(instruct("i2", say("more")))
        };
        let events = talk.give(Input::Lost).events;
        let started = Event::TurnStarted {
            turn: "g1-t2".into(),
            by: TurnBy::User,
            quiet: compacts,
        };
        assert_eq!(turns(&events), [started]);
        assert_eq!(talk.wake(), secs(60));
        (talk, step.writes[0].id)
    };
    for compacts in [false, true] {
        let (mut talk, write) = begun(compacts);
        assert_eq!(turns(&talk.give(Input::Wrote(write)).events), []);
        let events = wake(&mut talk).events;
        assert_eq!(turns(&events), [ended("g1-t2", TurnEnd::Quiet)]);
        assert!(!returned(&events));
        assert_eq!(talk.wake(), None);
        assert_eq!(compact(&mut talk).writes.len(), 1, "{compacts}");
    }
    // It did not arrive after all.
    let (mut talk, write) = begun(false);
    let events = talk.give(Input::NotWritten(write)).events;
    assert!(returned(&events));
    assert_eq!(turns(&events).len(), 1, "{events:?}");
    assert_eq!(talk.wake(), None);
}

/// It was taken into a turn that has ended since, so nobody has read it.
#[test]
fn a_steering_reply_after_its_turn_is_told_as_unread() {
    for lost in [false, true] {
        let mut talk = running(&OpenCode);
        steer(&mut talk, "s1");
        let steered = talk.request()["id"].clone();
        if lost {
            talk.feed(Input::Lost);
        }
        let id = prompts(&talk)[0].clone();
        reply(&mut talk, &id);
        let result = json!({"outcome": "injected"});
        let step = talk.line(&json!({"id": steered, "result": result}));
        talk.check_complete();
        assert!(step.writes.is_empty());
        let events = step.events;
        assert_eq!(events[0], accepted("s1"));
        assert_eq!(
            events[1],
            Event::Finished {
                instruction: "s1".into()
            }
        );
        let said = notices(&events);
        // With missing lines nobody knows.
        assert_eq!(said.len(), usize::from(!lost), "{said:?}");
        let unread =
            |(_, _, text): &(_, _, String)| text.starts_with("개입한 지시를 모델이 읽기 전에");
        assert!(said.iter().all(unread), "{said:?}");
    }
}

#[test]
fn a_broken_message_may_have_been_a_reply() {
    let asks = r#"{"id":"\ud83d","method":"session/request_permission","params":{"sessionId":"n1","toolCall":{"rawInput":{"command":"ls"}},"options":[{"optionId":"once","kind":"allow_once"}]}}"#;
    for line in [
        r#"{"id":3,"result":{"stop"#,
        r#"warning {"id":3,"result":{}}"#,
        asks,
    ] {
        let mut talk = running(&Plain);
        assert_eq!(talk.wake(), None);
        assert_eq!(talk.raw(line.as_bytes()), Step::default(), "{line}");
        assert_eq!(talk.wake(), secs(60), "{line}");
        let events = wake(&mut talk).events;
        assert_eq!(turns(&events), [ended("g1-t1", TurnEnd::Quiet)], "{line}");
    }
}

/// A log line of a plugin, or one that nothing is done about: a long silence after it is no end.
#[test]
fn a_line_that_is_no_message_ends_nothing() {
    for line in [
        "plain text",
        "[1]",
        "5",
        "",
        " \t",
        "{}",
        r#"{"id":99}"#,
        r#"{"method":5}"#,
    ] {
        let mut talk = running(&Plain);
        assert_eq!(talk.raw(line.as_bytes()), Step::default(), "{line}");
        assert_eq!(talk.wake(), None, "{line}");
        // Nor does it end a process whose turn is being stopped.
        let mut talk = selfrun(&OpenCode);
        stop(&mut talk);
        talk.raw(line.as_bytes());
        assert_eq!(talk.wake(), None, "{line}");
    }
    // The reply to a steering request is still waited for.
    let mut talk = running(&OpenCode);
    steer(&mut talk, "s1");
    let id = prompts(&talk)[0].clone();
    reply(&mut talk, &id);
    talk.raw(b"plain text");
    assert_eq!(compact(&mut talk).writes, []);
}

#[test]
fn a_late_steer_between_turns_finishes() {
    let mut talk = running(&Antigravity);
    steer(&mut talk, "s1");
    talk.feed(Input::Lost);
    assert_eq!(
        turns(&wake(&mut talk).events),
        [ended("g1-t1", TurnEnd::Quiet)]
    );
    let ids = prompts(&talk);
    let late = reply(&mut talk, &ids[1]);
    assert!(
        late.windows(2).any(|pair| pair
            == [
                accepted("s1"),
                Event::Finished {
                    instruction: "s1".into()
                }
            ]),
        "{late:?}"
    );
}
