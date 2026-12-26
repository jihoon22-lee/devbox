//! Steering a turn that runs, and compacting when asked.

use super::Pi;
use super::turn_tests::{begun, chat, command, fed, instruct, reads, response, sent};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};

fn steer(drive: &mut super::open_tests::Drive, id: &str, text: &str) -> Step {
    command(
        drive,
        Command::Steer {
            id: id.into(),
            turn: String::new(),
            content: ChatContent::Text {
                text: text.into(),
                images: vec![],
            },
        },
    )
}

fn queued(texts: &[&str]) -> Value {
    json!({"type": "queue_update", "steering": texts, "followUp": []})
}

fn said(text: &str) -> Value {
    json!({"type": "message_start", "message": {"role": "user",
        "content": [{"type": "text", "text": text}]}})
}

fn settled(aborted: bool) -> Value {
    json!({"type": "agent_settled", "aborted": aborted})
}

fn returned(id: &str) -> Event {
    Event::Returned {
        instruction: id.into(),
    }
}

fn accepted(id: &str) -> Event {
    Event::Accepted {
        instruction: id.into(),
    }
}

/// The lines the adapter wrote of one kind, by the line of the trace.
fn wrote(replay: &crate::adapter::rpc::replay::Replay, name: &str) -> Vec<usize> {
    let of_name = replay
        .writes
        .iter()
        .filter(|(_, line)| line["type"] == name);
    of_name.map(|(at, _)| *at).collect()
}

#[test]
fn each_run_steers_as_recorded() {
    reads(
        "queue",
        false,
        &[
            (19, &["returned i18"]),
            (22, &["waiting s20"]),
            (28, &["waiting s26"]),
            (62, &["accepted s20"]),
            (76, &["accepted s26"]),
            (90, &["a closed user \"prompt as followUp\""]),
            (104, &["b closed user \"follow_up command\""]),
            (117, &["end Completed"]),
        ],
    );
    reads(
        "steer_changed",
        false,
        &[
            (10, &["accepted i4"]),
            (24, &["waiting s20"]),
            (25, &["waiting s21"]),
            (33, &["accepted s20"]),
            (43, &["accepted s21"]),
            (52, &["end Completed"]),
        ],
    );
    let idle = reads(
        "steer_idle",
        false,
        &[
            (22, &["waiting s20"]),
            (26, &["turn User"]),
            (29, &["accepted s25"]),
            (32, &["accepted s20"]),
            (41, &["end Completed"]),
        ],
    );
    // There is no turn it could go into.
    assert_eq!(wrote(&idle, "clear_queue"), [22]);
    reads(
        "steer_fail",
        false,
        &[
            (14, &["waiting s12"]),
            (19, &["a closed notice Warning Tool 400: {…}"]),
            (22, &["accepted s12"]),
            (28, &["end Failed Other 400: {…}"]),
        ],
    );
    let stopped = reads(
        "abort_queued",
        false,
        &[(28, &["end Interrupted"]), (41, &["accepted s15"])],
    );
    // The recording stopped without emptying the queue. We empty it with the stop, and again for
    // the text that is still there, since the trace has no answer for the first.
    assert_eq!(wrote(&stopped, "clear_queue"), [23, 28]);
    reads(
        "ext_run",
        false,
        &[
            (64, &["waiting s62"]),
            (77, &["accepted s62"]),
            (86, &["end Completed"]),
        ],
    );
    let failed = "Compaction failed: Nothing to compact (session too small)";
    let compacted = reads(
        "compact",
        false,
        &[
            (7, &["turn User quiet", "a open compaction Running"]),
            (
                8,
                &[
                    "a closed compaction Failed",
                    &format!("b closed notice Warning Tool {failed}"),
                ],
            ),
            (9, &["end Completed"]),
            (71, &["turn User quiet", "c open compaction Running"]),
            (72, &["c closed compaction Done"]),
            (75, &["end Completed"]),
        ],
    );
    let context = Event::Context {
        used: None,
        size: Some(32000),
    };
    assert!(compacted.at(75).contains(&context));
}

#[test]
fn an_aborted_turn_gives_its_waiting_text_back() {
    let mut drive = chat();
    begun(&mut drive, "i1", "talk");
    fed(&mut drive, said("talk"));
    let steered = steer(&mut drive, "s15", "queued steer");
    fed(&mut drive, queued(&["queued steer"]));
    fed(
        &mut drive,
        response(&steered, json!({"disposition": "queued"})),
    );
    let step = fed(&mut drive, settled(true));
    let cleared = sent(&step)
        .into_iter()
        .find(|line| line["type"] == "clear_queue")
        .expect("clear_queue");
    fed(&mut drive, queued(&[]));
    let step = fed(
        &mut drive,
        json!({"type": "response", "id": cleared["id"], "command": "clear_queue",
            "success": true, "data": {"steering": ["queued steer"], "followUp": []}}),
    );
    assert_eq!(step.events, [returned("s15")]);

    begun(&mut drive, "i2", "next");
    assert_eq!(fed(&mut drive, said("next")).events, [accepted("i2")]);
    let step = fed(&mut drive, settled(false));
    let [Event::TurnEnded { .. }] = &step.events[..] else {
        panic!("{:?}", step.events);
    };
    drive.end();
}

#[test]
fn a_steer_of_a_stranger_is_theirs() {
    let mut drive = chat();
    begun(&mut drive, "i1", "go");
    fed(&mut drive, said("go"));
    fed(&mut drive, queued(&["from elsewhere"]));
    fed(&mut drive, queued(&[]));
    let step = fed(&mut drive, said("from elsewhere"));
    let [Event::Item(item)] = &step.events[..] else {
        panic!("{:?}", step.events);
    };
    let user = ChatItemBody::User {
        text: "from elsewhere".into(),
        instruction: None,
        images: vec![],
    };
    assert_eq!(item.body, user);
}

#[test]
fn compacting_never_stops_a_run() {
    let mut drive = chat();
    begun(&mut drive, "i1", "go");
    let step = command(&mut drive, Command::Compact);
    let failed = Event::CompactFailed {
        message: String::new(),
    };
    assert_eq!(step.events, [failed]);
    assert!(step.writes.is_empty());
}

#[test]
fn a_compaction_that_never_started_is_said() {
    let mut drive = chat();
    let step = command(&mut drive, Command::Compact);
    let id = sent(&step)[0]["id"].clone();
    let step = fed(
        &mut drive,
        json!({"type": "response", "id": id, "command": "compact", "success": false,
            "error": "Nothing to compact (session too small)"}),
    );
    let failed = Event::CompactFailed {
        message: "Nothing to compact (session too small)".into(),
    };
    assert_eq!(step.events, [failed]);
    drive.end();
}

#[test]
fn nothing_is_sent_after_the_close() {
    let mut drive = chat();
    drive.step(Input::Close);
    for (step, id) in [
        (instruct(&mut drive, "i1", "late"), "i1"),
        (steer(&mut drive, "s1", "later"), "s1"),
    ] {
        assert_eq!(step.events, [returned(id)]);
        assert!(step.writes.is_empty());
    }
    drive.end();
}

#[test]
fn a_steer_that_did_not_arrive_is_forgotten() {
    let mut drive = chat();
    begun(&mut drive, "i1", "go");
    fed(&mut drive, said("go"));
    let step = steer(&mut drive, "s1", "look here");
    let step = drive.step(Input::NotWritten(step.writes[0].id));
    assert_eq!(step.events, [returned("s1")]);
    steer(&mut drive, "s2", "look here");
    fed(&mut drive, queued(&["look here"]));
    fed(&mut drive, queued(&[]));
    assert_eq!(fed(&mut drive, said("look here")).events, [accepted("s2")]);
    fed(&mut drive, settled(false));
    drive.end();
}

#[test]
fn a_compaction_within_a_run_of_pis_own_is_over_with_that_run() {
    let mut drive = chat();
    let step = command(&mut drive, Command::Compact);
    let id = sent(&step)[0]["id"].clone();
    fed(&mut drive, json!({"type": "agent_start"}));
    let done = json!({"type": "response", "id": id, "command": "compact", "success": true});
    assert_eq!(fed(&mut drive, done).events, []);
    drive.adapter = Pi.load(&drive.adapter.save()).expect("loads");
    let step = fed(&mut drive, settled(true));
    let [
        Event::TurnEnded {
            end: TurnEnd::Interrupted,
            ..
        },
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
    assert_eq!(turn, ended);
    fed(&mut drive, json!({"type": "agent_start"}));
    let step = fed(&mut drive, settled(false));
    assert!(matches!(&step.events[..], [Event::TurnEnded { .. }]));
    drive.end();
}
