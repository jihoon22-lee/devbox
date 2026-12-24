//! Compaction, against the recorded traces and made-up lines.

use super::Part;
use super::open_tests::{Talk, answered};
use super::replay::{ANTIGRAVITY, OPENCODE, Traced, replay};
use super::turn_tests::{accepted, answer, open_with, say, update};
use crate::adapter::antigravity::Antigravity;
use crate::adapter::opencode::OpenCode;
use crate::adapter::*;
use crate::model::{ChatItemBody, ItemStatus};
use serde_json::{Value, json};

const TOOLS: [&dyn Part; 2] = [&OpenCode, &Antigravity];

/// What one event says, as far as the table of the plan does. `None` for what it leaves out.
fn told(event: &Event) -> Option<String> {
    Some(match event {
        Event::Item(item) => match &item.body {
            ChatItemBody::Compaction { status } => format!("Compaction {status:?} {}", item.key),
            ChatItemBody::Notice { level, text, .. } => format!("{level:?} {text}"),
            ChatItemBody::Answer { .. } => format!("answer {}", item.key),
            _ => return None,
        },
        Event::Accepted { instruction } => format!("Accepted {instruction}"),
        Event::Returned { instruction } => format!("Returned {instruction}"),
        Event::TurnStarted { turn, by, quiet } => format!("start {turn} {by:?} {quiet}"),
        Event::TurnEnded { end, .. } => match end {
            TurnEnd::Failed { reason, .. } => format!("end Failed {reason:?}"),
            end => format!("end {end:?}"),
        },
        Event::Tokens(count) => format!("tokens {} {}", count.input, count.output),
        Event::Closed { key, status } => format!("Closed {key} {status:?}"),
        Event::Context { used, size } => match (used, size) {
            (None, None) => "Context none".into(),
            _ => format!("Context {} {}", used.unwrap_or(0), size.unwrap_or(0)),
        },
        Event::Features(features) => format!("steer {}", features.steer),
        Event::CompactFailed { message } => format!("CompactFailed {message}"),
        _ => return None,
    })
}

type Rows = &'static [(usize, &'static [&'static str])];

#[test]
fn every_recorded_compaction_gives_its_events() {
    let rows: [(&Traced, &str, Rows); 5] = [
        (
            &OPENCODE,
            "09-compaction-updates",
            &[
                (
                    15,
                    &[
                        "start g1-t3 User true",
                        "Compaction Running g1-t3/1",
                        "steer false",
                    ],
                ),
                (27, &["Compaction Done g1-t3/1", "Context none"]),
                (28, &["end Completed", "steer true"]),
                (34, &["Accepted line-33", "Compaction Running g1-t5/1"]),
                (35, &["Compaction Done g1-t5/1", "Context none"]),
                (
                    38,
                    &["tokens 101008 80", "Closed g1-t5/2 Done", "end Completed"],
                ),
            ],
        ),
        (
            &OPENCODE,
            "09-compaction-busy",
            &[
                (
                    11,
                    &[
                        "start g1-t2 User true",
                        "Compaction Running g1-t2/1",
                        "steer false",
                    ],
                ),
                (13, &["Returned line-13"]),
                (15, &["Returned line-15"]),
                (18, &["Compaction Stopped g1-t2/1"]),
                (19, &["end Interrupted", "steer true"]),
            ],
        ),
        (
            &OPENCODE,
            "15-compaction-failed",
            &[
                (
                    13,
                    &[
                        "Compaction Failed g1-t2/1",
                        "Warning mock compaction refused",
                    ],
                ),
                (14, &["end Completed", "steer true"]),
                (16, &["Accepted line-15", "answer g1-t3/1"]),
            ],
        ),
        (
            &ANTIGRAVITY,
            "09-compaction",
            &[
                (17, &["Accepted line-16", "answer g1-t3/1"]),
                (18, &["Closed g1-t3/1 Done", "end Completed"]),
                (
                    19,
                    &[
                        "start g1-t4 User true",
                        "Compaction Running g1-t4/1",
                        "steer false",
                    ],
                ),
                (20, &[]),
                (
                    21,
                    &[
                        "tokens 1001001 60",
                        "Closed g1-t4/1 Done",
                        "Context none",
                        "end Completed",
                        "steer true",
                    ],
                ),
                (24, &["Context 1022 1048576"]),
                (
                    37,
                    &["Closed g1-t8/1 Stopped", "end Interrupted", "steer true"],
                ),
            ],
        ),
        (
            &ANTIGRAVITY,
            "15-compaction-failed",
            &[(
                18,
                &["Closed g1-t3/1 Failed", "end Failed Server", "steer true"],
            )],
        ),
    ];
    for (traced, name, rows) in rows {
        let replayed = replay(traced, name);
        let actual: Vec<(usize, Vec<String>)> = rows
            .iter()
            .map(|&(line, _)| {
                let events = replayed.events.get(&line).into_iter().flatten();
                (line, events.filter_map(told).collect())
            })
            .collect();
        let expected: Vec<(usize, Vec<String>)> = rows
            .iter()
            .map(|&(line, told)| (line, told.iter().map(|&t| t.to_owned()).collect()))
            .collect();
        assert_eq!(actual, expected, "{name}");
        // What Antigravity compacts by itself is not seen.
        if name == "09-compaction" {
            let unseen = (30..=34).filter_map(|line| replayed.events.get(&line));
            let shown = unseen.flatten().any(|event| {
                matches!(event, Event::Item(item)
                    if matches!(item.body, ChatItemBody::Compaction { .. }))
            });
            assert!(!shown);
        }
    }
}

fn compact(talk: &mut Talk) -> Step {
    talk.feed(Input::Do(Command::Compact))
}

fn refused(message: &str) -> Event {
    Event::CompactFailed {
        message: message.into(),
    }
}

/// An open conversation that has a history.
fn resumed(part: &'static dyn Part) -> Talk {
    let open = Open {
        generation: 1,
        folder: "/w".into(),
        conversation: Some(Conversation {
            id: "n1".into(),
            used: true,
        }),
        ..Open::default()
    };
    let mut talk = answered(part, open);
    if talk.asked() == "session/list" {
        talk.reply(json!({"sessions": []}));
    }
    talk.reply(json!({}));
    talk.events.clear();
    talk
}

fn prompt(talk: &Talk) -> Value {
    let prompts = talk.written.iter().rev();
    let mut prompts = prompts.filter(|line| line["method"] == "session/prompt");
    prompts.next().expect("a prompt").clone()
}

#[test]
fn compacting_is_refused_before_it_is_written() {
    for part in TOOLS {
        let new = || {
            open_with(
                part,
                Open {
                    generation: 1,
                    folder: "/w".into(),
                    ..Open::default()
                },
            )
        };
        let turned_down = |talk: &mut Talk, message: &str| {
            let step = compact(talk);
            assert_eq!(step.writes, []);
            assert_eq!(step.events, [refused(message)]);
        };
        turned_down(&mut new(), "아직 압축할 대화가 없습니다.");
        // An instruction waits, then its turn is open.
        let mut talk = resumed(part);
        talk.feed(super::turn_tests::instruct("i1", say("hi")));
        talk.events.clear();
        turned_down(&mut talk, "도구가 일하는 중입니다.");
        let mut talk = resumed(part);
        talk.give(super::turn_tests::instruct("i1", say("hi")));
        talk.events.clear();
        turned_down(&mut talk, "도구가 일하는 중입니다.");
        // After `Close`.
        let mut talk = resumed(part);
        talk.give(Input::Close);
        talk.events.clear();
        turned_down(&mut talk, "대화를 끝내는 중입니다.");
        // A used conversation that was reopened compacts at once.
        let mut talk = resumed(part);
        compact(&mut talk);
        let sent = prompt(&talk);
        assert_eq!(sent["params"]["prompt"][0]["text"], "/compact");
        // As does one in which an instruction was accepted.
        let mut talk = new();
        talk.feed(super::turn_tests::instruct("i1", say("hi")));
        let told = update(&mut talk, answer("m1", "one"));
        assert!(told.contains(&accepted("i1")));
        let id = prompt(&talk)["id"].clone();
        talk.line(&json!({"id": id, "result": {"stopReason": "end_turn"}}));
        let step = compact(&mut talk);
        assert_eq!(step.writes.len(), 1);
    }
}

#[test]
fn a_compaction_ends_with_its_turn() {
    let replies = [
        (
            json!({"result": {"stopReason": "end_turn"}}),
            ItemStatus::Done,
        ),
        (
            json!({"result": {"stopReason": "cancelled"}}),
            ItemStatus::Stopped,
        ),
        (
            json!({"result": {"stopReason": "max_tokens"}}),
            ItemStatus::Failed,
        ),
        (
            json!({"error": {"code": -32603, "message": "boom"}}),
            ItemStatus::Failed,
        ),
    ];
    for part in TOOLS {
        for (reply, status) in replies.clone() {
            let mut talk = resumed(part);
            let step = compact(&mut talk);
            let started = Event::TurnStarted {
                turn: "g1-t1".into(),
                by: TurnBy::User,
                quiet: true,
            };
            assert_eq!(step.events[0], started);
            let mut line = reply;
            line["id"] = prompt(&talk)["id"].clone();
            let events = talk.line(&line).events;
            let closed = Event::Closed {
                key: "g1-t1/1".into(),
                status,
            };
            assert_eq!(events[0], closed, "{events:?}");
            let context = Event::Context {
                used: None,
                size: None,
            };
            assert_eq!(events.contains(&context), status == ItemStatus::Done);
            assert!(matches!(
                events.iter().rev().nth(1),
                Some(Event::TurnEnded { .. })
            ));
            assert!(
                !events
                    .iter()
                    .any(|e| matches!(e, Event::CompactFailed { .. }))
            );
        }
        // Only what was not written has no turn.
        let mut talk = resumed(part);
        let step = talk.give(Input::Do(Command::Compact));
        let events = talk.give(Input::NotWritten(step.writes[0].id)).events;
        assert_eq!(events, [refused("")]);
    }
}

#[test]
fn nothing_is_written_into_a_compaction() {
    for part in TOOLS {
        let mut talk = resumed(part);
        compact(&mut talk);
        let step = talk.feed(Input::Do(Command::Steer {
            id: "s1".into(),
            turn: "g1-t1".into(),
            content: say("more"),
        }));
        assert_eq!(step.writes, []);
        let returned = Event::Returned {
            instruction: "s1".into(),
        };
        assert_eq!(step.events, [returned]);
    }
}

#[test]
fn a_compaction_that_was_answered_did_arrive() {
    for part in TOOLS {
        let mut talk = resumed(part);
        talk.events.clear();
        let step = talk.give(Input::Do(Command::Compact));
        let id = prompt(&talk)["id"].clone();
        let reply = json!({"id": id, "result": {"stopReason": "end_turn"}});
        talk.give(Input::Line {
            stream: Stream::Out,
            bytes: reply.to_string().as_bytes(),
        });
        let late = talk.give(Input::NotWritten(step.writes[0].id));
        assert_eq!((late.events, late.writes), (vec![], vec![]));
    }
}
