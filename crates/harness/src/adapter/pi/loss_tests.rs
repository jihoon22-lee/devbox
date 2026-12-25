//! What lines that were lost or not written must not do: a cancel without its abort, a steer
//! that runs twice, a turn or a waiting steer that stays open, and the wrong run for a prompt.

use super::open_tests::{Drive, FRESH, state};
use super::turn_tests::{begun, chat, command, fed, instruct, response, sent};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};

fn confirm(id: &str) -> Value {
    json!({"type": "extension_ui_request", "id": id, "method": "confirm", "title": "Sure?"})
}

fn cancel(id: &str) -> Value {
    json!({"type": "extension_ui_response", "id": id, "cancelled": true})
}

fn event(kind: &str) -> Value {
    json!({"type": kind})
}

fn turn_of(step: &Step) -> (String, TurnBy) {
    match step.events.first() {
        Some(Event::TurnStarted { turn, by, .. }) => (turn.clone(), *by),
        _ => panic!("{step:?}"),
    }
}

/// A turn of `i1` whose run has begun.
fn running() -> (Drive, String) {
    let mut drive = chat();
    let (turn, _) = turn_of(&begun(&mut drive, "i1", "go"));
    fed(&mut drive, event("agent_start"));
    (drive, turn)
}

fn stop(drive: &mut Drive, turn: &str) -> Step {
    command(drive, Command::Interrupt { turn: turn.into() })
}

fn wrote(drive: &mut Drive, step: &Step, n: usize) -> Step {
    drive.step(Input::Wrote(step.writes[n].id))
}

fn unsent(drive: &mut Drive, step: &Step, n: usize) -> Step {
    drive.step(Input::NotWritten(step.writes[n].id))
}

fn answer(drive: &mut Drive, request: &str) -> Step {
    let choice = ChatAnswer::Choice {
        choice: ChatChoice::Accept,
    };
    command(
        drive,
        Command::Answer {
            request: request.into(),
            answer: choice,
        },
    )
}

/// The commands of `step` with this name.
fn asked(step: &Step, name: &str) -> Vec<Value> {
    let mut lines = sent(step);
    lines.retain(|line| line["type"] == name);
    lines
}

/// The successful response to the command of `step` with this name.
fn answered(drive: &mut Drive, step: &Step, name: &str, data: Value) -> Step {
    let [line] = &asked(step, name)[..] else {
        panic!("{step:?}");
    };
    let line = json!({"type": "response", "id": line["id"], "command": name, "success": true,
        "data": data});
    fed(drive, line)
}

/// Lines are lost; the step asks for the state.
fn lose(drive: &mut Drive) -> Step {
    drive.step(Input::Lost)
}

fn found(drive: &mut Drive, lost: &Step, streaming: bool) -> Step {
    let mut data = state(FRESH, "/w/s.jsonl", 2);
    data["isStreaming"] = streaming.into();
    answered(drive, lost, "get_state", data)
}

fn closed(request: &str) -> Event {
    Event::RequestClosed {
        request: request.into(),
    }
}

fn accepted(id: &str) -> Event {
    Event::Accepted {
        instruction: id.into(),
    }
}

fn ended(step: &Step) -> bool {
    let end = |event: &Event| matches!(event, Event::TurnEnded { .. });
    step.events.iter().any(end)
}

/// A steer that Pi has queued.
fn queued(drive: &mut Drive, id: &str) {
    let step = command(
        drive,
        Command::Steer {
            id: id.into(),
            turn: String::new(),
            content: ChatContent::Text { text: id.into() },
        },
    );
    fed(
        drive,
        json!({"type": "queue_update", "steering": [id], "followUp": []}),
    );
    fed(drive, response(&step, json!({"disposition": "queued"})));
}

#[test]
fn a_dialog_is_cancelled_only_once_the_abort_is_written() {
    let (mut drive, turn) = running();
    fed(&mut drive, confirm("u1"));
    let step = stop(&mut drive, &turn);
    assert_eq!(step.events, []);
    assert_eq!(asked(&step, "extension_ui_response"), [] as [Value; 0]);
    let cancelled = wrote(&mut drive, &step, 1);
    assert_eq!(sent(&cancelled), [cancel("u1")]);
    assert_eq!(cancelled.events, [closed("g1-u1")]);
    // A cancel that does not arrive is written once more.
    assert_eq!(sent(&unsent(&mut drive, &cancelled, 0)), [cancel("u1")]);
    drive.end();
}

#[test]
fn a_stop_that_was_not_written_cancels_nothing() {
    let (mut drive, turn) = running();
    fed(&mut drive, confirm("u1"));
    let step = stop(&mut drive, &turn);
    let again = unsent(&mut drive, &step, 0);
    assert_eq!(asked(&again, "extension_ui_response"), [] as [Value; 0]);
    let failed = unsent(&mut drive, &step, 1);
    assert_eq!(failed.events, [Event::InterruptFailed { turn }]);
    assert_eq!(failed.writes, []);
    let step = answer(&mut drive, "g1-u1");
    assert_eq!(sent(&step)[0]["confirmed"], true);
    wrote(&mut drive, &step, 0);
    drive.end();
}

#[test]
fn a_dialog_that_comes_before_the_abort_is_written_is_shown() {
    for written in [true, false] {
        let (mut drive, turn) = running();
        let step = stop(&mut drive, &turn);
        let shown = fed(&mut drive, confirm("u1"));
        assert!(matches!(shown.events[..], [Event::Item(_)]), "{shown:?}");
        assert_eq!(shown.writes, []);
        if written {
            let cancelled = wrote(&mut drive, &step, 1);
            assert_eq!(sent(&cancelled), [cancel("u1")]);
        } else {
            unsent(&mut drive, &step, 1);
            let answered = answer(&mut drive, "g1-u1");
            assert_eq!(sent(&answered).len(), 1);
            wrote(&mut drive, &answered, 0);
        }
        drive.end();
    }
}

#[test]
fn lines_lost_before_the_abort_was_written_do_not_drop_the_cancel() {
    let (mut drive, turn) = running();
    fed(&mut drive, confirm("u1"));
    let step = stop(&mut drive, &turn);
    lose(&mut drive);
    let cancelled = wrote(&mut drive, &step, 1);
    assert_eq!(sent(&cancelled), [cancel("u1")]);
    drive.end();
}

#[test]
fn a_second_answer_on_the_way_is_not_written() {
    let (mut drive, _) = running();
    fed(&mut drive, confirm("u1"));
    let first = answer(&mut drive, "g1-u1");
    assert_eq!(answer(&mut drive, "g1-u1"), Step::default());
    let failed = unsent(&mut drive, &first, 0);
    let request = "g1-u1".to_owned();
    assert!(
        matches!(&failed.events[..], [Event::AnswerFailed { request: of, .. }] if *of == request),
        "{failed:?}"
    );
    // The card is open again and takes another answer.
    let again = answer(&mut drive, "g1-u1");
    assert_eq!(sent(&again).len(), 1);
    wrote(&mut drive, &again, 0);
    drive.end();
}

#[test]
fn an_answer_that_fails_after_a_stop_says_nothing() {
    let (mut drive, turn) = running();
    fed(&mut drive, confirm("u1"));
    let first = answer(&mut drive, "g1-u1");
    let step = stop(&mut drive, &turn);
    let cancelled = wrote(&mut drive, &step, 1);
    assert_eq!(cancelled.events, [closed("g1-u1")]);
    assert_eq!(unsent(&mut drive, &first, 0).events, []);
    drive.end();
}

#[test]
fn an_answer_that_fails_after_its_turn_ended_keeps_the_contract() {
    let (mut drive, _) = running();
    fed(&mut drive, confirm("u1"));
    let first = answer(&mut drive, "g1-u1");
    fed(
        &mut drive,
        json!({"type": "agent_settled", "aborted": false}),
    );
    assert_eq!(unsent(&mut drive, &first, 0).events, []);
    drive.owes_nothing();
}

#[test]
fn a_steer_is_not_returned_from_a_queue_that_may_be_old() {
    for heard_again in [false, true] {
        let (mut drive, _) = running();
        queued(&mut drive, "s1");
        let lost = lose(&mut drive);
        if heard_again {
            fed(
                &mut drive,
                json!({"type": "queue_update", "steering": ["s1"], "followUp": []}),
            );
        }
        let data = state("b2222222-2222-4333-8444-555555555555", "/w/t.jsonl", 0);
        let step = answered(&mut drive, &lost, "get_state", data);
        let returned = Event::Returned {
            instruction: "s1".into(),
        };
        // One that stands there still may run all the same.
        assert!(!step.events.contains(&returned), "{step:?}");
        assert_eq!(
            step.events.contains(&accepted("s1")),
            !heard_again,
            "{step:?}"
        );
        drive.end();
    }
}

#[test]
fn a_last_answer_that_was_lost_is_asked_for_again() {
    let (mut drive, _) = running();
    let lost = lose(&mut drive);
    let first = found(&mut drive, &lost, false);
    assert_eq!(asked(&first, "get_last_assistant_text").len(), 1);
    let lost = lose(&mut drive);
    let second = found(&mut drive, &lost, false);
    let step = answered(
        &mut drive,
        &second,
        "get_last_assistant_text",
        json!({"text": "done"}),
    );
    assert!(ended(&step), "{step:?}");
    drive.end();
}

#[test]
fn a_queue_that_was_not_given_back_is_asked_for_again() {
    let (mut drive, _) = running();
    queued(&mut drive, "s1");
    let settled = fed(
        &mut drive,
        json!({"type": "agent_settled", "aborted": true}),
    );
    assert_eq!(asked(&settled, "clear_queue").len(), 1);
    let lost = lose(&mut drive);
    let again = found(&mut drive, &lost, false);
    let data = json!({"steering": ["s1"], "followUp": []});
    let step = answered(&mut drive, &again, "clear_queue", data);
    let returned = Event::Returned {
        instruction: "s1".into(),
    };
    assert_eq!(step.events, [returned]);
    drive.end();
}

#[test]
fn a_run_after_a_lost_response_is_the_prompts() {
    let mut drive = chat();
    instruct(&mut drive, "i1", "go");
    lose(&mut drive);
    let begun = fed(&mut drive, event("agent_start"));
    assert_eq!(turn_of(&begun).1, TurnBy::User);
    let said = fed(
        &mut drive,
        json!({"type": "message_start", "message": {"role": "user", "content": "go"}}),
    );
    assert_eq!(said.events, [accepted("i1")]);
    drive.end();
}

#[test]
fn a_prompt_written_after_the_state_question_keeps_its_answer() {
    let message = json!({"type": "message_update",
        "assistantMessageEvent": {"type": "text_delta", "contentIndex": 0, "delta": "x"}});
    for seen in [None, Some(event("agent_start")), Some(message)] {
        let mut drive = chat();
        let lost = lose(&mut drive);
        let prompt = instruct(&mut drive, "i1", "go");
        let begun = match &seen {
            Some(line) => fed(&mut drive, line.clone()),
            None => found(&mut drive, &lost, true),
        };
        assert_eq!(turn_of(&begun).1, TurnBy::Tool, "{seen:?}");
        let refused = json!({"type": "response", "id": sent(&prompt)[0]["id"],
            "command": "prompt", "success": false, "error": "Agent is already processing"});
        let returned = Event::Returned {
            instruction: "i1".into(),
        };
        assert_eq!(fed(&mut drive, refused).events, [returned], "{seen:?}");
        drive.end();
    }
}

/// No recording shows an idle state between `started` and `agent_start`, so one is not believed
/// by itself.
#[test]
fn a_run_not_seen_yet_ends_only_at_the_second_idle_state() {
    let mut drive = chat();
    begun(&mut drive, "i1", "go");
    let lost = lose(&mut drive);
    let again = found(&mut drive, &lost, false);
    assert_eq!(again.events, []);
    assert_eq!(asked(&again, "get_state").len(), 1, "{again:?}");
    let then = found(&mut drive, &again, false);
    assert_eq!(asked(&then, "get_last_assistant_text").len(), 1);
    drive.end();
}

#[test]
fn a_run_that_starts_after_the_idle_state_is_not_ended() {
    let (mut drive, _) = running();
    let lost = lose(&mut drive);
    let idle = found(&mut drive, &lost, false);
    fed(&mut drive, event("agent_start"));
    let step = answered(
        &mut drive,
        &idle,
        "get_last_assistant_text",
        json!({"text": "earlier"}),
    );
    assert_eq!(step.events, []);
    drive.end();
}

#[test]
fn a_dialog_that_came_before_its_start_was_found_is_stopped_with_it() {
    let mut drive = chat();
    let lost = lose(&mut drive);
    fed(&mut drive, confirm("u1"));
    let (turn, _) = turn_of(&found(&mut drive, &lost, true));
    let step = stop(&mut drive, &turn);
    let cancelled = wrote(&mut drive, &step, 1);
    assert_eq!(sent(&cancelled), [cancel("u1")]);
    assert_eq!(cancelled.events, [closed("g1-u1")]);
    drive.end();
}

#[test]
fn an_answer_that_was_shown_is_not_shown_again() {
    // Pi trims what it gives as its last answer, and may join its blocks differently.
    for (blocks, last) in [
        (&["First words. "][..], "First words."),
        (&["one", "two"][..], "onetwo"),
    ] {
        let (mut drive, _) = running();
        let content: Vec<Value> = blocks
            .iter()
            .map(|text| json!({"type": "text", "text": text}))
            .collect();
        for (at, text) in blocks.iter().enumerate() {
            let piece = json!({"type": "text_delta", "contentIndex": at, "delta": text});
            fed(
                &mut drive,
                json!({"type": "message_update", "assistantMessageEvent": piece}),
            );
        }
        fed(
            &mut drive,
            json!({"type": "message_end",
                "message": {"role": "assistant", "content": content, "stopReason": "toolUse"}}),
        );
        let lost = lose(&mut drive);
        let idle = found(&mut drive, &lost, false);
        let data = json!({"text": last});
        let step = answered(&mut drive, &idle, "get_last_assistant_text", data);
        let shown = |event: &Event| matches!(event, Event::Item(_));
        assert!(!step.events.iter().any(shown), "{step:?}");
        drive.end();
    }
}

#[test]
fn a_preset_with_characters_that_cannot_be_seen_can_only_be_refused() {
    for (prefill, complete) in [
        ("a\r\nb\tc", true),
        ("ls\u{202e} x", false),
        ("x\r\u{1b}[2K; rm -rf ~", false),
    ] {
        let (mut drive, _) = running();
        let step = fed(
            &mut drive,
            json!({"type": "extension_ui_request", "id": "u1", "method": "editor",
                "title": "Edit", "prefill": prefill}),
        );
        let [Event::Item(update)] = &step.events[..] else {
            panic!("{step:?}");
        };
        let ChatItemBody::Request(request) = &update.body else {
            panic!("{update:?}");
        };
        assert_eq!(request.complete, complete, "{prefill:?}");
    }
}

#[test]
fn a_steer_whose_message_was_lost_ends_with_an_ordinary_stop() {
    let (mut drive, turn) = running();
    queued(&mut drive, "s1");
    // The lines that put it into the conversation are among the lost ones.
    let lost = lose(&mut drive);
    found(&mut drive, &lost, true);
    let step = stop(&mut drive, &turn);
    wrote(&mut drive, &step, 1);
    fed(
        &mut drive,
        json!({"type": "queue_update", "steering": [], "followUp": []}),
    );
    let empty = json!({"steering": [], "followUp": []});
    answered(&mut drive, &step, "clear_queue", empty.clone());
    let settled = fed(
        &mut drive,
        json!({"type": "agent_settled", "aborted": true}),
    );
    let step = answered(&mut drive, &settled, "clear_queue", empty);
    let finished = Event::Finished {
        instruction: "s1".into(),
    };
    // Lines were lost and nothing names it: it is told as unsure.
    assert!(matches!(step.events[0], Event::Item(_)), "{step:?}");
    assert_eq!(step.events[1..], [accepted("s1"), finished]);
    drive.owes_nothing();
}

#[test]
fn a_queue_that_is_written_again_is_still_waited_for() {
    let (mut drive, turn) = running();
    queued(&mut drive, "s1");
    let step = stop(&mut drive, &turn);
    let lost = lose(&mut drive);
    // The line that empties the queue is written again, after the question about the state.
    let again = unsent(&mut drive, &step, 0);
    unsent(&mut drive, &step, 1);
    found(&mut drive, &lost, true);
    fed(
        &mut drive,
        json!({"type": "queue_update", "steering": [], "followUp": []}),
    );
    let data = json!({"steering": ["s1"], "followUp": []});
    let step = answered(&mut drive, &again, "clear_queue", data);
    let returned = Event::Returned {
        instruction: "s1".into(),
    };
    assert_eq!(step.events, [returned]);
    fed(
        &mut drive,
        json!({"type": "agent_settled", "aborted": false}),
    );
    drive.owes_nothing();
}

#[test]
fn a_prompt_between_two_losses_still_gets_its_run() {
    let mut drive = chat();
    lose(&mut drive);
    instruct(&mut drive, "i1", "go");
    lose(&mut drive);
    let begun = fed(&mut drive, event("agent_start"));
    assert_eq!(turn_of(&begun).1, TurnBy::User);
    let said = fed(
        &mut drive,
        json!({"type": "message_start", "message": {"role": "user", "content": "go"}}),
    );
    assert_eq!(said.events, [accepted("i1")]);
}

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
fn a_steer_that_was_not_given_back_is_told_as_unsure() {
    let (mut drive, _) = running();
    queued(&mut drive, "s1");
    let settled = fed(
        &mut drive,
        json!({"type": "agent_settled", "aborted": true}),
    );
    let empty = json!({"steering": [], "followUp": []});
    let step = answered(&mut drive, &settled, "clear_queue", empty);
    let finished = Event::Finished {
        instruction: "s1".into(),
    };
    assert!(matches!(step.events[0], Event::Item(_)), "{step:?}");
    assert_eq!(step.events[1..], [accepted("s1"), finished]);
    drive.owes_nothing();
}
