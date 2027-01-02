//! The recorded traces.

use super::*;
use crate::adapter::acp::replay::{ANTIGRAVITY, OPENCODE, Replay, Traced, replay};
use crate::model::ChatAsk;

/// What one event says, as far as the table of the plan does. `None` for what it leaves out.
/// `-` stands before an item that belongs to no turn.
fn told(event: &Event) -> Option<String> {
    Some(match event {
        Event::Item(item) => {
            let turnless = if item.turn.is_none() { "-" } else { "" };
            let key = &item.key;
            let body = match &item.body {
                ChatItemBody::Answer { text, .. } => {
                    let start: String = text.chars().take(12).collect();
                    format!("answer {key} {start:?}")
                }
                ChatItemBody::Command {
                    status,
                    command,
                    output,
                    exit_code,
                    ..
                } => match status {
                    ItemStatus::Running => format!("Command {key} Running {command:?}"),
                    _ => {
                        let start: String = output.text.chars().take(32).collect();
                        format!("Command {key} {status:?} {exit_code:?} {start:?}")
                    }
                },
                ChatItemBody::Tool { status, name, .. } => format!("Tool {key} {status:?} {name}"),
                ChatItemBody::Plan { text, .. } => format!("Plan {text:?}"),
                ChatItemBody::Notice { code, text, .. } => format!("{code:?} {key} {text}"),
                ChatItemBody::Request(card) => format!(
                    "request {} {:?} about {} {}",
                    card.id,
                    card.answers,
                    card.about.as_deref().unwrap_or("-"),
                    if card.complete { "complete" } else { "cut" }
                ),
                _ => return None,
            };
            format!("{turnless}{body}")
        }
        Event::Work(Some(work)) => {
            assert!(work.iter().all(|work| !work.process));
            let listed: Vec<String> = work
                .iter()
                .map(|work| {
                    let turn = work.turn.as_deref().unwrap_or("-");
                    format!("{:?} {turn}", work.command)
                })
                .collect();
            format!("Work [{}]", listed.join(", "))
        }
        Event::Accepted { instruction } => format!("Accepted {instruction}"),
        Event::Returned { instruction } => format!("Returned {instruction}"),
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
    events.filter_map(told).collect()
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

#[test]
fn every_recorded_subagent_and_timer_gives_its_events() {
    check(
        &OPENCODE,
        "14-subagent",
        &[
            (9, &["Tool g1-t1/1 Running subagent"]),
            (10, &["Work [\"child task\" g1-t1]"]),
            (12, &["Tool g1-t1/1 Done subagent"]),
            (
                16,
                &[
                    "tokens 2006 40 0 0",
                    "Closed g1-t1/2 Done",
                    "end g1-t1 Completed",
                ],
            ),
            (18, &["-Command g1-x1 Running \"echo child\""]),
            (
                19,
                &["-request g1-r1 [AllowOnce, Refuse] about g1-x1 complete"],
            ),
            (20, &["closed g1-r1"]),
            (22, &["-Command g1-x1 Done Some(0) \"child\\n\""]),
            (24, &["Work []"]),
            (25, &["start g1-t2 Tool", "answer g1-t2/1 \"after tool: \""]),
        ],
    );
    check(
        &OPENCODE,
        "14-subagent-refused",
        &[
            (20, &["closed g1-r1"]),
            (
                21,
                &["-Command g1-x1 Refused None \"The user declined this tool call\""],
            ),
            (22, &["Work []"]),
            (23, &["start g1-t2 Tool", "answer g1-t2/1 \"after tool: \""]),
        ],
    );
    let closed = check(
        &OPENCODE,
        "14-subagent-closed",
        &[
            (10, &["Work [\"slow child\" g1-t1]"]),
            (25, &[]),
            (27, &["Work []"]),
            (28, &["start g1-t2 Tool", "answer g1-t2/1 \"after tool: \""]),
            (
                29,
                &[
                    "Closed g1-t2/1 Done",
                    "end g1-t2 Completed",
                    "start g1-t3 User",
                ],
            ),
            (30, &["Accepted line-29", "answer g1-t3/1 \"after\""]),
            (
                32,
                &[
                    "tokens 3014 60 0 0",
                    "Closed g1-t3/1 Done",
                    "end g1-t3 Completed",
                ],
            ),
        ],
    );
    assert_eq!(wrote(&closed, 25), ["session/close"]);
    check(
        &OPENCODE,
        "14-subagent-then-prompt",
        &[
            (10, &["Work [\"slow child\" g1-t1]"]),
            (21, &["start g1-t2 User"]),
            (22, &["Accepted line-21", "answer g1-t2/1 \"mine\""]),
            (
                24,
                &[
                    "tokens 3012 60 0 0",
                    "Closed g1-t2/1 Done",
                    "end g1-t2 Completed",
                ],
            ),
            (30, &["Work []"]),
            (31, &["start g1-t3 Tool", "answer g1-t3/1 \"mine\""]),
        ],
    );
    let stopped = check(
        &OPENCODE,
        "14-selfrun-stopped",
        &[
            (24, &["Work []"]),
            (25, &["start g1-t2 Tool"]),
            (26, &["Command g1-t2/1 Running \"touch no\""]),
            (
                27,
                &["request g1-r2 [AllowOnce, RefuseAndStop] about g1-t2/1 complete"],
            ),
            (28, &["closed g1-r2"]),
            (
                30,
                &["Command g1-t2/1 Stopped None \"The user declined this tool call\""],
            ),
            (31, &[]),
            (33, &["end g1-t2 Interrupted"]),
            (35, &["start g1-t3 User"]),
            (36, &["Accepted line-35", "answer g1-t3/1 \"after\""]),
            (
                38,
                &[
                    "tokens 3015 60 0 0",
                    "Closed g1-t3/1 Done",
                    "end g1-t3 Completed",
                ],
            ),
        ],
    );
    assert_eq!(wrote(&stopped, 28), ["session/close", "reply"]);
    assert_eq!(wrote(&stopped, 31), ["session/resume"]);
    // It does not announce its subagents, so the card can only be refused.
    let todo = check(
        &OPENCODE,
        "03-subagent-todo",
        &[
            (15, &["start g1-t2 User"]),
            (16, &["-request g1-r1 [Refuse] about - cut"]),
            (17, &["closed g1-r1"]),
            (18, &["Accepted line-15"]),
            (19, &["Plan \"[ ] step\""]),
            (20, &["Plan \"[ ] step\""]),
            (
                23,
                &[
                    "tokens 4020 80 0 0",
                    "Closed g1-t2/2 Done",
                    "end g1-t2 Completed",
                ],
            ),
        ],
    );
    let asked = todo.events[&16].iter().find_map(|event| match event {
        Event::Item(item) => match &item.body {
            ChatItemBody::Request(card) => Some(card.ask.clone()),
            _ => None,
        },
        _ => None,
    });
    assert!(
        matches!(&asked, Some(ChatAsk::Permission { subject, .. }) if subject == "child task"),
        "{asked:?}"
    );
    assert_eq!(todo.sent[&17][0]["result"]["outcome"]["optionId"], "reject");
    let listed = |event: &Event| matches!(event, Event::Work(_));
    assert!(!todo.events.values().flatten().any(listed));
    check(
        &ANTIGRAVITY,
        "11-cron",
        &[
            (13, &["Accepted line-11", "Tool g1-t2/1 Running schedule"]),
            (14, &["answer g1-t2/2 \"after tool: \""]),
            (
                16,
                &[
                    "tokens 3009 60 0 0",
                    "Closed g1-t2/2 Done",
                    "Closed g1-t2/1 Done",
                    "Work [\"schedule: * * * * * [[text cron-woke]]\" g1-t2]",
                    "end g1-t2 Completed",
                ],
            ),
            (
                18,
                &[
                    "start g1-t3 Tool",
                    "answer g1-t3/1 \"cron-woke\"",
                    "steer false",
                ],
            ),
            (
                20,
                &["Closed g1-t3/1 Done", "end g1-t3 Completed", "steer true"],
            ),
        ],
    );
    let ended = check(
        &ANTIGRAVITY,
        "11-cron-ended",
        &[
            (
                12,
                &[
                    "tokens 2004 40 0 0",
                    "Closed g1-t1/2 Done",
                    "Closed g1-t1/1 Done",
                    "Work [\"schedule: 0 0 1 1 * [[text woke-up]]\" g1-t1]",
                    "end g1-t1 Completed",
                ],
            ),
            (14, &[]),
            (15, &["Work []"]),
            (16, &[]),
            (17, &["start g1-t2 User"]),
            (19, &["Accepted line-17", "answer g1-t2/1 \"next\""]),
            (
                20,
                &[
                    "tokens 3010 60 0 0",
                    "Closed g1-t2/1 Done",
                    "end g1-t2 Completed",
                ],
            ),
        ],
    );
    assert_eq!(wrote(&ended, 14), ["session/cancel"]);
    check(
        &ANTIGRAVITY,
        "11-background-later-cancel",
        &[
            (
                18,
                &[
                    "tokens 2004 40 0 0",
                    "Closed g1-t1/3 Done",
                    "Closed g1-t1/1 Done",
                    "Work [\"schedule: 0 0 1 1 * [[text woke-up]]\" g1-t1]",
                    "end g1-t1 Completed",
                ],
            ),
            (19, &["start g1-t2 User"]),
            (24, &["Work []"]),
            (
                26,
                &["Command g1-t1/2 Stopped Some(-1) \"Command was terminated by signal\""],
            ),
            (
                27,
                &[
                    "tokens 3009 60 0 0",
                    "Closed g1-t2/1 Done",
                    "end g1-t2 Interrupted",
                ],
            ),
        ],
    );
}
