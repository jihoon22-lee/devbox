//! Instructions, turns and what is in them, against the recorded runs.

use super::open_tests::{Drive, FRESH, open, state};
use crate::adapter::rpc::replay::{Play, Replay, replay};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};
use std::collections::HashMap;

/// The line `line` of a recorded run of Pi, as the tool wrote it.
pub(super) fn recorded(name: &str, line: usize) -> Value {
    let file = format!(
        "{}/fixtures/pi/1.10.0/{name}.jsonl",
        env!("CARGO_MANIFEST_DIR")
    );
    let trace = std::fs::read_to_string(file).expect("a fixture");
    let line = trace.lines().nth(line - 1).expect("the line");
    let mut line: Value = serde_json::from_str(line).expect("a trace line");
    line["msg"].take()
}

/// An adapter with an open conversation in the folder `/w`.
pub(super) fn chat() -> Drive {
    let mut drive = Drive::new(open());
    drive.told(state(FRESH, "/sessions/s.jsonl", 0));
    drive
}

pub(super) fn fed(drive: &mut Drive, line: Value) -> Step {
    drive.line(Stream::Out, line)
}

pub(super) fn command(drive: &mut Drive, command: Command) -> Step {
    drive.step(Input::Do(command))
}

pub(super) fn instruct(drive: &mut Drive, id: &str, text: &str) -> Step {
    command(
        drive,
        Command::Instruct {
            id: id.into(),
            content: ChatContent::Text {
                text: text.into(),
                images: vec![],
            },
            settings: ChosenSettings::default(),
            images: vec![],
        },
    )
}

pub(super) fn sent(step: &Step) -> Vec<Value> {
    let line = |write: &Write| serde_json::from_slice(&write.bytes).expect("JSON");
    step.writes.iter().map(line).collect()
}

/// The successful response to the one command `step` wrote.
pub(super) fn response(step: &Step, data: Value) -> Value {
    let [line] = &sent(step)[..] else {
        panic!("{:?}", sent(step));
    };
    json!({"type": "response", "id": line["id"], "command": line["type"], "success": true,
        "data": data})
}

/// An instruction that Pi starts a turn for.
pub(super) fn begun(drive: &mut Drive, id: &str, text: &str) -> Step {
    let step = instruct(drive, id, text);
    let started = response(&step, json!({"disposition": "started"}));
    fed(drive, started)
}

/// One event, without the eight kinds the opening is tested by. A key is written as the letter
/// of the item: the numbers in it move when a later task adds a notice.
fn told(event: &Event, keys: &mut HashMap<String, char>) -> Option<String> {
    let mut item = |key: &str| {
        let next = char::from(b'a' + keys.len() as u8);
        *keys.entry(key.to_owned()).or_insert(next)
    };
    Some(match event {
        Event::TurnStarted { by, quiet, .. } => {
            let quiet = if *quiet { " quiet" } else { "" };
            format!("turn {by:?}{quiet}")
        }
        Event::TurnEnded {
            end: TurnEnd::Failed { reason, message },
            ..
        } => format!("end Failed {reason:?} {message}"),
        Event::TurnEnded { end, .. } => format!("end {end:?}"),
        Event::Waiting { instruction } => format!("waiting {instruction}"),
        Event::Accepted { instruction } => format!("accepted {instruction}"),
        Event::Refused {
            instruction,
            message,
        } => format!("refused {instruction} {message}"),
        Event::Returned { instruction } => format!("returned {instruction}"),
        Event::Finished { instruction } => format!("finished {instruction}"),
        Event::CompactFailed { message } => format!("compact failed {message}"),
        Event::Item(update) => {
            let how = if update.open { "open" } else { "closed" };
            let alone = if update.turn.is_none() {
                " (no turn)"
            } else {
                ""
            };
            let body = shown(&update.body);
            format!("{} {how}{alone} {body}", item(&update.key))
        }
        Event::Append { key, text } => format!("{} += {text:?}", item(key)),
        Event::Closed { key, status } => format!("{} ends {status:?}", item(key)),
        Event::RequestClosed { request } => format!("{} answered", item(request)),
        _ => return None,
    })
}

fn shown(body: &ChatItemBody) -> String {
    match body {
        ChatItemBody::User { text, .. } => format!("user {text:?}"),
        ChatItemBody::Answer { text, .. } => format!("answer {text:?}"),
        ChatItemBody::Thinking { text } => format!("thinking {text:?}"),
        ChatItemBody::Command {
            command,
            output,
            exit_code,
            status,
            ..
        } => format!(
            "command {command:?} {:?} {exit_code:?} {status:?}",
            output.text
        ),
        ChatItemBody::Files { files, status, .. } => {
            let files: Vec<String> = files
                .iter()
                .map(|file| format!("{} {:?} {:?}", file.path, file.change, file.diff))
                .collect();
            format!("files {} {status:?}", files.join(", "))
        }
        ChatItemBody::Tool {
            name,
            input,
            output,
            status,
            ..
        } => format!("tool {name} {input} {:?} {status:?}", output.text),
        ChatItemBody::Compaction { status } => format!("compaction {status:?}"),
        ChatItemBody::Notice { level, code, text } => format!("notice {level:?} {code:?} {text}"),
        ChatItemBody::Request(request) => card(request),
        other => format!("{other:?}"),
    }
}

fn card(request: &ChatRequest) -> String {
    let ChatAsk::Question { text, fields, .. } = &request.ask else {
        return format!("{request:?}");
    };
    let mut card = format!("question {text:?}");
    for field in fields {
        card += &format!(" {}", field.label);
        if !field.options.is_empty() {
            let options: Vec<&str> = field.options.iter().map(|o| o.label.as_str()).collect();
            card += &format!("[{}]", options.join(", "));
        }
        for preset in &field.preset {
            card += &format!("={preset}");
        }
    }
    format!("{card} {:?}", request.answers)
}

/// Whether `text` is `pattern`, in which "…" stands for anything.
fn like(text: &str, pattern: &str) -> bool {
    let parts: Vec<&str> = pattern.split('…').collect();
    let [first, middle @ .., last] = &parts[..] else {
        return text == pattern;
    };
    let Some(mut rest) = text.strip_prefix(first) else {
        return false;
    };
    for part in middle {
        let Some((_, after)) = rest.split_once(part) else {
            return false;
        };
        rest = after;
    }
    rest.ends_with(last)
}

/// Each listed line says exactly these events. With `only`, no other line says any.
pub(super) fn reads(name: &str, only: bool, table: &[(usize, &[&str])]) -> Replay {
    // This trace asks Pi to write its transcript inside the checkout. For
    // its tool items, replay it only with explicit folder consent.
    let mut play = Play::default();
    if name == "trust_default" {
        let mut open = crate::adapter::rpc::replay::default_open(Family::Pi, name, 1);
        open.trust = FolderSettings::Use;
        play.open = Some(open);
    }
    let replay = replay(Family::Pi, name, &play);
    let mut keys = HashMap::new();
    let mut listed = Vec::new();
    for (line, expected) in table {
        let events = replay.at(*line).iter();
        let got: Vec<String> = events.filter_map(|event| told(event, &mut keys)).collect();
        let same = got.len() == expected.len()
            && got.iter().zip(*expected).all(|(got, want)| like(got, want));
        assert!(same, "{name}:{line}\n got {got:#?}\nwant {expected:#?}");
        listed.push(*line);
    }
    if only {
        for (line, events) in &replay.events {
            let mut keys = HashMap::new();
            let more = events.iter().any(|event| told(event, &mut keys).is_some());
            assert!(listed.contains(line) || !more, "{name}:{line} {events:?}");
        }
    }
    replay
}

#[test]
fn a_retry_and_a_follow_up_do_not_end_the_turn() {
    let replay = replay(Family::Pi, "retry_followup", &Play::default());
    for line in [15, 48] {
        assert_eq!(recorded("retry_followup", line)["type"], "agent_end");
    }
    let ends: Vec<(usize, &Event)> = replay
        .events
        .iter()
        .flat_map(|(line, events)| events.iter().map(move |event| (*line, event)))
        .filter(|(_, event)| matches!(event, Event::TurnEnded { .. }))
        .collect();
    let [(49, Event::TurnEnded { end, .. })] = &ends[..] else {
        panic!("{ends:?}");
    };
    assert_eq!(*end, TurnEnd::Completed);
}

#[test]
fn each_run_reads_as_recorded() {
    let file = "/fixture/1/a/b/work/a.txt";
    let echo = "echo one; sleep 1; echo two";
    let written = format!("files {file} Write \"@@ -0,0 +1,2 @@\\n+alpha\\n+beta\\n\"");
    let edited = format!("files {file} Edit \"@@ -1,2 +1,2 @@\\n alpha\\n-beta\\n+gamma\\n\" Done");
    reads(
        "turn",
        true,
        &[
            (5, &["turn User"]),
            (10, &["accepted i4"]),
            (14, &["a open thinking \"plan it\""]),
            (16, &["b open answer \"Running.\""]),
            (20, &["a closed thinking \"plan it\""]),
            (21, &["b closed answer \"Running.\""]),
            (
                24,
                &[&format!("c open command \"{echo}\" \"\" None Running")],
            ),
            (26, &["c += \"one\\n\""]),
            (27, &["c += \"two\\n\""]),
            (
                28,
                &[&format!(
                    "c closed command \"{echo}\" \"one\\ntwo\\n\" Some(0) Done"
                )],
            ),
            (39, &[&format!("d open {written} Running")]),
            (40, &[&format!("d closed {written} Done")]),
            (51, &[&format!("e open files {file} Edit \"\" Running")]),
            (52, &[&format!("e closed {edited}")]),
            (59, &["f open answer \"All done.\""]),
            (60, &["f closed answer \"All done.\""]),
            (64, &["end Completed"]),
        ],
    );

    let error = "500: {\"message\":\"scripted 500\",\"type\":\"mock_error\"}";
    let retrying = format!("a open notice Info Retrying {error}");
    reads(
        "retry_followup",
        false,
        &[
            (16, &[&retrying]),
            (25, &["b open answer \"first answer \""]),
            (34, &["b closed answer \"first answer …\""]),
            (36, &["a ends Done"]),
            (40, &["c closed user \"second …\""]),
            (44, &["d open answer \"follow-up answer\""]),
            (45, &["d closed answer \"follow-up answer\""]),
            (49, &["end Completed"]),
        ],
    );

    let failed = format!("end Failed Server {error}");
    reads(
        "err_500",
        false,
        &[
            (16, &[&retrying]),
            (24, &[&retrying]),
            (32, &[&retrying]),
            (40, &["a ends Done"]),
            (41, &[&failed]),
        ],
    );

    let cut = "b open notice Info Retrying Stream ended without finish_reason";
    reads(
        "err_cut",
        false,
        &[
            (14, &["a open answer \"partial words\""]),
            (15, &["a closed answer \"partial words\""]),
            (19, &[cut]),
            (25, &["c open answer \"recovered\""]),
            (26, &["c closed answer \"recovered\""]),
            (28, &["b ends Done"]),
            (31, &["end Completed"]),
        ],
    );

    reads(
        "err_mid_500",
        false,
        &[
            (18, &["a open command \"echo step1\" \"\" None Running"]),
            (20, &["a += \"step1\\n\""]),
            (
                21,
                &["a closed command \"echo step1\" \"step1\\n\" Some(0) Done"],
            ),
            (30, &[&retrying.replacen('a', "b", 1)]),
            (38, &[&retrying.replacen('a', "b", 1)]),
            (46, &[&retrying.replacen('a', "b", 1)]),
            (54, &["b ends Done"]),
            (55, &[&failed]),
        ],
    );

    let refused = "end Failed Other 400: {…}";
    let replay = reads("err_400", false, &[(16, &[refused])]);
    let retried = |item: &ChatItemBody| matches!(item, ChatItemBody::Notice { .. });
    assert!(!replay.items().any(retried));

    let n = "/fixture/1/a/b/work/n.txt";
    let first = "sleep 1; echo first";
    reads(
        "parallel",
        false,
        &[
            (
                30,
                &[&format!("a open command \"{first}\" \"\" None Running")],
            ),
            (31, &["b open command \"echo second\" \"\" None Running"]),
            (32, &[&format!("c open files {n} Write \"…+x\\n\" Running")]),
            (33, &["d open tool read {\"path\":\"n.txt\"} \"\" Running"]),
            (
                36,
                &["d closed tool read {\"path\":\"n.txt\"} \"ENOENT: …\" Failed"],
            ),
            (37, &["b += \"second\\n\""]),
            (
                38,
                &["b closed command \"echo second\" \"second\\n\" Some(0) Done"],
            ),
            (39, &[&format!("c closed files {n} Write …Done")]),
            (40, &["a += \"first\\n\""]),
            (
                41,
                &[&format!(
                    "a closed command \"{first}\" \"first\\n\" Some(0) Done"
                )],
            ),
            (59, &["end Completed"]),
        ],
    );

    reads(
        "big_output",
        false,
        &[
            (73, &["a open command \"exit 3\" \"\" None Running"]),
            (75, &["a closed command \"exit 3\" \"\" Some(3) Failed"]),
            (86, &["b open command \"sleep 5\" \"\" None Running"]),
            (
                88,
                &["b closed command \"sleep 5\" \"Command timed out after 1 seconds\" None Failed"],
            ),
            (99, &["c open tool read …Running"]),
            (100, &["c closed tool read …Failed"]),
        ],
    );

    reads(
        "handled",
        false,
        &[
            (6, &["accepted i4", "finished i4"]),
            (8, &["accepted i7", "finished i7"]),
            (
                10,
                &["a closed (no turn) notice Warning Tool boom in command"],
            ),
            (11, &["accepted i9", "finished i9"]),
            (13, &["turn User"]),
            (18, &["accepted i12"]),
            (27, &["end Completed"]),
        ],
    );

    reads(
        "ext_run",
        false,
        &[
            (5, &["accepted i4", "finished i4"]),
            (6, &["turn Tool"]),
            (10, &["a closed user \"from the extension …\""]),
            (27, &["end Completed"]),
            (30, &["turn Tool"]),
            (32, &["b closed notice Info Tool custom text"]),
            (52, &["turn Tool"]),
            (61, &["returned i60"]),
        ],
    );

    let answer = "\"Answer to the extension. ";
    reads(
        "start_run",
        false,
        &[
            (9, &["turn Tool"]),
            (12, &[&format!("a open answer {answer}\"")]),
            (21, &[&format!("a closed answer {answer}…\"")]),
            (25, &["end Completed"]),
        ],
    );
    reads(
        "start_note",
        false,
        &[(
            3,
            &["a closed (no turn) notice Info Tool added at the start"],
        )],
    );

    reads(
        "compact_auto_keep",
        false,
        &[
            (67, &["a open compaction Running"]),
            (68, &["a closed compaction Done"]),
            (79, &["end Completed"]),
        ],
    );

    let x = "/fixture/1/a/b/work/x.zz";
    reads(
        "trust_default",
        false,
        &[
            (27, &["a open command …Running"]),
            (28, &[&format!("b open files {x} Write …Running")]),
            (30, &[&format!("b closed files {x} Write …Done")]),
            (32, &["a closed command …Done"]),
        ],
    );
}

#[test]
fn a_second_end_says_nothing() {
    let mut drive = chat();
    begun(&mut drive, "i1", "go");
    let settled = recorded("turn", 64);
    assert!(!fed(&mut drive, settled.clone()).events.is_empty());
    assert_eq!(fed(&mut drive, settled), Step::default());
    drive.end();
}

#[test]
fn an_instruction_is_accepted_even_if_its_line_was_lost() {
    let accepted = |step: &Step| {
        let accepted = |event: &&Event| matches!(event, Event::Accepted { .. });
        step.events.iter().filter(accepted).count()
    };
    let mut drive = chat();
    begun(&mut drive, "i1", "work");
    for line in [6, 7, 8, 9, 11] {
        assert_eq!(accepted(&fed(&mut drive, recorded("turn", line))), 0);
    }
    assert_eq!(accepted(&fed(&mut drive, recorded("turn", 12))), 1);
    for line in 13..=64 {
        assert_eq!(accepted(&fed(&mut drive, recorded("turn", line))), 0);
    }
    drive.end();

    let settled = |aborted: bool| json!({"type": "agent_settled", "aborted": aborted});
    let mut drive = chat();
    begun(&mut drive, "i1", "nothing is said");
    let step = fed(&mut drive, settled(false));
    let [
        Event::Accepted { instruction },
        Event::TurnEnded {
            end: TurnEnd::Completed,
            ..
        },
    ] = &step.events[..]
    else {
        panic!("{:?}", step.events);
    };
    assert_eq!(instruction, "i1");

    begun(&mut drive, "i2", "stopped before it was there");
    let step = fed(&mut drive, settled(true));
    let [
        Event::TurnEnded {
            end: TurnEnd::Interrupted,
            ..
        },
    ] = &step.events[..]
    else {
        panic!("{:?}", step.events);
    };
}

#[test]
fn a_turn_whose_end_never_came_is_closed() {
    let mut drive = chat();
    begun(&mut drive, "i1", "work");
    for line in 6..=63 {
        fed(&mut drive, recorded("turn", line));
    }
    let step = begun(&mut drive, "i2", "next");
    let [
        Event::TurnEnded {
            turn: earlier,
            end: TurnEnd::Interrupted,
        },
        Event::TurnStarted { turn: next, .. },
    ] = &step.events[..]
    else {
        panic!("{:?}", step.events);
    };
    assert_ne!(earlier, next);
}

/// The tokens of a conversation are counted from these answers, which the opening relies on.
#[test]
fn the_totals_are_asked_when_a_run_settles() {
    let mut drive = chat();
    begun(&mut drive, "i1", "go");
    let step = fed(
        &mut drive,
        json!({"type": "agent_settled", "aborted": false}),
    );
    let lines = sent(&step);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0]["type"], "get_session_stats");
}
