//! Stopping a turn, against the recorded runs.

use super::approval_tests::{like, line};
use super::open_tests::{Drive, written};
use super::turn_tests::read::{chat, command, fed, instruct, response};
use crate::adapter::rpc::replay::{Play, Replay, replay};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};
use std::collections::HashMap;

/// Each listed line of a run says exactly these events. The stop is the only command written for
/// it.
fn stops(name: &str, stopped: usize, table: &[(usize, &[&str])]) -> Replay {
    let run = replay(Family::Omp, name, &Play::default());
    let mut keys = HashMap::new();
    for (at, expected) in table {
        let got: Vec<String> = run
            .at(*at)
            .iter()
            .filter_map(|event| match event {
                Event::InterruptFailed { .. } => Some("interrupt failed".into()),
                _ => line(event, &mut keys),
            })
            .collect();
        let same = got.len() == expected.len()
            && got.iter().zip(*expected).all(|(got, want)| like(got, want));
        assert!(same, "{name}:{at}\n got {got:#?}\nwant {expected:#?}");
    }
    let wrote: Vec<&Value> = run
        .writes
        .iter()
        .filter(|(at, _)| *at == stopped)
        .map(|(_, line)| &line["type"])
        .collect();
    // A compaction cannot be stopped, and `stopped` 0 is a run without a stop.
    let expected: &[&str] = if name == "compact_manual" || stopped == 0 {
        &[]
    } else {
        &["abort_and_restore_queue"]
    };
    assert_eq!(wrote, expected, "{name}:{stopped}");
    run
}

#[test]
fn each_run_stops_as_recorded() {
    stops(
        "stop_command",
        22,
        &[
            (18, &["a open command … Running"]),
            (24, &["a closed command … \"[aborted]\" None Stopped"]),
            (36, &["end Interrupted"]),
            (42, &["turn User"]),
            (44, &["accepted i40"]),
            (54, &["end Completed"]),
        ],
    );
    stops(
        "stop_form",
        20,
        &[
            (18, &["a question …"]),
            (22, &["closed a"]),
            (34, &["end Interrupted"]),
            (52, &["end Completed"]),
        ],
    );
    stops(
        "stop_approval",
        20,
        &[
            (18, &["a open command … Running"]),
            (19, &["b ask Command \"echo ran > ran.txt\" …"]),
            (22, &["closed b"]),
            (
                23,
                &["a closed command … \"Aborted: Cancelled\" None Stopped"],
            ),
            (34, &["end Interrupted"]),
        ],
    );
    stops(
        "stop_retry",
        16,
        &[
            (15, &["a open notice Info Retrying …"]),
            (18, &["a ends Done"]),
            (22, &["end Interrupted"]),
        ],
    );
    let silent = stops("stop_silent", 12, &[(20, &["end Interrupted"])]);
    assert!(silent.at(17).is_empty(), "{:?}", silent.at(17));
    stops(
        "stop_output",
        19,
        &[
            (14, &["a open answer \"a long answer \""]),
            (15, &["a += …"]),
            (16, &["a += …"]),
            (17, &["a += …"]),
            (18, &["a += …"]),
            (21, &["a ends Stopped"]),
            (26, &["end Interrupted"]),
        ],
    );
    stops(
        "stop_own",
        75,
        &[
            (61, &["turn Tool"]),
            (68, &["a open answer …"]),
            (70, &["waiting s67"]),
            (77, &["a ends Stopped"]),
            (79, &["end Interrupted"]),
            (81, &["returned s67"]),
            (82, &[]),
        ],
    );
    stops(
        "stop_with_job",
        58,
        &[
            (44, &["turn User"]),
            (46, &["accepted i42"]),
            (59, &["a ends Stopped"]),
            (64, &["end Interrupted"]),
            (69, &["b += \"finished\\n\""]),
            (71, &["b closed command … Done", "work []"]),
            (78, &["turn User"]),
            (80, &["accepted i76"]),
            (90, &["end Completed"]),
        ],
    );
    stops(
        "compact_manual",
        96,
        &[
            (95, &["turn User quiet", "a open compaction Running"]),
            (96, &["interrupt failed"]),
            (97, &["a closed compaction Done"]),
            (98, &["end Completed"]),
            (99, &[]),
            (100, &[]),
        ],
    );
    // Nothing of ours stopped these: the user refused the form.
    stops(
        "steer_form",
        0,
        &[
            (18, &["a question …"]),
            (22, &["closed a"]),
            (23, &["waiting s20"]),
            (30, &["accepted s20"]),
            (41, &["end Completed"]),
        ],
    );
    stops("ask", 0, &[(47, &["end Interrupted"])]);
}

const STOP: &str = "abort_and_restore_queue";

/// An adapter with a turn of `i1` open: the id of it and the step that sent the instruction.
pub(super) fn running() -> (Drive, String, Step) {
    let mut drive = chat();
    let sent = instruct(&mut drive, "i1", "go");
    fed(&mut drive, response(&sent));
    let step = fed(&mut drive, json!({"type": "agent_start"}));
    let Some(Event::TurnStarted { turn, .. }) = step.events.first() else {
        panic!("{step:?}");
    };
    (drive, turn.clone(), sent)
}

pub(super) fn stop(drive: &mut Drive, turn: &str) -> Step {
    command(drive, Command::Interrupt { turn: turn.into() })
}

pub(super) fn types(step: &Step) -> Vec<Value> {
    written(step).iter().map(|l| l["type"].clone()).collect()
}

fn failed_to_stop(turn: &str) -> Event {
    Event::InterruptFailed { turn: turn.into() }
}

pub(super) fn result(step: &Step, status: &str) -> Value {
    json!({"type": "prompt_result", "id": written(step)[0]["id"], "status": status,
        "error": {"message": "boom"}})
}

pub(super) fn confirm(id: &str) -> Value {
    json!({"type": "extension_ui_request", "id": id, "method": "confirm", "title": "Sure?"})
}

fn inner(id: &str) -> Value {
    json!({"type": "extension_ui_request", "id": id, "method": "select", "approval": true,
        "toolCallId": "x1", "parentToolCallId": "c0", "title": "Allow tool: bash\nCommand: ls",
        "options": ["Approve", "Deny"]})
}

#[test]
fn a_compaction_cannot_be_stopped() {
    let mut drive = chat();
    command(&mut drive, Command::Compact);
    let step = fed(&mut drive, json!({"type": "manual_compaction_start"}));
    let Some(Event::TurnStarted { turn, .. }) = step.events.first() else {
        panic!("{step:?}");
    };
    let step = stop(&mut drive, &turn.clone());
    assert_eq!(step.writes, []);
    assert!(matches!(step.events[..], [Event::InterruptFailed { .. }]));
}

#[test]
fn another_turn_is_not_stopped() {
    let (mut drive, _, _) = running();
    let step = stop(&mut drive, "g1-t9");
    assert_eq!(step.events, [failed_to_stop("g1-t9")]);
    assert_eq!(step.writes, []);
}

#[test]
fn a_refused_stop_is_told() {
    for refused in [true, false] {
        let (mut drive, turn, _) = running();
        let step = stop(&mut drive, &turn);
        assert_eq!(types(&step), [STOP]);
        let step = if refused {
            drive.step(Input::Wrote(step.writes[0].id));
            let mut answer = response(&step);
            answer["success"] = false.into();
            answer["error"] = "no".into();
            fed(&mut drive, answer)
        } else {
            drive.step(Input::NotWritten(step.writes[0].id))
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
        let failed = ItemStatus::Failed;
        assert!(
            matches!(update.body, ChatItemBody::Command { status, .. } if status == failed),
            "{step:?}"
        );
        let step = fed(&mut drive, inner("u1"));
        assert!(matches!(step.events[..], [Event::Item(_)]), "{step:?}");
        let step = fed(&mut drive, confirm("u2"));
        assert!(matches!(step.events[..], [Event::Item(_)]), "{step:?}");
        assert_eq!(step.writes, []);
    }
}

#[test]
fn what_comes_back_after_the_end_waits_again() {
    let (mut drive, turn, sent) = running();
    for (id, text) in [("s1", "one"), ("s2", "two"), ("s3", "three")] {
        let content = ChatContent::Text {
            text: text.into(),
            images: vec![],
        };
        let steer = Command::Steer {
            id: id.into(),
            turn: turn.clone(),
            content,
        };
        command(&mut drive, steer);
    }
    let queue = json!({"type": "queue_update", "steering": ["one", "two", "three"],
        "followUp": []});
    fed(&mut drive, queue);
    let step = stop(&mut drive, &turn);
    drive.step(Input::Wrote(step.writes[0].id));
    fed(&mut drive, json!({"type": "agent_end", "yielded": true}));
    let ended = fed(&mut drive, result(&sent, "aborted"));
    let end = TurnEnd::Interrupted;
    let ended_so = Event::TurnEnded {
        turn: turn.clone(),
        end,
    };
    assert!(ended.events.contains(&ended_so), "{ended:?}");
    let mut answer = response(&step);
    answer["data"] = json!({"steering": [{"text": "one"}, 7, "not ours"],
        "followUp": ["two", {"other": 1}]});
    let step = fed(&mut drive, answer);
    let returned = |id: &str| Event::Returned {
        instruction: id.into(),
    };
    // What omp does not name has left its queue, which is empty now: said as not known.
    let (given, rest) = step.events.split_at(2);
    assert_eq!(given, [returned("s1"), returned("s2")]);
    let id = String::from("s3");
    assert!(
        matches!(rest, [Event::Item(_), accepted, finished]
        if *accepted == Event::Accepted { instruction: id.clone() }
            && *finished == Event::Finished { instruction: id }),
        "{rest:?}"
    );
}

#[test]
fn an_open_dialog_is_not_answered_by_a_stop() {
    let (mut drive, turn, _) = running();
    fed(&mut drive, confirm("u1"));
    let step = stop(&mut drive, &turn);
    assert_eq!(types(&step), [STOP]);
    let written = drive.step(Input::Wrote(step.writes[0].id));
    assert_eq!(written, Step::default());
    let cancel = json!({"type": "extension_ui_request", "id": "u9", "method": "cancel",
        "targetId": "u1"});
    let step = fed(&mut drive, cancel);
    let request = "g1-u1".to_owned();
    assert_eq!(
        step.events,
        [Event::RequestClosed {
            request: request.clone()
        }]
    );
    assert_eq!(step.writes, []);
    let choice = ChatChoice::Accept;
    let answer = ChatAnswer::Choice { choice };
    let step = command(&mut drive, Command::Answer { request, answer });
    assert_eq!(step, Step::default());
}

#[test]
fn a_dialog_that_comes_while_stopping_is_cancelled() {
    let (mut drive, turn, _) = running();
    let step = stop(&mut drive, &turn);
    // Not before the stop is there: a cancel could be read as an answer.
    let early = fed(&mut drive, confirm("u0"));
    assert_eq!(early.writes, []);
    drive.step(Input::Wrote(step.writes[0].id));
    let step = fed(&mut drive, confirm("u1"));
    assert_eq!(step.events, []);
    assert_eq!(
        written(&step),
        [json!({"type": "extension_ui_response", "id": "u1", "cancelled": true})]
    );
    let step = fed(&mut drive, inner("u2"));
    assert!(matches!(step.events[..], [Event::Item(_)]), "{step:?}");
    assert_eq!(step.writes, []);
}

#[test]
fn a_failure_after_a_stop_is_an_interruption() {
    for stopped in [true, false] {
        let (mut drive, turn, sent) = running();
        if stopped {
            stop(&mut drive, &turn);
        }
        let step = fed(&mut drive, result(&sent, "error"));
        let Some(Event::TurnEnded { end, .. }) = step.events.first() else {
            panic!("{step:?}");
        };
        let interrupted = *end == TurnEnd::Interrupted;
        assert_eq!(interrupted, stopped, "{end:?}");
    }
}
