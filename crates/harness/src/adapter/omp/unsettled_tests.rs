//! Every instruction gets an end, also when lines were lost around a stop, and nothing omp may
//! have given back is told as in the conversation.

use super::open_tests::{Drive, FRESH, state, written};
use super::stop_tests::{confirm, result, running, stop, types};
use super::turn_tests::read::{chat, command, fed, instruct, response};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};

/// `events` as short words, without items other than the notices.
fn said(events: &[Event]) -> Vec<String> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::Waiting { instruction } => Some(format!("waiting {instruction}")),
            Event::Accepted { instruction } => Some(format!("accepted {instruction}")),
            Event::Returned { instruction } => Some(format!("returned {instruction}")),
            Event::Finished { instruction } => Some(format!("finished {instruction}")),
            Event::TurnStarted { by, .. } => Some(format!("turn {by:?}")),
            Event::TurnEnded { end, .. } => Some(format!("end {end:?}")),
            Event::AnswerFailed { .. } => Some("answer failed".into()),
            Event::Item(update) => match &update.body {
                ChatItemBody::Notice { .. } => Some("notice".into()),
                ChatItemBody::User { text, .. } => Some(format!("user {text}")),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

fn streaming(yes: bool) -> Value {
    let mut data = state(FRESH);
    data["isStreaming"] = yes.into();
    data["isSettled"] = (!yes).into();
    data
}

/// Answers the `get_state` that `question` wrote.
fn now(drive: &mut Drive, question: &Step, yes: bool) -> Step {
    let line = written(question)
        .into_iter()
        .find(|line| line["type"] == "get_state");
    let id = line.expect("a question")["id"].clone();
    let answer = json!({"type": "response", "id": id, "command": "get_state",
        "success": true, "data": streaming(yes)});
    fed(drive, answer)
}

fn lose(drive: &mut Drive) -> Step {
    drive.step(Input::Lost)
}

fn steer(drive: &mut Drive, turn: &str, id: &str, text: &str) -> Step {
    let content = ChatContent::Text {
        text: text.into(),
        images: vec![],
    };
    let turn = turn.into();
    command(
        drive,
        Command::Steer {
            id: id.into(),
            turn,
            content,
        },
    )
}

fn queue(drive: &mut Drive, texts: &[&str]) -> Step {
    fed(
        drive,
        json!({"type": "queue_update", "steering": texts, "followUp": []}),
    )
}

/// A turn with the steer `s1` ("one") that omp has queued.
fn waiting() -> (Drive, String, Step) {
    let (mut drive, turn, sent) = running();
    let steered = steer(&mut drive, &turn, "s1", "one");
    queue(&mut drive, &["one"]);
    let step = fed(&mut drive, response(&steered));
    assert_eq!(said(&step.events), ["waiting s1"]);
    (drive, turn, sent)
}

fn stop_written(drive: &mut Drive, turn: &str) -> Step {
    let step = stop(drive, turn);
    drive.step(Input::Wrote(step.writes[0].id));
    step
}

fn given_back(drive: &mut Drive, stopped: &Step, more: Value) -> Step {
    let mut answer = response(stopped);
    answer["data"] = json!({"steering": [], "followUp": []});
    for (name, value) in more.as_object().expect("an object") {
        answer["data"][name] = value.clone();
    }
    fed(drive, answer)
}

fn ended_run(drive: &mut Drive, sent: &Step, status: &str) -> Vec<String> {
    let mut told = said(&fed(drive, json!({"type": "agent_end", "yielded": true})).events);
    told.extend(said(&fed(drive, result(sent, status)).events));
    told
}

#[test]
fn a_steer_put_in_unheard_ends_with_the_stop() {
    let (mut drive, turn, sent) = waiting();
    let lost = lose(&mut drive);
    now(&mut drive, &lost, true);
    let stopped = stop_written(&mut drive, &turn);
    queue(&mut drive, &[]);
    let step = given_back(&mut drive, &stopped, json!({}));
    assert_eq!(said(&step.events), ["notice", "accepted s1"]);
    assert_eq!(ended_run(&mut drive, &sent, "aborted"), ["end Interrupted"]);
}

#[test]
fn a_steer_put_in_unheard_ends_once_omp_rests() {
    let (mut drive, _, sent) = waiting();
    let lost = lose(&mut drive);
    now(&mut drive, &lost, true);
    let ended = ended_run(&mut drive, &sent, "completed");
    assert_eq!(ended, ["accepted i1", "end Completed"]);
    let asked = fed(&mut drive, json!({"type": "session_settled"}));
    let step = now(&mut drive, &asked, false);
    assert_eq!(said(&step.events), ["notice", "accepted s1", "finished s1"]);
}

#[test]
fn a_steer_a_truncated_answer_leaves_out_gets_an_end() {
    let (mut drive, turn, _) = waiting();
    let stopped = stop_written(&mut drive, &turn);
    let step = given_back(&mut drive, &stopped, json!({"truncated": true}));
    assert_eq!(said(&step.events), ["notice", "accepted s1"]);
}

#[test]
fn a_steer_sent_after_the_stop_still_waits() {
    let (mut drive, turn, _) = waiting();
    let stopped = stop_written(&mut drive, &turn);
    let later = steer(&mut drive, &turn, "s2", "two");
    queue(&mut drive, &[]);
    queue(&mut drive, &["two"]);
    fed(&mut drive, response(&later));
    let step = given_back(&mut drive, &stopped, json!({"steering": [{"text": "one"}]}));
    assert_eq!(said(&step.events), ["returned s1"]);
}

#[test]
fn a_lost_answer_of_a_stop_tells_nothing_as_surely_arrived() {
    let (mut drive, turn, sent) = waiting();
    stop_written(&mut drive, &turn);
    let lost = lose(&mut drive);
    // No run is opened from what was known before the loss.
    let step = fed(&mut drive, result(&sent, "aborted"));
    assert_eq!(said(&step.events), ["end Interrupted"]);
    let step = now(&mut drive, &lost, false);
    assert_eq!(said(&step.events), ["notice", "accepted s1", "finished s1"]);
}

/// An instruction whose run omp's own run crossed, and the loss that hid the start of that run.
fn crossed() -> (Drive, Step, Step) {
    let mut drive = chat();
    let sent = instruct(&mut drive, "i1", "ours");
    let lost = lose(&mut drive);
    let piece = json!({"type": "message_update", "assistantMessageEvent":
        {"type": "text_delta", "contentIndex": 0, "delta": "not ours "}});
    let step = fed(&mut drive, piece);
    assert_eq!(said(&step.events), ["turn User", "waiting i1"]);
    (drive, sent, lost)
}

fn refusal(sent: &Step) -> Value {
    let mut line = response(sent);
    line["success"] = false.into();
    line["error"] = "Agent is already processing. Use steer() or followUp().".into();
    line
}

#[test]
fn a_refused_instruction_is_not_told_as_accepted_after_a_loss() {
    let (mut drive, sent, lost) = crossed();
    let step = fed(&mut drive, refusal(&sent));
    assert_eq!(said(&step.events), ["returned i1"]);
    // The turn is omp's own: its end ends it, and nothing more is said of i1.
    now(&mut drive, &lost, true);
    let step = fed(&mut drive, json!({"type": "agent_end", "yielded": true}));
    assert_eq!(said(&step.events), ["end Completed"]);
}

#[test]
fn a_held_instruction_is_accepted_only_by_a_line_that_names_it() {
    let mine = json!({"type": "message_start",
        "message": {"role": "user", "content": [{"type": "text", "text": "ours"}]}});

    // The response says only that omp has the text. Its message is drawn once, by the actor.
    let (mut drive, sent, _) = crossed();
    let step = fed(&mut drive, response(&sent));
    assert_eq!(said(&step.events), Vec::<String>::new());
    let step = fed(&mut drive, mine.clone());
    assert_eq!(said(&step.events), ["accepted i1"]);

    let (mut drive, sent, lost) = crossed();
    now(&mut drive, &lost, true);
    fed(&mut drive, json!({"type": "agent_end", "yielded": true}));
    let step = fed(&mut drive, result(&sent, "completed"));
    assert_eq!(said(&step.events), ["accepted i1", "end Completed"]);

    let (mut drive, _, _) = crossed();
    let step = fed(&mut drive, mine);
    assert_eq!(said(&step.events), ["accepted i1"]);
}

#[test]
fn a_run_after_a_lost_end_does_not_keep_the_turn_open() {
    let (mut drive, _, _) = running();
    let lost = lose(&mut drive);
    now(&mut drive, &lost, true);
    let step = fed(&mut drive, json!({"type": "agent_end", "yielded": true}));
    assert_eq!(types(&step), ["get_state"]);
    let asked = now(&mut drive, &step, false);
    assert_eq!(types(&asked), ["get_last_assistant_text"]);
}

#[test]
fn a_stop_after_a_loss_asks_how_the_turn_is() {
    let (mut drive, turn, _) = running();
    let lost = lose(&mut drive);
    now(&mut drive, &lost, true);
    let stopped = stop_written(&mut drive, &turn);
    let step = given_back(&mut drive, &stopped, json!({}));
    assert_eq!(types(&step), ["get_state"]);
}

/// An approval of omp itself, not of a call made inside another.
fn approval(id: &str) -> Value {
    json!({"type": "extension_ui_request", "id": id, "method": "select", "approval": true,
        "toolCallId": "x1", "title": "Allow tool: bash\nCommand: ls",
        "options": ["Approve", "Deny"]})
}

fn card(step: &Step) -> String {
    let of = |event: &Event| match event {
        Event::Item(update) => match &update.body {
            ChatItemBody::Request(request) => Some(request.id.clone()),
            _ => None,
        },
        _ => None,
    };
    step.events.iter().find_map(of).expect("a card")
}

fn answer(drive: &mut Drive, request: &str, choice: ChatChoice) -> Step {
    let answer = ChatAnswer::Choice { choice };
    let request = request.into();
    command(drive, Command::Answer { request, answer })
}

#[test]
fn nothing_is_allowed_while_a_stop_is_on_its_way() {
    for (asked, allow) in [
        (approval("u1"), ChatChoice::AllowOnce),
        (confirm("u1"), ChatChoice::Accept),
    ] {
        let (mut drive, turn, _) = running();
        let request = card(&fed(&mut drive, asked));
        stop(&mut drive, &turn);
        let step = answer(&mut drive, &request, allow);
        assert_eq!(said(&step.events), ["answer failed"]);
        assert_eq!(step.writes, []);
        let step = answer(&mut drive, &request, ChatChoice::Refuse);
        assert_eq!(step.writes.len(), 1, "{step:?}");
    }
}

#[test]
fn a_run_a_stop_killed_is_not_completed() {
    let mut drive = chat();
    fed(&mut drive, json!({"type": "agent_start"}));
    let message = json!({"role": "assistant", "content": [], "stopReason": "aborted"});
    fed(
        &mut drive,
        json!({"type": "message_start", "message": message}),
    );
    fed(
        &mut drive,
        json!({"type": "message_end", "message": message}),
    );
    let step = fed(&mut drive, json!({"type": "agent_end", "yielded": true}));
    assert_eq!(said(&step.events), ["end Interrupted"]);
}

#[test]
fn a_steer_written_after_one_stop_is_not_after_the_next() {
    let mut handed = crate::adapter::rpc::handed::Handed::default();
    handed.sent("s1", "one");
    handed.numbered("s1", 3);
    handed.sent("s2", "two");
    handed.numbered("s2", 7);
    handed.queue(&["one".to_owned(), "two".to_owned()]);
    // Each stop takes only what was written before it.
    assert_eq!(handed.rest_before(5), ["s1"]);
    assert_eq!(handed.rest_before(9), ["s2"]);
}

/// The `prompt_result` of what `sent` wrote, for a run that the model took part in.
fn invoked(sent: &Step, status: &str) -> Value {
    let mut line = result(sent, status);
    line["agentInvoked"] = true.into();
    line
}

#[test]
fn what_left_the_queue_unheard_is_not_surely_arrived_after_a_loss() {
    let (mut drive, turn, sent) = waiting();
    stop_written(&mut drive, &turn);
    queue(&mut drive, &[]);
    let lost = lose(&mut drive);
    fed(&mut drive, invoked(&sent, "aborted"));
    // A run of omp's own ends before the lost stop is settled.
    fed(&mut drive, json!({"type": "agent_start"}));
    now(&mut drive, &lost, true);
    let step = fed(&mut drive, json!({"type": "agent_end", "yielded": true}));
    assert_eq!(said(&step.events), ["end Completed"]);
    let asked = fed(&mut drive, json!({"type": "session_settled"}));
    let step = now(&mut drive, &asked, false);
    assert_eq!(said(&step.events), ["notice", "accepted s1", "finished s1"]);
}

#[test]
fn a_refusal_heard_only_by_its_result_is_a_refusal() {
    for state_first in [true, false] {
        let mut drive = chat();
        let sent = instruct(&mut drive, "i1", "ours");
        let lost = lose(&mut drive);
        if state_first {
            now(&mut drive, &lost, true);
        }
        let mut refused = result(&sent, "error");
        refused["agentInvoked"] = false.into();
        refused["error"]["message"] = "Agent is already processing.".into();
        let step = fed(&mut drive, refused);
        assert_eq!(said(&step.events), ["returned i1"], "{state_first}");
    }
}

#[test]
fn a_stop_written_after_the_question_is_not_given_up_by_its_answer() {
    let (mut drive, turn, sent) = running();
    let lost = lose(&mut drive);
    let steered = steer(&mut drive, &turn, "s3", "three");
    let stopped = stop_written(&mut drive, &turn);
    fed(&mut drive, json!({"type": "agent_end", "yielded": true}));
    fed(&mut drive, invoked(&sent, "completed"));
    now(&mut drive, &lost, false);
    fed(&mut drive, json!({"type": "agent_start"}));
    queue(&mut drive, &["three"]);
    fed(&mut drive, response(&steered));
    let back = json!({"steering": [{"text": "three"}]});
    let step = given_back(&mut drive, &stopped, back);
    assert_eq!(said(&step.events), ["returned s3"]);
}

#[test]
fn what_ran_is_not_told_as_given_back_after_a_loss() {
    for status in ["aborted", "error"] {
        let (mut drive, turn, sent) = running();
        let first = steer(&mut drive, &turn, "s1", "one");
        let second = steer(&mut drive, &turn, "s2", "two");
        // The `queue_update` lines are lost.
        let lost = lose(&mut drive);
        now(&mut drive, &lost, true);
        fed(&mut drive, response(&first));
        fed(&mut drive, response(&second));
        fed(&mut drive, invoked(&sent, "completed"));
        let step = fed(&mut drive, invoked(&second, status));
        assert_eq!(said(&step.events), ["notice", "accepted s2"], "{status}");
    }
}

#[test]
fn an_instruction_nothing_named_is_told_as_unsure_once_omp_rests() {
    let (mut drive, turn, _) = running();
    let steered = steer(&mut drive, &turn, "s1", "one");
    let lost = lose(&mut drive);
    now(&mut drive, &lost, true);
    fed(&mut drive, response(&steered));
    fed(&mut drive, json!({"type": "agent_end", "yielded": true}));
    let asked = fed(&mut drive, json!({"type": "session_settled"}));
    let asked = now(&mut drive, &asked, false);
    let mut answer = response(&asked);
    answer["data"] = json!({"text": "done"});
    let step = fed(&mut drive, answer);
    assert_eq!(said(&step.events), ["notice", "accepted i1", "end Quiet"]);
    let asked = fed(&mut drive, json!({"type": "session_settled"}));
    let step = now(&mut drive, &asked, false);
    assert_eq!(said(&step.events), ["notice", "accepted s1", "finished s1"]);
}

#[test]
fn after_a_loss_that_is_settled_a_message_is_taken_as_without_one() {
    let mut drive = chat();
    let lost = lose(&mut drive);
    now(&mut drive, &lost, false);
    let sent = instruct(&mut drive, "i1", "ours");
    fed(&mut drive, response(&sent));
    fed(&mut drive, json!({"type": "agent_start"}));
    // An extension changed the text.
    let message = json!({"role": "user", "content": [{"type": "text", "text": "changed"}]});
    let step = fed(
        &mut drive,
        json!({"type": "message_start", "message": message}),
    );
    assert_eq!(said(&step.events), ["accepted i1"]);
}

#[test]
fn a_message_said_twice_is_the_latest_instructions() {
    let mut drive = chat();
    let mine = json!({"type": "message_start",
        "message": {"role": "user", "content": [{"type": "text", "text": "ours"}]}});
    let sent = instruct(&mut drive, "i1", "ours");
    fed(&mut drive, response(&sent));
    fed(&mut drive, json!({"type": "agent_start"}));
    fed(&mut drive, mine.clone());
    fed(&mut drive, json!({"type": "agent_end", "yielded": true}));
    fed(&mut drive, result(&sent, "completed"));
    instruct(&mut drive, "i2", "ours");
    lose(&mut drive);
    fed(&mut drive, json!({"type": "agent_start"}));
    let step = fed(&mut drive, mine);
    assert_eq!(said(&step.events), ["accepted i2"]);
}

#[test]
fn a_stop_written_after_the_last_text_was_asked_still_gives_back() {
    let (mut drive, turn, _) = running();
    let lost = lose(&mut drive);
    let asked = now(&mut drive, &lost, false);
    steer(&mut drive, &turn, "s1", "one");
    let stopped = stop_written(&mut drive, &turn);
    let mut answer = response(&asked);
    answer["data"] = json!({"text": "done"});
    fed(&mut drive, answer);
    let step = given_back(&mut drive, &stopped, json!({"steering": [{"text": "one"}]}));
    assert_eq!(said(&step.events), ["returned s1"]);
}
