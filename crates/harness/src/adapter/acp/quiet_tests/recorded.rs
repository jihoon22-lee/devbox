//! The recorded traces.

use super::*;
use crate::adapter::acp::replay::{ANTIGRAVITY, OPENCODE, Replay, Traced, replay};

/// What one event says, as far as the table of the plan does. `None` for what it leaves out.
fn told(event: &Event) -> Option<String> {
    Some(match event {
        Event::Item(item) => match &item.body {
            ChatItemBody::Answer { text, .. } => {
                let start: String = text.chars().take(12).collect();
                format!("answer {} {start:?}", item.key)
            }
            ChatItemBody::Command {
                status,
                command,
                output,
                exit_code,
                ..
            } => match status {
                ItemStatus::Running => format!("Command {} Running {command:?}", item.key),
                _ => {
                    let start: String = output.text.chars().take(32).collect();
                    format!("Command {} {status:?} {exit_code:?} {start:?}", item.key)
                }
            },
            ChatItemBody::Tool { status, name, .. } => {
                format!("Tool {} {status:?} {name}", item.key)
            }
            ChatItemBody::Notice { code, text, .. } => {
                format!("{code:?} {} {text}", item.key)
            }
            ChatItemBody::Request(card) => format!(
                "request {} {:?} about {}",
                card.id,
                card.answers,
                card.about.as_deref().unwrap_or("-")
            ),
            _ => return None,
        },
        Event::Accepted { instruction } => format!("Accepted {instruction}"),
        Event::Returned { instruction } => format!("Returned {instruction}"),
        Event::Refused { instruction, .. } => format!("Refused {instruction}"),
        Event::TurnStarted { turn, by, .. } => format!("start {turn} {by:?}"),
        Event::TurnEnded { turn, end } => format!("end {turn} {end:?}"),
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
    let mut told: Vec<String> = events.filter_map(told).collect();
    if let Some(process) = replayed.processes.get(&line) {
        told.push(format!("process {process:?}"));
    }
    told
}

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
    replayed
}

/// The methods it wrote for that line.
fn wrote(replayed: &Replay, line: usize) -> Vec<&str> {
    let written = replayed.sent.get(&line).into_iter().flatten();
    written
        .map(|line| line["method"].as_str().unwrap_or("reply"))
        .collect()
}

/// Nothing is told or written after `line`, but for what the table says.
fn quiet_after(replayed: &Replay, line: usize, but: &[usize]) {
    let after = |at: &usize| *at > line && !but.contains(at);
    assert!(!replayed.events.keys().any(after), "{:?}", replayed.events);
    assert!(!replayed.sent.keys().any(after), "{:?}", replayed.sent);
}

const NOTICE: &str = "Tool g1-t2/2 이 답만 따로 멈출 수 없어 도구를 끝냈습니다. 도구가 띄운 작업도 함께 끝났습니다. \
     따로 띄운 프로그램은 남을 수 있습니다.";
/// What both stops of OpenCode that end the process tell.
const ENDED: &[&str] = &[
    "Closed g1-t2/1 Done",
    NOTICE,
    "end g1-t2 Interrupted",
    "process CloseInput",
];
const EXITED: &str = "end g1-t2 Failed { reason: Other, message: \"The Antigravity process serving \
                      this session exited unexpectedly\" }";

#[test]
fn every_recorded_run_of_the_tool_gives_its_events() {
    check(
        &OPENCODE,
        "11-background",
        &[
            (
                11,
                &["Command g1-t1/1 Done None \"Command moved to the background \""],
            ),
            (
                14,
                &[
                    "tokens 2006 40 0 0",
                    "Closed g1-t1/2 Done",
                    "end g1-t1 Completed",
                ],
            ),
            (15, &["start g1-t2 Tool", "answer g1-t2/1 \"after tool: \""]),
            (
                16,
                &[
                    "Closed g1-t2/1 Done",
                    "end g1-t2 Completed",
                    "start g1-t3 User",
                ],
            ),
            (17, &["Accepted line-16"]),
            (18, &["Tool g1-t3/1 Failed shell"]),
        ],
    );
    check(
        &OPENCODE,
        "11-selfrun-prompt",
        &[
            (15, &["start g1-t2 Tool", "answer g1-t2/1 \"tick0 \""]),
            (
                16,
                &[
                    "Closed g1-t2/1 Done",
                    "end g1-t2 Completed",
                    "start g1-t3 User",
                ],
            ),
            (17, &["Accepted line-16", "answer g1-t3/1 \"mine\""]),
            (
                19,
                &[
                    "tokens 3014 60 0 0",
                    "Closed g1-t3/1 Done",
                    "end g1-t3 Completed",
                ],
            ),
        ],
    );
    let steering = check(
        &OPENCODE,
        "11-selfrun-steering",
        &[
            (15, &["start g1-t2 Tool", "answer g1-t2/1 \"tick0 \""]),
            (17, &["Accepted line-16"]),
            (18, &[]),
        ],
    );
    let appended = steering.events[&18].iter();
    assert!(
        appended
            .clone()
            .any(|event| matches!(event, Event::Append { .. }))
    );
    check(
        &OPENCODE,
        "11-selfrun-permission",
        &[
            (15, &["start g1-t2 Tool"]),
            (16, &["Command g1-t2/1 Running \"touch self\""]),
            (
                17,
                &["request g1-r1 [AllowOnce, RefuseAndStop] about g1-t2/1"],
            ),
            (18, &["closed g1-r1"]),
            (
                20,
                &["Command g1-t2/1 Done Some(0) \"(no output, exit code 0)\""],
            ),
            (21, &["answer g1-t2/2 \"after tool: \""]),
        ],
    );
    let stopped = check(&OPENCODE, "11-selfrun-cancel", &[(16, ENDED)]);
    assert_eq!(wrote(&stopped, 16), Vec::<&str>::new());
    quiet_after(&stopped, 16, &[]);
    let reopened = check(
        &OPENCODE,
        "14-selfrun-reopened",
        &[(18, ENDED), (23, &["Returned line-23"])],
    );
    assert_eq!(wrote(&reopened, 18), Vec::<&str>::new());
    quiet_after(&reopened, 18, &[23]);
    let nothing = check(
        &ANTIGRAVITY,
        "11-daemon-selfrun-nothing",
        &[
            (
                21,
                &[
                    "tokens 3009 60 0 0",
                    "Closed g1-t2/2 Done",
                    "end g1-t2 Completed",
                ],
            ),
            (22, &["Command g1-t2/1 Done Some(0) \"[[slow 20]]\""]),
            (
                23,
                &[
                    "start g1-t3 Tool",
                    "answer g1-t3/1 \"tick0 \"",
                    "steer false",
                ],
            ),
        ],
    );
    assert_eq!(nothing.wakes[&44], secs(2));
    check(
        &ANTIGRAVITY,
        "11-daemon-selfrun-prompt",
        &[
            (
                22,
                &[
                    "start g1-t3 Tool",
                    "answer g1-t3/1 \"tick0 \"",
                    "steer false",
                ],
            ),
            (
                28,
                &[
                    "Closed g1-t3/1 Done",
                    "end g1-t3 Completed",
                    "start g1-t4 User",
                    "steer true",
                ],
            ),
            (29, &["Accepted line-28", "answer g1-t4/1 \"tick6 \""]),
            (45, &["Closed g1-t4/1 Done", "answer g1-t4/2 \"mine\""]),
            (
                47,
                &[
                    "tokens 4018 80 0 0",
                    "Closed g1-t4/2 Done",
                    "end g1-t4 Completed",
                ],
            ),
        ],
    );
    let cancel = check(
        &ANTIGRAVITY,
        "11-daemon-selfrun-cancel",
        &[
            (30, &[]),
            (
                32,
                &["Closed g1-t3/1 Done", "end g1-t3 Interrupted", "steer true"],
            ),
        ],
    );
    assert_eq!(wrote(&cancel, 30), ["session/cancel"]);
    let permission = check(
        &ANTIGRAVITY,
        "11-selfrun-permission",
        &[
            (
                22,
                &["Command g1-t2/1 Done Some(0) \"[[call run_command {\\\"CommandLine\""],
            ),
            (
                24,
                &[
                    "start g1-t3 Tool",
                    "Command g1-t3/1 Running \"touch from-selfrun\"",
                    "steer false",
                ],
            ),
            (
                26,
                &["request g1-r2 [AllowOnce, RefuseAndStop] about g1-t3/1"],
            ),
            (
                27,
                &[
                    "closed g1-r2",
                    "end g1-t3 Completed",
                    "start g1-t4 User",
                    "steer true",
                ],
            ),
            (30, &["Command g1-t3/1 Done Some(0) \"\""]),
            (31, &["Accepted line-27", "answer g1-t4/1 \"mine\""]),
            (
                33,
                &[
                    "tokens 4019 80 0 0",
                    "Closed g1-t4/1 Done",
                    "end g1-t4 Completed",
                ],
            ),
        ],
    );
    assert_eq!(wrote(&permission, 27), ["session/prompt", "reply"]);
    check(
        &ANTIGRAVITY,
        "11-stop-pps-eof-foreground",
        &[(
            19,
            &["Closed g1-t2/1 Stopped", EXITED, "process CloseInput"],
        )],
    );
}
