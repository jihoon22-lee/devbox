//! Instructions, the runs that answer them and what is in their turns, against the recorded runs.

pub(super) mod read;

use super::open_tests::written;
use crate::adapter::rpc::replay::{Play, replay};
use crate::adapter::*;
use crate::model::*;
use read::{chat, fed, instruct, instruct_with, reads, recorded, response};
use serde_json::{Value, json};

const WORK: &str = "/fixture/1/a/b/work";

fn ends(events: &[Event]) -> Vec<&TurnEnd> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::TurnEnded { end, .. } => Some(end),
            _ => None,
        })
        .collect()
}

#[test]
fn a_failure_after_the_acceptance_ends_the_turn_once() {
    let replay = replay(Family::Omp, "fail_after_accept", &Play::default());
    assert_eq!(recorded("fail_after_accept", 7)["success"], true);
    for line in [16, 24, 32] {
        assert_eq!(recorded("fail_after_accept", line)["type"], "agent_end");
    }
    let all: Vec<(usize, &TurnEnd)> = replay
        .events
        .iter()
        .flat_map(|(line, events)| ends(events).into_iter().map(move |end| (*line, end)))
        .collect();
    let [
        (
            34,
            TurnEnd::Failed {
                reason: FailReason::Server,
                ..
            },
        ),
    ] = &all[..]
    else {
        panic!("{all:?}");
    };
}

#[test]
fn each_run_reads_as_recorded() {
    let file = format!("{WORK}/a.txt");
    let echo = "echo one; sleep 1; echo two";
    let written = format!("files {file} Write \"@@ -0,0 +1,2 @@\\n+alpha\\n+beta\\n\"");
    let edit = "tool edit {\"input\":\"[a.txt]\\nPREV\\n\"}";
    let said = "Missing file target: start the payload with @@:open relative/path.ts.";
    reads(
        "turn",
        true,
        &[
            (8, &["turn User"]),
            (10, &["accepted i3"]),
            (14, &["a open thinking \"plan it\""]),
            (15, &["a closed thinking \"plan it\""]),
            (17, &["b open answer \"Running.\""]),
            (18, &["b closed answer \"Running.\""]),
            (
                24,
                &[&format!("c open command \"{echo}\" \"\" None Running")],
            ),
            (26, &["c += \"one\\n\""]),
            (27, &["c += \"two\\n\""]),
            (29, &["c += \"\\n\\n[took 1.27s]\""]),
            (
                30,
                &[&format!(
                    "c closed command \"{echo}\" \"one\\ntwo\\n\\n\\n[took 1.27s]\" Some(0) Done"
                )],
            ),
            (41, &[&format!("d open {written} Running")]),
            (43, &[&format!("d closed {written} Done")]),
            (54, &[&format!("e open {edit} \"\" Running")]),
            (56, &[&format!("e closed {edit} \"{said}\" Failed")]),
            (63, &["f open answer \"All done.\""]),
            (64, &["f closed answer \"All done.\""]),
            (69, &["end Completed"]),
        ],
    );

    let error = "500 scripted 500 (type=mock_error)";
    let retrying = format!("a open notice Info Retrying {error}");
    reads(
        "fail_after_accept",
        true,
        &[
            (8, &["turn User"]),
            (10, &["accepted i3"]),
            (15, &[&retrying]),
            (23, &[&retrying]),
            (31, &["a ends Done"]),
            (34, &[&format!("end Failed Server {error}")]),
        ],
    );

    reads(
        "retry_followup",
        false,
        &[
            (15, &["a open notice Info Retrying …"]),
            (23, &["b open answer \"first answer \""]),
            (38, &["b closed answer \"first answer …\""]),
            (41, &["a ends Done"]),
            (43, &["c closed user \"second …\""]),
            (48, &["d open answer \"follow-up answer\""]),
            (49, &["d closed answer \"follow-up answer\""]),
            (54, &["end Completed"]),
            (62, &["turn Tool"]),
            (64, &["e closed user \"third …\""]),
            (69, &["f open answer \"follow_up while idle\""]),
            (70, &["f closed answer \"follow_up while idle\""]),
            (73, &["end Completed"]),
        ],
    );

    reads(
        "start_run",
        false,
        &[
            (10, &["turn Tool"]),
            (12, &["a closed user \"asked by the extension …\""]),
            (16, &["b open answer …"]),
            (25, &["b closed answer …"]),
            (28, &["end Completed"]),
            (35, &["turn User"]),
            (37, &["accepted i33"]),
            (47, &["end Completed"]),
        ],
    );

    reads(
        "err_cut",
        false,
        &[
            (14, &["a open answer \"partial words\""]),
            (15, &["a closed answer \"partial words\""]),
            (24, &["b open answer \"recovered\""]),
            (25, &["b closed answer \"recovered\""]),
            (30, &["end Completed"]),
        ],
    );

    let ran = "Tool call was not executed because the provider stream ended …";
    let cut = "OpenAI completions stream closed before a finish_reason was received";
    reads(
        "err_cut_tool",
        false,
        &[
            (18, &["a open command \"echo hi\" \"\" None Running"]),
            (
                19,
                &[&format!(
                    "a closed command \"echo hi\" \"{ran}\" None Failed"
                )],
            ),
            (23, &[&format!("b open notice Info Retrying {cut}")]),
            (30, &["c open answer \"done\""]),
            (31, &["c closed answer \"done\""]),
            (36, &["b ends Done"]),
            (37, &["end Completed"]),
        ],
    );

    reads(
        "err_400",
        false,
        &[
            (
                17,
                &["end Failed Other 400 bad request scripted (type=mock_error)"],
            ),
            (25, &["turn User"]),
            (27, &["accepted i23"]),
        ],
    );
    let limit = "429 rate limit exceeded (type=mock_error) retry-after-ms=3600000";
    reads(
        "err_429_long",
        false,
        &[(18, &[&format!("end Failed UsageLimit {limit}")])],
    );

    reads(
        "handled",
        false,
        &[
            (9, &["accepted i6", "finished i6"]),
            (11, &["accepted i10", "finished i10"]),
            (
                13,
                &["a closed (no turn) notice Warning Tool boom in command"],
            ),
            (15, &["accepted i12", "finished i12"]),
            (18, &["turn User"]),
            (20, &["accepted i16"]),
            (30, &["end Completed"]),
            (
                33,
                &[
                    "accepted i32",
                    "b closed (no turn) tool /context  \"Context window: 32000 tokens (3% used)\\n…\" Done",
                ],
            ),
            (34, &["finished i32"]),
            (
                36,
                &["accepted i35", "c closed (no turn) tool /session  … Done"],
            ),
            (37, &["finished i35"]),
            (
                39,
                &[
                    "accepted i38",
                    "d closed (no turn) tool /todo  \"No todos. Use /todo append <task> to start one.\" Done",
                ],
            ),
            (40, &["finished i38"]),
        ],
    );

    reads(
        "ext_run",
        false,
        &[
            (34, &["turn User"]),
            (36, &["a closed notice Info Tool custom text"]),
            (38, &["accepted i32"]),
            (54, &["end Completed"]),
            (58, &["accepted i56", "finished i56"]),
            (59, &["turn Tool"]),
            (61, &["b closed user \"later from the extension …\""]),
            (68, &["returned i67"]),
            (81, &["end Completed"]),
            (88, &["accepted i84", "finished i84"]),
        ],
    );

    reads(
        "mention",
        false,
        &[
            (10, &["accepted i3"]),
            (12, &[]),
            (16, &["a open answer \"Read it.\""]),
            (17, &["a closed answer \"Read it.\""]),
            (22, &["end Completed"]),
        ],
    );
}

#[test]
fn a_success_is_not_an_acceptance() {
    let mut drive = chat();
    let sent = instruct(&mut drive, "i1", "ours");
    assert!(sent.events.is_empty());
    assert_eq!(written(&sent)[0]["type"], "prompt");
    assert_eq!(written(&sent)[0]["message"], "ours");
    let mut busy = response(&sent);
    busy["success"] = false.into();
    busy["error"] = "Agent is already processing. Use steer().".into();
    let step = fed(&mut drive, busy);
    assert_eq!(
        step.events,
        [Event::Returned {
            instruction: "i1".into()
        }]
    );
    assert_eq!(fed(&mut drive, response(&sent)), Step::default());
    let failed = json!({"type": "prompt_result", "id": written(&sent)[0]["id"],
        "status": "error", "error": {"message": "Agent is already processing."}});
    assert_eq!(fed(&mut drive, failed), Step::default());
    let step = fed(&mut drive, json!({"type": "agent_start"}));
    let [
        Event::TurnStarted {
            by: TurnBy::Tool, ..
        },
    ] = &step.events[..]
    else {
        panic!("{:?}", step.events);
    };
    drive.step(Input::Ended {
        code: None,
        signal: None,
    });
}

#[test]
fn an_instruction_dropped_before_it_ran_comes_back() {
    let result = |sent: &Step, status: &str| {
        json!({"type": "prompt_result", "id": written(sent)[0]["id"], "status": status,
            "agentInvoked": false, "error": {"message": "no model\u{1b}[31m"}})
    };
    let cases = [
        (
            "aborted",
            Event::Returned {
                instruction: "i1".into(),
            },
        ),
        (
            "error",
            Event::Refused {
                instruction: "i1".into(),
                message: "no model".into(),
            },
        ),
    ];
    for (status, expected) in cases {
        let mut drive = chat();
        let sent = instruct(&mut drive, "i1", "go");
        assert!(fed(&mut drive, response(&sent)).events.is_empty());
        assert_eq!(fed(&mut drive, result(&sent, status)).events, [expected]);
        // Nothing is left that a later run could answer.
        let step = fed(&mut drive, json!({"type": "agent_start"}));
        let [
            Event::TurnStarted {
                by: TurnBy::Tool, ..
            },
        ] = &step.events[..]
        else {
            panic!("{:?}", step.events);
        };
    }
}

#[test]
fn an_instruction_is_accepted_even_if_its_line_was_lost() {
    let accepted = |step: &Step| {
        let accepted = |event: &&Event| matches!(event, Event::Accepted { .. });
        step.events.iter().filter(accepted).count()
    };
    let begun = |drive: &mut super::open_tests::Drive, id: &str| {
        let sent = instruct(drive, id, "work");
        fed(drive, response(&sent));
        fed(drive, json!({"type": "agent_start"}));
        sent
    };
    let mut drive = chat();
    begun(&mut drive, "i1");
    assert_eq!(accepted(&fed(&mut drive, recorded("turn", 12))), 1);
    for line in 13..=66 {
        assert_eq!(accepted(&fed(&mut drive, recorded("turn", line))), 0);
    }

    for (status, count) in [("completed", 1), ("aborted", 0)] {
        let mut drive = chat();
        let sent = begun(&mut drive, "i1");
        let result = json!({"type": "prompt_result", "id": written(&sent)[0]["id"],
            "status": status});
        let step = fed(&mut drive, result);
        assert_eq!(accepted(&step), count, "{status}");
        assert_eq!(ends(&step.events).len(), 1);
    }
}

#[test]
fn an_output_without_a_command_is_a_notice() {
    let mut drive = chat();
    instruct(&mut drive, "i1", "plain");
    let step = fed(
        &mut drive,
        json!({"type": "command_output", "text": "said\u{1b}[1m"}),
    );
    let [Event::Item(update)] = &step.events[..] else {
        panic!("{:?}", step.events);
    };
    assert_eq!(
        update.body,
        ChatItemBody::Notice {
            level: NoticeLevel::Info,
            code: NoticeCode::Tool,
            text: "said".into()
        }
    );
}

#[test]
fn a_command_that_prints_and_then_runs_is_accepted_once() {
    let mut drive = chat();
    let content = ChatContent::Command {
        name: "review".into(),
        args: String::new(),
    };
    let sent = instruct_with(&mut drive, "i1", content);
    assert_eq!(written(&sent)[0]["message"], "/review");
    let step = fed(
        &mut drive,
        json!({"type": "command_output", "text": "reviewing"}),
    );
    let [Event::Accepted { .. }, Event::Item(_)] = &step.events[..] else {
        panic!("{:?}", step.events);
    };
    let mut all = Vec::new();
    for line in [
        response(&sent),
        json!({"type": "agent_start"}),
        recorded("turn", 12),
        json!({"type": "prompt_result", "id": written(&sent)[0]["id"], "status": "completed"}),
    ] {
        all.extend(fed(&mut drive, line).events);
    }
    let accepted = all.iter().any(|e| matches!(e, Event::Accepted { .. }));
    assert!(!accepted, "{all:?}");
    assert_eq!(ends(&all), [&TurnEnd::Completed]);
}

#[test]
fn a_second_end_says_nothing() {
    let mut drive = chat();
    let sent = instruct(&mut drive, "i1", "go");
    fed(&mut drive, response(&sent));
    fed(&mut drive, json!({"type": "agent_start"}));
    let mut result: Value = recorded("turn", 69);
    result["id"] = written(&sent)[0]["id"].clone();
    let end = recorded("turn", 67);
    assert_eq!(fed(&mut drive, end.clone()), Step::default());
    assert!(!fed(&mut drive, result.clone()).events.is_empty());
    assert_eq!(fed(&mut drive, result), Step::default());
    assert_eq!(fed(&mut drive, end), Step::default());
    drive.end();
}

#[test]
fn nothing_is_sent_after_the_close() {
    let mut drive = chat();
    drive.step(Input::Close);
    let step = instruct(&mut drive, "i1", "go");
    assert!(step.writes.is_empty());
    assert_eq!(
        step.events,
        [Event::Returned {
            instruction: "i1".into()
        }]
    );
    drive.end();
}
