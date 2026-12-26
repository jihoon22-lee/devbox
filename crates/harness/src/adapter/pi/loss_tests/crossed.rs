//! A run that crosses a prompt whose response was lost.

use super::*;

/// An instruction whose response was lost, and a run that begins.
fn crossed() -> (Drive, Step) {
    let mut drive = chat();
    let prompt = instruct(&mut drive, "i1", "go");
    lose(&mut drive);
    let begun = fed(&mut drive, event("agent_start"));
    assert_eq!(turn_of(&begun).1, TurnBy::User);
    let instruction = "i1".into();
    assert_eq!(begun.events[1..], [Event::Waiting { instruction }]);
    (drive, prompt)
}

fn user(text: &str) -> Value {
    json!({"type": "message_start", "message": {"role": "user", "content": text}})
}

/// Whether the end of the run says that it is not known whether the instruction arrived.
fn unsure(drive: &mut Drive) -> bool {
    let over = fed(drive, event("agent_settled"));
    assert!(ended(&over), "{over:?}");
    let notice = |event: &Event| {
        matches!(event, Event::Item(update)
            if matches!(&update.body, ChatItemBody::Notice { text, .. }
                if text.starts_with("보낸 지시가 전달됐는지")))
    };
    let told = over.events.iter().any(notice);
    assert_eq!(told, over.events.contains(&accepted("i1")), "{over:?}");
    drive.owes_nothing();
    told
}

#[test]
fn a_guessed_instruction_is_accepted_only_by_a_line_that_names_it() {
    let answer = json!({"type": "message_update",
        "assistantMessageEvent": {"type": "text_delta", "contentIndex": 0, "delta": "x"}});
    let not = |step: Step| assert!(!step.events.contains(&accepted("i1")), "{step:?}");

    // The run is one of Pi's own that crossed it.
    let (mut drive, prompt) = crossed();
    not(fed(&mut drive, answer.clone()));
    let refused = json!({"type": "response", "id": sent(&prompt)[0]["id"],
        "command": "prompt", "success": false, "error": "Agent is already processing"});
    let instruction = "i1".into();
    let returned = Event::Returned { instruction };
    assert_eq!(fed(&mut drive, refused).events, [returned]);
    assert!(!unsure(&mut drive));

    // Nothing names it, also not what an extension says.
    let (mut drive, _) = crossed();
    not(fed(&mut drive, user("from an extension")));
    not(fed(&mut drive, answer.clone()));
    assert!(unsure(&mut drive));

    // Its message, or its response.
    let (mut drive, _) = crossed();
    assert_eq!(fed(&mut drive, user("go")).events, [accepted("i1")]);
    assert!(!unsure(&mut drive));
    let (mut drive, prompt) = crossed();
    let started = response(&prompt, json!({"disposition": "started"}));
    assert_eq!(fed(&mut drive, started).events, []);
    let step = fed(&mut drive, answer);
    assert_eq!(step.events[0], accepted("i1"));
    assert!(!unsure(&mut drive));
}

#[test]
fn a_late_start_then_a_stop_settles_the_waiting_prompt_once() {
    let (mut drive, prompt) = crossed();
    let started = response(&prompt, json!({"disposition": "started"}));
    assert_eq!(fed(&mut drive, started).events, []);
    drive.adapter = super::super::Pi
        .load(&drive.adapter.save())
        .expect("reload");
    let over = fed(
        &mut drive,
        json!({"type": "agent_settled", "aborted": true}),
    );
    assert!(
        matches!(&over.events[..],
            [Event::Item(update), accepted_first, Event::TurnEnded { end: TurnEnd::Interrupted, .. }]
            if matches!(&update.body, ChatItemBody::Notice { text, .. }
                if text.starts_with("보낸 지시가 전달됐는지")) && *accepted_first == accepted("i1")
                && update.turn.as_deref() == Some("g1-t1")
        ),
        "{over:?}"
    );
    assert_eq!(
        drive
            .trace
            .iter()
            .map(|(_, step)| asked(step, "prompt").len())
            .sum::<usize>(),
        1
    );
    drive.owes_nothing();
}

#[test]
fn a_queued_steer_takes_the_only_echo_before_a_guessed_prompt() {
    let (mut drive, _) = crossed();
    queued(&mut drive, "go");
    fed(&mut drive, json!({"type": "queue_update", "steering": []}));
    assert_eq!(fed(&mut drive, user("go")).events, [accepted("go")]);
    assert!(unsure(&mut drive));
}
