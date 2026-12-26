//! The recorded traces.

use super::*;
use crate::adapter::acp::replay::{Replay, Traced};

/// What one event says, as far as the table of the plan does. `None` for what it leaves out.
fn told(event: &Event) -> Option<String> {
    Some(match event {
        Event::Item(item) => match &item.body {
            ChatItemBody::Answer { text, .. } => {
                let start: String = text.chars().take(13).collect();
                format!("answer {} {start:?}", item.key)
            }
            ChatItemBody::Command {
                status, exit_code, ..
            } => match status {
                ItemStatus::Running => "Command Running".into(),
                _ => format!("Command {status:?} {exit_code:?}"),
            },
            ChatItemBody::Tool { status, .. } => format!("Tool {status:?}"),
            ChatItemBody::Notice { code, text, .. } => {
                format!("{code:?} {} {text}", item.key)
            }
            ChatItemBody::Request(card) => format!("request {}", card.id),
            _ => return None,
        },
        Event::Accepted { instruction } => format!("Accepted {instruction}"),
        Event::Returned { instruction } => format!("Returned {instruction}"),
        Event::Refused { instruction, .. } => format!("Refused {instruction}"),
        Event::TurnStarted { turn, .. } => format!("start {turn}"),
        Event::TurnEnded { end, .. } => format!("end {end:?}"),
        Event::Tokens(count) => format!(
            "tokens {} {} {} {}",
            count.input, count.output, count.cache_read, count.cache_write
        ),
        Event::Closed { key, status } => format!("Closed {key} {status:?}"),
        Event::RequestClosed { request } => format!("closed {request}"),
        Event::Features(features) => format!("steer {}", features.steer),
        Event::InterruptFailed { .. } => "InterruptFailed".into(),
        _ => return None,
    })
}

fn at(replayed: &Replay, line: usize) -> Vec<String> {
    let events = replayed.events.get(&line).into_iter().flatten();
    events.filter_map(told).collect()
}

fn appends(replayed: &Replay, line: usize) -> bool {
    let mut events = replayed.events.get(&line).into_iter().flatten();
    events.any(|event| matches!(event, Event::Append { .. }))
}

const UNREAD: &str = "Tool g1-t6/2 개입한 지시를 모델이 읽기 전에 답이 끝났습니다. 다음 지시를 보내면 함께 \
                      전해집니다. 같은 지시를 다시 보내지 마세요.";

type Rows = &'static [(usize, &'static [&'static str])];

fn check(traced: &Traced, name: &str, rows: Rows) -> Replay {
    let replayed = replay(traced, name);
    let lines: Vec<(usize, Vec<String>)> = rows
        .iter()
        .map(|&(line, _)| (line, at(&replayed, line)))
        .collect();
    let expected: Vec<(usize, Vec<String>)> = rows
        .iter()
        .map(|&(line, told)| (line, told.iter().map(|&t| t.to_owned()).collect()))
        .collect();
    assert_eq!(lines, expected, "{name}");
    // What was written to stop or steer is what the trace has, beside the id.
    let trace = traced.lines(name);
    for (&line, written) in &replayed.sent {
        for sent in written {
            let method = sent["method"].as_str().unwrap_or_default();
            if !matches!(
                method,
                "session/cancel" | "session/prompt" | "_session/steering"
            ) {
                continue;
            }
            let theirs = &trace[line - 1]["msg"];
            let mut params = theirs["params"].clone();
            // The probe names its own messages.
            params.as_object_mut().map(|all| all.remove("messageId"));
            assert_eq!(sent["params"], params, "{name}:{line}");
            // A second prompt of the trace is a steering request for a tool that has one.
            if theirs["method"] != "session/prompt" || method != "_session/steering" {
                assert_eq!(sent["method"], theirs["method"], "{name}:{line}");
            }
        }
    }
    replayed
}

fn wrote(replayed: &Replay, line: usize) -> Vec<Value> {
    replayed.sent.get(&line).cloned().unwrap_or_default()
}

#[test]
fn every_recorded_steer_and_stop_gives_its_events() {
    check(
        &OPENCODE,
        "04-second-prompt-during-output",
        &[
            (8, &["Accepted line-5", "answer g1-t1/1 \"tick0 \""]),
            (16, &["Accepted line-13"]),
            (18, &["Accepted line-15"]),
            (27, &["Closed g1-t1/1 Done", "answer g1-t1/2 \"tick0 \""]),
            (
                41,
                &["tokens 2007 40 0 0", "Closed g1-t1/2 Done", "end Completed"],
            ),
            (43, &["Returned line-17"]),
            (46, &["start g1-t2"]),
        ],
    );
    check(
        &OPENCODE,
        "04-second-prompt-during-command",
        &[
            (9, &["Command Running"]),
            (14, &["Accepted line-11"]),
            (16, &["Accepted line-13"]),
            (17, &["Command Done Some(0)"]),
            (
                20,
                &["tokens 2008 40 0 0", "Closed g1-t1/2 Done", "end Completed"],
            ),
            (22, &["Returned line-15"]),
        ],
    );
    check(
        &OPENCODE,
        "03-error-429",
        &[
            (8, &["Accepted line-5", "Retrying g1-t1/retry mock 429"]),
            (9, &["Closed g1-t1/retry Done"]),
            (10, &["Retrying g1-t1/retry mock 429"]),
            (18, &["Retrying g1-t1/retry mock 429"]),
            (20, &["Closed g1-t1/retry Done", "end Interrupted"]),
        ],
    );
    let stops = check(
        &OPENCODE,
        "06-cancel",
        &[
            (17, &["Closed g1-t1/1 Done", "end Interrupted"]),
            (23, &["Command Stopped None"]),
            (25, &["tokens 1004 20 0 0", "end Interrupted"]),
            (29, &["request g1-r1"]),
            (30, &["closed g1-r1"]),
            (31, &[]),
            (32, &["Command Stopped None"]),
            (34, &["tokens 2011 40 0 0", "end Interrupted"]),
            (57, &["request g1-r3"]),
            (58, &["closed g1-r3"]),
            (60, &["Tool Stopped"]),
            (62, &["tokens 5050 100 0 0", "end Interrupted"]),
            (69, &["Tool Stopped"]),
            (71, &["tokens 6069 120 0 0", "end Interrupted"]),
            (93, &["Command Refused None"]),
            (94, &["Command Stopped None"]),
            (98, &["tokens 9143 180 0 0", "end Interrupted"]),
        ],
    );
    let cancelled = json!({"outcome": {"outcome": "cancelled"}});
    let written = wrote(&stops, 30);
    assert_eq!(written.len(), 2);
    assert_eq!(written[0]["method"], "session/cancel");
    assert_eq!(written[1]["id"], 0);
    assert_eq!(written[1]["result"], cancelled);
    assert_eq!(wrote(&stops, 31), Vec::<Value>::new());
    assert_eq!(wrote(&stops, 58)[1]["result"], json!({"action": "cancel"}));

    check(
        &ANTIGRAVITY,
        "03-error-429",
        &[
            (11, &["start g1-t2"]),
            (14, &["Accepted line-11", "end Interrupted"]),
            (16, &["Accepted line-15", "answer g1-t3/1 \"recovered\""]),
        ],
    );
    let output = check(
        &ANTIGRAVITY,
        "04-second-prompt-during-output",
        &[
            (16, &[]),
            (17, &["Accepted line-15"]),
            (
                25,
                &["Closed g1-t1/1 Done", "answer g1-t1/2 \"second-answer\""],
            ),
            (
                27,
                &["tokens 2004 40 0 0", "Closed g1-t1/2 Done", "end Completed"],
            ),
        ],
    );
    assert!(appends(&output, 17));
    check(
        &ANTIGRAVITY,
        "04-second-prompt-during-command",
        &[
            (16, &["tokens 1001 20 0 0"]),
            (17, &["Command Done Some(0)"]),
            (
                18,
                &["Accepted line-15", "answer g1-t1/2 \"second-answer\""],
            ),
            (
                20,
                &["tokens 2005 40 0 0", "Closed g1-t1/2 Done", "end Completed"],
            ),
        ],
    );
    for (name, line) in [
        ("04-second-prompt-during-permission", 13),
        ("04-second-prompt-during-question", 12),
    ] {
        let replayed = replay(&ANTIGRAVITY, name);
        assert_eq!(at(&replayed, line), [format!("Returned line-{line}")]);
        assert_eq!(wrote(&replayed, line), Vec::<Value>::new(), "{name}");
        let ends = replayed.events.values().flatten();
        let ends = ends.filter(|event| matches!(event, Event::TurnEnded { .. }));
        assert_eq!(ends.count(), 1, "{name}");
    }
    let cancel = check(
        &ANTIGRAVITY,
        "06-cancel",
        &[
            (
                19,
                &[
                    "tokens 1001 20 0 0",
                    "Closed g1-t1/1 Done",
                    "end Interrupted",
                ],
            ),
            (28, &["Command Stopped Some(-1)"]),
            (29, &["tokens 2003 40 0 0", "end Interrupted"]),
            (34, &["closed g1-r2", "steer true"]),
            (36, &["Command Stopped None"]),
            (37, &["tokens 3008 60 0 0", "end Interrupted"]),
            (44, &["closed g1-r3", "steer true"]),
            (45, &["Tool Stopped"]),
            (46, &["tokens 4016 80 0 0", "end Interrupted"]),
            (59, &[]),
            (60, &["Accepted line-58"]),
            (
                67,
                &[
                    "tokens 6040 120 0 0",
                    "Closed g1-t6/1 Done",
                    UNREAD,
                    "end Interrupted",
                ],
            ),
            (69, &[]),
            (
                72,
                &[
                    "tokens 7055 140 0 0",
                    "Closed g1-t7/1 Done",
                    "end Completed",
                ],
            ),
        ],
    );
    assert!(appends(&cancel, 60));
    check(
        &ANTIGRAVITY,
        "06-cancel-at-once",
        &[
            (13, &["Accepted line-11", "end Interrupted"]),
            (17, &["Accepted line-14", "end Interrupted"]),
        ],
    );
    check(
        &ANTIGRAVITY,
        "11-background-cancel",
        &[
            (19, &["answer g1-t2/2 \"after tool: {\""]),
            (22, &["Closed g1-t2/2 Done", "Command Stopped None"]),
            (23, &["tokens 3009 60 0 0", "end Interrupted"]),
        ],
    );
    check(
        &ANTIGRAVITY,
        "11-background-second-prompt",
        &[
            (22, &["tokens 3009 60 0 0"]),
            (
                23,
                &[
                    "Accepted line-21",
                    "Closed g1-t2/2 Done",
                    "answer g1-t2/3 \"mine\"",
                ],
            ),
            (25, &["Closed g1-t2/3 Done", "Command Done Some(0)"]),
            (26, &["answer g1-t2/4 \"mine\""]),
            (
                28,
                &[
                    "tokens 5025 100 0 0",
                    "Closed g1-t2/4 Done",
                    "end Completed",
                ],
            ),
        ],
    );
}
