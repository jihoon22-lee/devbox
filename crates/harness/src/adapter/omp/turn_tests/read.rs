//! A recorded run of omp as short lines, and a conversation that is fed by hand.

use crate::adapter::omp::open_tests::{Drive, FRESH, open, state, written};
use crate::adapter::rpc::replay::{Play, Replay, replay};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};
use std::collections::HashMap;

/// The line `line` of a recorded run of omp, as the tool wrote it.
pub(in crate::adapter::omp) fn recorded(name: &str, line: usize) -> Value {
    let file = format!(
        "{}/fixtures/omp/19.8.0/{name}.jsonl",
        env!("CARGO_MANIFEST_DIR")
    );
    let trace = std::fs::read_to_string(file).expect("a fixture");
    let line = trace.lines().nth(line - 1).expect("the line");
    let mut line: Value = serde_json::from_str(line).expect("a trace line");
    line["msg"].take()
}

/// An adapter with an open conversation in the folder `/w`.
pub(in crate::adapter::omp) fn chat() -> Drive {
    let mut drive = Drive::ready(open());
    drive.told(state(FRESH));
    drive
}

pub(in crate::adapter::omp) fn fed(drive: &mut Drive, line: Value) -> Step {
    drive.line(Stream::Out, line)
}

pub(in crate::adapter::omp) fn command(drive: &mut Drive, command: Command) -> Step {
    drive.step(Input::Do(command))
}

pub(in crate::adapter::omp) fn instruct_with(
    drive: &mut Drive,
    id: &str,
    content: ChatContent,
) -> Step {
    command(
        drive,
        Command::Instruct {
            id: id.into(),
            content,
            settings: ChosenSettings::default(),
            images: vec![],
        },
    )
}

pub(in crate::adapter::omp) fn instruct(drive: &mut Drive, id: &str, text: &str) -> Step {
    instruct_with(
        drive,
        id,
        ChatContent::Text {
            text: text.into(),
            images: vec![],
        },
    )
}

/// The response to the one command `step` wrote.
pub(in crate::adapter::omp) fn response(step: &Step) -> Value {
    let [line] = &written(step)[..] else {
        panic!("{:?}", written(step));
    };
    json!({"type": "response", "id": line["id"], "command": line["type"], "success": true})
}

/// One event, without the kinds the opening is tested by. A key is written as the letter of the
/// item: the numbers in it move when a later task adds a notice.
pub(in crate::adapter::omp) fn told(
    event: &Event,
    keys: &mut HashMap<String, char>,
) -> Option<String> {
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
        Event::Work(Some(work)) => {
            let work: Vec<String> = work
                .iter()
                .map(|w| format!("{} {:?} {}", w.id, w.command, w.process))
                .collect();
            format!("work [{}]", work.join(", "))
        }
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
        other => format!("{other:?}"),
    }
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
pub(in crate::adapter::omp) fn reads(name: &str, only: bool, table: &[(usize, &[&str])]) -> Replay {
    let replay = replay(Family::Omp, name, &Play::default());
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
