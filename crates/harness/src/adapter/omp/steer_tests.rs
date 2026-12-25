//! Steers and compaction, against the recorded runs.

use super::Omp;
use super::open_tests::{Drive, FRESH, state, written};
use super::turn_tests::read::{chat, command, fed, instruct, instruct_with, reads, response, told};
use crate::adapter::*;
use serde_json::{Value, json};

fn steer_with(drive: &mut Drive, id: &str, content: ChatContent) -> Step {
    command(
        drive,
        Command::Steer {
            id: id.into(),
            turn: String::new(),
            content,
        },
    )
}

fn steer(drive: &mut Drive, id: &str, text: &str) -> Step {
    steer_with(
        drive,
        id,
        ChatContent::Text {
            text: text.into(),
            images: vec![],
        },
    )
}

/// The events of `step` and, when it asks whether the conversation is still ours, of the answer.
pub(super) fn state_answered(drive: &mut Drive, step: &Step) -> Vec<Event> {
    let mut events = step.events.clone();
    for line in written(step) {
        if line["type"] == "get_state" {
            let answer = json!({"type": "response", "id": line["id"], "command": "get_state",
                "success": true, "data": state(FRESH)});
            events.extend(fed(drive, answer).events);
        }
    }
    events
}

fn queued(texts: &[&str]) -> Value {
    json!({"type": "queue_update", "steering": texts, "followUp": []})
}

fn said(text: &str) -> Value {
    json!({"type": "message_start", "message": {"role": "user",
        "content": [{"type": "text", "text": text}]}})
}

fn accepted(id: &str) -> Event {
    Event::Accepted {
        instruction: id.into(),
    }
}

/// A turn of an instruction whose text omp has said.
fn begun(drive: &mut Drive) -> Step {
    let sent = instruct(drive, "i1", "go");
    fed(drive, response(&sent));
    fed(drive, json!({"type": "agent_start"}));
    fed(drive, said("go"));
    sent
}

#[test]
fn each_run_steers_as_recorded() {
    reads(
        "queue",
        false,
        &[
            (19, &["returned i18"]),
            (20, &[]),
            (22, &[]),
            (24, &["waiting s21"]),
            (30, &["waiting s28"]),
            (62, &["accepted s21"]),
            (78, &["accepted s28"]),
            (97, &["a closed user \"prompt as followUp\""]),
            (111, &["b closed user \"follow_up command\""]),
            (128, &["end Completed"]),
        ],
    );
    let failed = "end Failed Other 400 scripted 400 (type=mock_error)";
    reads(
        "steer_fail",
        false,
        &[
            (14, &["waiting s12"]),
            (22, &[failed, "turn User"]),
            (25, &["accepted s12"]),
            (31, &["end Failed Other …"]),
            (38, &["turn User"]),
            (50, &["end Completed"]),
        ],
    );
    reads(
        "steer_changed",
        false,
        &[
            (10, &["accepted i3"]),
            (23, &["waiting s20"]),
            (29, &["waiting s21"]),
            (32, &["accepted s20"]),
            (43, &["accepted s21"]),
            (56, &["end Completed"]),
            (61, &["turn Tool"]),
            (71, &["end Completed"]),
        ],
    );
    reads(
        "abort_queued",
        false,
        &[
            (17, &["waiting s14"]),
            (24, &["a ends Stopped"]),
            (32, &["accepted s14"]),
            (35, &["end Interrupted", "turn Tool"]),
            (68, &["b closed user \"queued follow\""]),
            (101, &["end Completed"]),
            (113, &["accepted i109"]),
        ],
    );
    let small = "Nothing to compact (session too small)";
    let freed = "Compaction freed too little context to make progress — …";
    reads(
        "compact",
        false,
        &[
            (9, &["turn User quiet", "a open compaction Running"]),
            (
                10,
                &[
                    "a closed compaction Failed",
                    &format!("b closed notice Warning Tool {small}"),
                ],
            ),
            (11, &["end Completed"]),
            (29, &["turn User"]),
            (30, &[]),
            (31, &[]),
            (32, &[]),
            (33, &[]),
            (34, &[]),
            (35, &[]),
            (36, &["c closed compaction Done"]),
            (37, &[&format!("d closed notice Warning Tool {freed}")]),
            (40, &["accepted i27"]),
            (55, &["e closed compaction Done"]),
            (59, &["end Completed"]),
            (79, &["f closed compaction Done"]),
            (103, &["g closed compaction Done"]),
            (112, &["turn User quiet", "h open compaction Running"]),
            (
                113,
                &[
                    "h closed compaction Failed",
                    "i closed notice Warning Tool Already compacted",
                ],
            ),
            (114, &["end Completed"]),
        ],
    );
    reads(
        "compact_manual",
        false,
        &[
            (54, &["turn User quiet", "a open compaction Running"]),
            (55, &[]),
            (56, &["a closed compaction Done"]),
            (57, &["end Completed"]),
            (95, &["turn User quiet", "b open compaction Running"]),
            (97, &["b closed compaction Done"]),
            (98, &["end Completed"]),
            (111, &["accepted i107"]),
        ],
    );
    reads(
        "compact_prompt",
        false,
        &[
            (57, &["a closed compaction Done"]),
            (58, &["end Completed"]),
            (60, &["turn User"]),
            (62, &["accepted s56"]),
            (72, &["end Completed"]),
            (114, &["turn User"]),
            (116, &["accepted i110"]),
        ],
    );
}

#[test]
fn a_steer_that_is_in_before_its_answer_is_accepted_once() {
    let mut drive = chat();
    begun(&mut drive);
    let sent = steer(&mut drive, "s1", "look here");
    assert_eq!(written(&sent)[0]["streamingBehavior"], "steer");
    assert_eq!(written(&sent)[0]["message"], "look here");
    fed(&mut drive, queued(&["look here"]));
    assert_eq!(fed(&mut drive, said("look here")).events, [accepted("s1")]);
    assert_eq!(fed(&mut drive, response(&sent)), Step::default());
}

#[test]
fn a_steer_of_a_stranger_is_theirs() {
    let mut drive = chat();
    begun(&mut drive);
    let sent = steer(&mut drive, "s1", "ours");
    fed(&mut drive, queued(&["ours"]));
    fed(&mut drive, response(&sent));
    let step = fed(&mut drive, said("theirs"));
    let [Event::Item(update)] = &step.events[..] else {
        panic!("{:?}", step.events);
    };
    let body = crate::model::ChatItemBody::User {
        text: "theirs".into(),
        instruction: None,
        images: vec![],
    };
    assert_eq!(update.body, body);
    assert_eq!(fed(&mut drive, said("ours")).events, [accepted("s1")]);
}

#[test]
fn a_command_sent_as_a_steer_finishes_without_a_turn() {
    let mut drive = chat();
    let content = ChatContent::Command {
        name: "jobs".into(),
        args: String::new(),
    };
    let sent = steer_with(&mut drive, "s1", content);
    let line = json!({"type": "command_output", "text": "No running jobs."});
    let step = fed(&mut drive, line);
    let [first, Event::Item(update)] = &step.events[..] else {
        panic!("{:?}", step.events);
    };
    assert_eq!((first, &update.turn), (&accepted("s1"), &None));
    let mut done = response(&sent);
    done["data"] = json!({"agentInvoked": false});
    let finished = Event::Finished {
        instruction: "s1".into(),
    };
    let step = fed(&mut drive, done);
    assert_eq!(state_answered(&mut drive, &step), [finished]);
    drive.end();
}

#[test]
fn compacting_never_stops_a_run() {
    let mut drive = chat();
    begun(&mut drive);
    let step = command(&mut drive, Command::Compact);
    assert!(step.writes.is_empty());
    let failed = Event::CompactFailed {
        message: String::new(),
    };
    assert_eq!(step.events, [failed]);
}

#[test]
fn a_compaction_that_never_started_is_said() {
    let mut drive = chat();
    let sent = command(&mut drive, Command::Compact);
    assert_eq!(written(&sent)[0]["type"], "compact");
    let mut refused = response(&sent);
    refused["success"] = false.into();
    refused["error"] = "no model".into();
    let failed = Event::CompactFailed {
        message: "no model".into(),
    };
    assert_eq!(fed(&mut drive, refused).events, [failed]);
    drive.end();
}

#[test]
fn a_run_that_starts_while_compacting_gets_its_turn() {
    let mut drive = chat();
    let sent = command(&mut drive, Command::Compact);
    fed(&mut drive, json!({"type": "manual_compaction_start"}));
    let started = fed(&mut drive, json!({"type": "agent_start"}));
    assert!(started.events.is_empty(), "{:?}", started.events);
    fed(&mut drive, json!({"type": "manual_compaction_end"}));
    let step = fed(&mut drive, response(&sent));
    let [
        Event::TurnEnded {
            end: TurnEnd::Completed,
            ..
        },
        Event::TurnStarted {
            by: TurnBy::Tool, ..
        },
    ] = &step.events[..]
    else {
        panic!("{:?}", step.events);
    };
}

#[test]
fn a_steer_that_did_not_arrive_is_forgotten() {
    let mut drive = chat();
    begun(&mut drive);
    let step = steer(&mut drive, "s1", "look here");
    let step = drive.step(Input::NotWritten(step.writes[0].id));
    let returned = Event::Returned {
        instruction: "s1".into(),
    };
    assert_eq!(step.events, [returned]);
    steer(&mut drive, "s2", "look here");
    fed(&mut drive, queued(&["look here"]));
    fed(&mut drive, queued(&[]));
    assert_eq!(fed(&mut drive, said("look here")).events, [accepted("s2")]);
}

#[test]
fn a_command_that_printed_between_turns_and_runs_gets_its_turn() {
    let mut drive = chat();
    let content = ChatContent::Command {
        name: "review".into(),
        args: String::new(),
    };
    let sent = steer_with(&mut drive, "s1", content);
    let line = json!({"type": "command_output", "text": "reviewing"});
    fed(&mut drive, line);
    assert!(fed(&mut drive, response(&sent)).events.is_empty());
    let step = fed(&mut drive, json!({"type": "agent_start"}));
    let [
        Event::TurnStarted {
            by: TurnBy::User, ..
        },
    ] = &step.events[..]
    else {
        panic!("{:?}", step.events);
    };
    // Its text in the conversation is not a second acceptance.
    let step = fed(&mut drive, said("/review"));
    assert!(
        matches!(step.events[..], [Event::Item(_)]),
        "{:?}",
        step.events
    );
    let ended = json!({"type": "prompt_result", "id": written(&sent)[0]["id"],
        "status": "completed"});
    fed(&mut drive, ended);
}

/// (a steer, inside a turn, printed first, the error of the response, the status of its result,
/// what the last of those says).
type Case = (
    bool,
    bool,
    bool,
    Option<&'static str>,
    Option<&'static str>,
    &'static [&'static str],
);

/// What omp says of an instruction after the command of it has printed or been sent.
#[test]
fn an_error_ends_an_instruction_by_what_was_already_said_of_it() {
    const BUSY: &str = "Agent is already processing.";
    const WARNED: &str = "a closed (no turn) notice Warning Tool boom";
    const INSIDE: &str = "a closed notice Warning Tool boom";
    let cases: [Case; 7] = [
        (
            false,
            false,
            true,
            Some("boom"),
            None,
            &[WARNED, "finished x"],
        ),
        (
            false,
            false,
            true,
            None,
            Some("error"),
            &[WARNED, "finished x"],
        ),
        (
            true,
            false,
            true,
            Some("boom"),
            None,
            &[WARNED, "finished x"],
        ),
        (true, true, true, Some("boom"), None, &[INSIDE]),
        // It goes on inside the turn: its result says nothing more of it.
        (true, true, true, None, Some("completed"), &[]),
        (true, true, false, Some("boom"), None, &["refused x boom"]),
        (true, true, false, Some(BUSY), None, &["returned x"]),
    ];
    for (steered, turn, printed, error, result, want) in cases {
        let mut drive = chat();
        if turn {
            begun(&mut drive);
        }
        let content = ChatContent::Command {
            name: "green".into(),
            args: String::new(),
        };
        let sent = if steered {
            steer_with(&mut drive, "x", content)
        } else {
            instruct_with(&mut drive, "x", content)
        };
        if printed {
            let line = json!({"type": "command_output", "text": "reviewing"});
            let early = fed(&mut drive, line).events;
            assert_eq!(early[0], accepted("x"));
        }
        let mut answer = response(&sent);
        if let Some(error) = error {
            answer["success"] = false.into();
            answer["error"] = error.into();
        }
        let step = fed(&mut drive, answer);
        let mut events = state_answered(&mut drive, &step);
        if let Some(status) = result {
            let ended = json!({"type": "prompt_result", "id": written(&sent)[0]["id"],
                "status": status, "error": {"message": "boom"}});
            let step = fed(&mut drive, ended);
            events = state_answered(&mut drive, &step);
        }
        let mut keys = Default::default();
        let got: Vec<String> = events.iter().filter_map(|e| told(e, &mut keys)).collect();
        assert_eq!(got, want, "{steered} {turn} {printed} {error:?} {result:?}");
    }
}

#[test]
fn a_compaction_within_a_run_of_omps_own_is_over_with_that_run() {
    let mut drive = chat();
    let sent = command(&mut drive, Command::Compact);
    fed(&mut drive, json!({"type": "agent_start"}));
    fed(&mut drive, json!({"type": "manual_compaction_start"}));
    fed(&mut drive, json!({"type": "manual_compaction_end"}));
    assert_eq!(fed(&mut drive, response(&sent)).events, []);
    // It is kept: the daemon can be started anew here.
    drive.adapter = Omp.load(&drive.adapter.save()).expect("loads");
    let step = fed(&mut drive, json!({"type": "agent_end", "yielded": true}));
    let [
        Event::TurnEnded { turn: own, .. },
        Event::TurnStarted {
            turn,
            by: TurnBy::User,
            quiet: true,
        },
        Event::TurnEnded {
            turn: ended,
            end: TurnEnd::Completed,
        },
    ] = &step.events[..]
    else {
        panic!("{:?}", step.events);
    };
    assert!(own != turn && turn == ended);
    // Said once.
    fed(&mut drive, json!({"type": "agent_start"}));
    let step = fed(&mut drive, json!({"type": "agent_end", "yielded": true}));
    assert!(matches!(&step.events[..], [Event::TurnEnded { .. }]));
    drive.end();
}
