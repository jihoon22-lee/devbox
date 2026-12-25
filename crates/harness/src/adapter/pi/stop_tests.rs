//! What extensions ask, and stopping a turn.

use super::turn_tests::{begun, chat, command, fed, reads, response, sent};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};

fn confirm(id: &str) -> Value {
    json!({"type": "extension_ui_request", "id": id, "method": "confirm", "title": "Sure?"})
}

fn settled(aborted: bool) -> Value {
    json!({"type": "agent_settled", "aborted": aborted})
}

/// An adapter with a turn open, and the id of it.
fn running() -> (super::open_tests::Drive, String) {
    let mut drive = chat();
    let step = begun(&mut drive, "i1", "go");
    let Some(Event::TurnStarted { turn, .. }) = step.events.first() else {
        panic!("{step:?}");
    };
    let turn = turn.clone();
    (drive, turn)
}

fn stop(drive: &mut super::open_tests::Drive, turn: &str) -> Step {
    command(drive, Command::Interrupt { turn: turn.into() })
}

fn failed_to_stop(turn: &str) -> Event {
    Event::InterruptFailed { turn: turn.into() }
}

#[test]
fn each_run_asks_and_stops_as_recorded() {
    reads(
        "dialogs",
        false,
        &[
            (
                5,
                &["a open (no turn) question \"Pick one\" 고르기[A, B] [Refuse]"],
            ),
            (8, &["a answered"]),
            (
                9,
                &["b open (no turn) question \"Sure?\\nReally?\" [Accept, Refuse]"],
            ),
            (10, &["b answered"]),
            (
                11,
                &["c open (no turn) question \"Name\\ntype here\" 답 [Refuse]"],
            ),
            (12, &["c answered"]),
            (
                13,
                &["d open (no turn) question \"Edit this\" 답=prefill [Refuse]"],
            ),
            (14, &["d answered"]),
            (
                15,
                &["e open (no turn) question \"Timed\\ncloses by itself\" [Accept, Refuse]"],
            ),
            (16, &[]),
            (17, &[]),
            (18, &[]),
            (19, &[]),
            (20, &["f closed (no turn) notice Info Tool result …"]),
            (21, &["accepted i4", "finished i4", "e answered"]),
            (22, &[]),
            (
                38,
                &["g open question \"Extension gate\\necho gated\" [Accept, Refuse]"],
            ),
            (41, &["g answered"]),
            (
                42,
                &["h closed command \"echo gated\" \"blocked by extension\" None Failed"],
            ),
            (54, &["end Completed"]),
        ],
    );
    reads(
        "handled",
        false,
        &[(5, &["a closed (no turn) notice Info Tool hello handled"])],
    );
    reads(
        "ext_start",
        false,
        &[(
            3,
            &[
                "a closed (no turn) notice Warning Tool 확장이 시작하면서 물은 것에 답하지 못했습니다: Start?",
            ],
        )],
    );
    reads(
        "abort_command",
        false,
        &[
            (18, &["a open command \"echo begun;…\" \"\" None Running"]),
            (
                23,
                &[
                    "a closed command \"echo begun;…\" \"begun\\n\\n\\nCommand aborted\" None Stopped",
                ],
            ),
            (32, &["end Interrupted"]),
            (52, &["end Completed"]),
        ],
    );
    reads(
        "abort_question",
        false,
        &[
            (
                19,
                &["a open question \"Extension gate\\necho gated > gated.txt\" [Accept, Refuse]"],
            ),
            (20, &["a answered"]),
            (
                24,
                &["b closed command \"echo gated > gated.txt\" \"Operation aborted\" None Stopped"],
            ),
            (33, &["end Interrupted"]),
        ],
    );
    reads(
        "abort_output",
        false,
        &[
            (
                20,
                &["a closed answer \"a long answer chunk0 chunk1 chunk2 chunk3 \""],
            ),
            (24, &["end Interrupted"]),
        ],
    );
    reads(
        "abort_retry",
        false,
        &[(22, &["a ends Done"]), (23, &["end Interrupted"])],
    );
    reads(
        "abort_compact",
        false,
        &[
            (49, &["turn User quiet", "a open compaction Running"]),
            (54, &["a closed compaction Stopped"]),
            (55, &["end Interrupted"]),
            (60, &["turn User quiet", "b open compaction Running"]),
            (62, &["returned i61"]),
            (63, &["b closed compaction Done"]),
            (64, &["end Completed"]),
        ],
    );
    let stopped = reads(
        "stop_batch",
        false,
        &[
            (
                23,
                &["a open question \"Run it? …\" 고르기[Yes, No] [Refuse]"],
            ),
            (26, &["waiting s24"]),
            (27, &["a answered"]),
            (30, &["returned s24"]),
            (
                32,
                &["b closed command \"echo first\" \"Operation aborted\" None Stopped"],
            ),
            (33, &["c open command \"echo second\" \"\" None Running"]),
            (
                34,
                &["c closed command \"echo second\" \"Operation aborted\" None Stopped"],
            ),
            (45, &["end Interrupted"]),
        ],
    );
    let written: Vec<&Value> = stopped
        .writes
        .iter()
        .filter(|(at, _)| *at == 27)
        .map(|(_, line)| line)
        .collect();
    assert_eq!(written.len(), 3, "{written:?}");
    assert_eq!(written[0]["type"], "clear_queue");
    assert_eq!(written[1]["type"], "abort");
    assert_eq!(written[2]["cancelled"], true);
}

#[test]
fn the_queue_is_emptied_before_the_stop_and_the_dialogs_after_it() {
    let (mut drive, turn) = running();
    fed(&mut drive, confirm("u1"));
    let step = stop(&mut drive, &turn);
    let types: Vec<Value> = sent(&step)
        .iter()
        .map(|line| line["type"].clone())
        .collect();
    assert_eq!(types, ["clear_queue", "abort"]);
    assert_eq!(step.events, []);
    let step = drive.step(Input::Wrote(step.writes[1].id));
    assert_eq!(
        sent(&step),
        [json!({"type": "extension_ui_response", "id": "u1", "cancelled": true})]
    );
    let request = "g1-u1".into();
    assert_eq!(step.events, [Event::RequestClosed { request }]);
}

#[test]
fn a_dialog_that_comes_while_stopping_is_cancelled() {
    let (mut drive, turn) = running();
    let step = stop(&mut drive, &turn);
    drive.step(Input::Wrote(step.writes[1].id));
    let step = fed(&mut drive, confirm("u1"));
    assert_eq!(step.events, []);
    assert_eq!(
        sent(&step),
        [json!({"type": "extension_ui_response", "id": "u1", "cancelled": true})]
    );
}

#[test]
fn another_turn_is_not_stopped() {
    let (mut drive, turn) = running();
    fed(&mut drive, settled(false));
    let step = stop(&mut drive, &turn);
    assert_eq!(step.events, [failed_to_stop(&turn)]);
    assert_eq!(step.writes, []);
}

#[test]
fn a_refused_stop_is_told() {
    for refused in [true, false] {
        let (mut drive, turn) = running();
        fed(&mut drive, confirm("u0"));
        let step = stop(&mut drive, &turn);
        let step = if refused {
            let cancelled = drive.step(Input::Wrote(step.writes[1].id));
            assert_eq!(sent(&cancelled)[0]["cancelled"], true);
            let abort = sent(&step)[1].clone();
            fed(
                &mut drive,
                json!({"type": "response", "id": abort["id"], "command": "abort",
                    "success": false, "error": "no"}),
            )
        } else {
            drive.step(Input::NotWritten(step.writes[1].id))
        };
        assert_eq!(step.events, [failed_to_stop(&turn)], "{refused}");
        fed(
            &mut drive,
            json!({"type": "tool_execution_start", "toolCallId": "c1", "toolName": "bash",
                "args": {"command": "false"}}),
        );
        let step = fed(
            &mut drive,
            json!({"type": "tool_execution_end", "toolCallId": "c1", "isError": true,
                "result": {"content": []}}),
        );
        let [Event::Item(update)] = &step.events[..] else {
            panic!("{step:?}");
        };
        let status = ItemStatus::Failed;
        assert!(
            matches!(update.body, ChatItemBody::Command { status: s, .. } if s == status),
            "{step:?}"
        );
        let step = fed(&mut drive, confirm("u1"));
        assert!(matches!(step.events[..], [Event::Item(_)]), "{step:?}");
        assert_eq!(step.writes, []);
    }
}

#[test]
fn an_answer_that_ended_first_is_complete() {
    let (mut drive, turn) = running();
    let step = stop(&mut drive, &turn);
    fed(&mut drive, response_of(&step, 0));
    let step = fed(&mut drive, settled(false));
    let end = TurnEnd::Completed;
    assert!(
        step.events.contains(&Event::TurnEnded { turn, end }),
        "{step:?}"
    );
}

/// The successful response to the `n`th command `step` wrote.
fn response_of(step: &Step, n: usize) -> Value {
    let one = Step {
        writes: vec![step.writes[n].clone()],
        ..Step::default()
    };
    response(&one, json!({"steering": [], "followUp": []}))
}

#[test]
fn a_turn_that_ends_forgets_its_dialogs() {
    let (mut drive, _) = running();
    let mut line = confirm("u1");
    line["timeout"] = 100.into();
    fed(&mut drive, line);
    assert!(drive.adapter.wake().is_some());
    fed(&mut drive, settled(false));
    assert_eq!(drive.adapter.wake(), None);
}

#[test]
fn a_lost_answer_of_the_emptied_queue_tells_nothing_as_surely_arrived() {
    let (mut drive, turn) = running();
    let content = ChatContent::Text {
        text: "one".into(),
        images: vec![],
    };
    let steer = Command::Steer {
        id: "s1".into(),
        turn: turn.clone(),
        content,
    };
    let steered = command(&mut drive, steer);
    let queue = json!({"type": "queue_update", "steering": ["one"], "followUp": []});
    fed(&mut drive, queue);
    let mut queued = response_of(&steered, 0);
    queued["data"] = json!({"disposition": "queued"});
    fed(&mut drive, queued);
    stop(&mut drive, &turn);
    // The answer of `clear_queue`, which may give the steer back, is among the lost lines.
    let lost = drive.step(Input::Lost);
    fed(&mut drive, settled(true));
    let mut state = response_of(&lost, 0);
    state["data"] = super::open_tests::state(super::open_tests::FRESH, "/w/s.jsonl", 1);
    let asked = fed(&mut drive, state);
    // Asked again, the queue gives nothing: the steer may have gone in the lost answer.
    let step = fed(&mut drive, response_of(&asked, 0));
    let id = String::from("s1");
    assert!(
        matches!(&step.events[..], [.., Event::Item(_), accepted, finished]
            if *accepted == Event::Accepted { instruction: id.clone() }
                && *finished == Event::Finished { instruction: id }),
        "{step:?}"
    );
}

#[test]
fn what_stood_in_the_queue_at_a_loss_is_not_surely_arrived_in_a_later_turn() {
    let (mut drive, turn) = running();
    let content = ChatContent::Text {
        text: "one".into(),
        images: vec![],
    };
    let steer = Command::Steer {
        id: "s1".into(),
        turn: turn.clone(),
        content,
    };
    let steered = command(&mut drive, steer);
    let queue = json!({"type": "queue_update", "steering": ["one"], "followUp": []});
    fed(&mut drive, queue);
    let mut queued = response_of(&steered, 0);
    queued["data"] = json!({"disposition": "queued"});
    fed(&mut drive, queued);
    stop(&mut drive, &turn);
    fed(
        &mut drive,
        json!({"type": "queue_update", "steering": [], "followUp": []}),
    );
    let lost = drive.step(Input::Lost);
    fed(&mut drive, settled(true));
    let next = super::turn_tests::instruct(&mut drive, "i2", "next");
    let mut state = response_of(&lost, 0);
    state["data"] = super::open_tests::state(super::open_tests::FRESH, "/w/s.jsonl", 1);
    let emptied = fed(&mut drive, state);
    let mut started = response_of(&next, 0);
    started["data"] = json!({"disposition": "started"});
    fed(&mut drive, started);
    fed(&mut drive, json!({"type": "agent_start"}));
    let asked = fed(&mut drive, settled(false));
    let id = String::from("s1");
    let told = Event::Accepted {
        instruction: id.clone(),
    };
    assert!(!asked.events.contains(&told), "{asked:?}");
    // The emptied queue gives nothing: it may have given s1 back before.
    let step = fed(&mut drive, response_of(&emptied, 0));
    assert!(
        matches!(&step.events[..], [Event::Item(_), accepted, finished]
            if *accepted == told && *finished == Event::Finished { instruction: id }),
        "{step:?}"
    );
}
