//! Finding out what became of a turn after lines were lost.

mod unread;

use super::open_tests::{Drive, FRESH, open, state, written};
use super::turn_tests::read::{chat, command, fed, instruct, response, told};
use crate::adapter::rpc::replay::{Play, replay, runs};
use crate::adapter::*;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::ops::RangeInclusive;

/// A recorded run given to an open conversation line by line, so that lines can be left out.
struct Recorded {
    drive: Drive,
    lines: Vec<Value>,
    /// The id we wrote for a recorded id.
    ids: HashMap<String, Value>,
    turn: String,
    /// The letters of the items.
    keys: HashMap<String, char>,
}

/// The events of one line, as short lines.
type Said = HashMap<usize, Vec<String>>;

impl Recorded {
    fn new(name: &str) -> Self {
        let file = format!(
            "{}/fixtures/omp/19.8.0/{name}.jsonl",
            env!("CARGO_MANIFEST_DIR")
        );
        let trace = std::fs::read_to_string(file).expect("a fixture");
        Self {
            drive: chat(),
            lines: trace
                .lines()
                .map(|line| serde_json::from_str(line).expect("a trace line"))
                .collect(),
            ids: HashMap::new(),
            turn: String::new(),
            keys: HashMap::new(),
        }
    }

    fn keep(&mut self, step: &Step) -> Vec<String> {
        let mut said = Vec::new();
        for event in &step.events {
            if let Event::TurnStarted { turn, .. } = event {
                self.turn = turn.clone();
            }
            said.extend(told(event, &mut self.keys));
        }
        said
    }

    /// Gives these lines and collects what each said.
    fn play(&mut self, lines: RangeInclusive<usize>) -> Said {
        let mut said = Said::new();
        for at in lines {
            let line = self.lines[at - 1].clone();
            let msg = &line["msg"];
            let ours = |ids: &HashMap<String, Value>| {
                msg["id"].as_str().and_then(|id| ids.get(id)).cloned()
            };
            let step = match line["dir"].as_str() {
                Some("out") => self.ask(at, msg),
                // Only the responses of the user's actions: the others name what we did not ask.
                Some("in") if msg["type"] == "response" || msg["type"] == "prompt_result" => {
                    let Some(id) = ours(&self.ids) else {
                        continue;
                    };
                    let mut msg = msg.clone();
                    msg["id"] = id;
                    fed(&mut self.drive, msg)
                }
                Some("in") => fed(&mut self.drive, msg.clone()),
                _ => continue,
            };
            let events = self.keep(&step);
            said.insert(at, events);
        }
        said
    }

    /// The user's action behind a recorded command.
    fn ask(&mut self, at: usize, msg: &Value) -> Step {
        let text = msg["message"].as_str().unwrap_or_default();
        let content = ChatContent::Text {
            text: text.into(),
            images: vec![],
        };
        let turn = self.turn.clone();
        let step = match (msg["type"].as_str(), msg["streamingBehavior"].as_str()) {
            (Some("prompt"), None) => instruct(&mut self.drive, &format!("i{at}"), text),
            (Some("prompt"), Some("steer")) | (Some("steer"), None) => {
                let id = format!("s{at}");
                command(&mut self.drive, Command::Steer { id, turn, content })
            }
            (Some("compact"), _) => command(&mut self.drive, Command::Compact),
            (Some("abort_and_restore_queue"), _) => {
                command(&mut self.drive, Command::Interrupt { turn })
            }
            _ => return Step::default(),
        };
        if let Some(ours) = written(&step).first() {
            let id = msg["id"].as_str().unwrap_or_default().to_owned();
            self.ids.insert(id, ours["id"].clone());
        }
        step
    }

    fn lose(&mut self) -> Step {
        let step = self.drive.step(Input::Lost);
        assert_eq!(types(&step), ["get_state"]);
        step
    }

    /// The successful response to the one command `question` wrote.
    fn answer(&mut self, question: &Step, data: Value) -> (Step, Vec<String>) {
        let mut line = response(question);
        line["data"] = data;
        let step = fed(&mut self.drive, line);
        let said = self.keep(&step);
        (step, said)
    }

    /// Loses lines of an idle tool and answers the two questions that follow.
    fn found(&mut self, last: &str) -> (Step, Vec<String>) {
        let lost = self.lose();
        let (asked, said) = self.answer(&lost, rests());
        assert!(said.is_empty(), "{said:?}");
        assert_eq!(types(&asked), ["get_last_assistant_text"]);
        self.answer(&asked, json!({"text": last}))
    }
}

fn now(streaming: bool, settled: bool) -> Value {
    let mut data = state(FRESH);
    data["isStreaming"] = streaming.into();
    data["isSettled"] = settled.into();
    data
}

fn rests() -> Value {
    now(false, true)
}

fn types(step: &Step) -> Vec<String> {
    written(step)
        .iter()
        .map(|line| line["type"].as_str().expect("a type").to_owned())
        .collect()
}

fn assert_said(said: &[String], expected: &[&str]) {
    let same = said.len() == expected.len()
        && said
            .iter()
            .zip(expected)
            .all(|(got, want)| super::approval_tests::like(got, want));
    assert!(same, "\n got {said:#?}\nwant {expected:#?}");
}

const UNSURE: &str = "… notice Warning Tool 보낸 지시가 …";

#[test]
fn a_turn_whose_end_was_lost_is_found_out() {
    // Only the end was lost: the same answer is not shown twice.
    for last in [68, 64] {
        let mut run = Recorded::new("turn");
        run.play(3..=last);
        let (step, said) = run.found("All done.");
        assert_said(&said, &["end Quiet"]);
        assert_eq!(types(&step), ["get_session_stats"]);
    }

    // Nothing of the last answer was shown.
    let mut run = Recorded::new("turn");
    run.play(3..=60);
    let (_, said) = run.found("All done.");
    assert_said(&said, &["… closed answer \"All done.\"", "end Quiet"]);

    // omp has not said that it is settled, and `session_settled` asks again.
    let mut run = Recorded::new("turn");
    run.play(3..=64);
    let lost = run.lose();
    let (step, _) = run.answer(&lost, now(false, false));
    assert_eq!(step, Step::default());
    let step = fed(&mut run.drive, run.lines[69]["msg"].clone());
    assert_eq!(types(&step), ["get_state"]);

    // The start was lost and omp still runs.
    for first in [6, 7] {
        let mut run = Recorded::new("turn");
        run.play(3..=first);
        let lost = run.lose();
        let (_, said) = run.answer(&lost, now(true, false));
        // Only its own lines say that this run is the instruction's.
        assert_said(&said, &["turn User", "waiting i3"]);
        let said = run.play(14..=69);
        assert_said(&said[&14], &["a open thinking \"plan it\""]);
        assert_said(&said[&69], &["accepted i3", "end Completed"]);
    }

    // The answer of the state comes after lines of the run, which speak first. The response of
    // the instruction could still turn it down then, so it waits until the turn ends.
    let mut run = Recorded::new("turn");
    run.play(3..=6);
    let lost = run.lose();
    let said = run.play(14..=19);
    let thinking = "a open thinking \"plan it\"";
    assert_said(&said[&14], &["turn User", "waiting i3", thinking]);
    let (step, _) = run.answer(&lost, now(true, false));
    assert_eq!(step, Step::default());
    let said = run.play(20..=69);
    assert_said(&said[&69], &["accepted i3", "end Completed"]);

    // Steers in a turn, and a command that went on in the background.
    let mut run = Recorded::new("queue");
    run.play(3..=56);
    let (_, said) = run.found("First request done.");
    assert_said(
        &said,
        &[
            UNSURE,
            "accepted s21",
            "accepted s28",
            "… closed answer \"First request done.\"",
            "end Completed",
        ],
    );

    // Only that work is pending: the turn is over.
    let mut run = Recorded::new("bg_long");
    run.play(3..=31);
    let lost = run.lose();
    let mut pending = now(false, false);
    pending["hasPendingAsyncWork"] = true.into();
    let (asked, _) = run.answer(&lost, pending);
    let (_, said) = run.answer(&asked, json!({"text": "The job is still running."}));
    assert_eq!(
        said.last().map(String::as_str),
        Some("end Completed"),
        "{said:?}"
    );
    let said = run.play(38..=41);
    assert_said(&said[&38], &["… += …"]);
    assert_said(&said[&40], &["… closed command …Done", "work []"]);
    assert_said(&said[&41], &["turn Tool"]);

    // A compaction.
    let mut run = Recorded::new("compact_manual");
    run.play(8..=55);
    let lost = run.lose();
    let (step, said) = run.answer(&lost, rests());
    assert_said(&said, &["… ends Stopped", "end Quiet"]);
    assert_eq!(types(&step), ["get_session_stats"]);
    let said = run.play(62..=66);
    assert_said(&said[&64], &["turn User"]);
    assert_said(&said[&66], &["accepted i62"]);

    // All of a turn was lost: the next instruction does not get its turn.
    let mut run = Recorded::new("compact_manual");
    run.play(8..=9);
    let lost = run.lose();
    let (_, said) = run.answer(&lost, rests());
    assert_said(&said, &[UNSURE, "accepted i8", "finished i8"]);
    let said = run.play(23..=27);
    assert_said(&said[&25], &["turn User"]);
    assert_said(&said[&27], &["accepted i23"]);

    // The response was lost with the start, and omp rests between.
    let mut run = Recorded::new("handled");
    run.play(16..=16);
    let lost = run.lose();
    let (step, _) = run.answer(&lost, rests());
    assert_eq!(step, Step::default());
    let said = run.play(25..=30);
    let answer = "… closed answer \"model saw it\"";
    assert_said(&said[&25], &["turn User", "waiting i16", answer]);
    assert_said(&said[&30], &["accepted i16", "end Completed"]);

    // Stopped.
    let mut run = Recorded::new("stop_command");
    run.play(4..=23);
    let (_, said) = run.found("");
    assert_said(&said, &["a ends Stopped", "end Interrupted"]);

    let mut run = Recorded::new("stop_own");
    run.play(4..=76);
    let (_, said) = run.found("Slow answer.");
    assert_said(
        &said,
        &[
            UNSURE,
            "accepted s67",
            "… closed answer \"Slow answer.\"",
            "end Interrupted",
        ],
    );
}

/// The start of omp's own run was lost, and omp turns down the instruction that ran into it.
#[test]
fn an_instruction_omp_turns_down_after_a_loss_is_returned() {
    let mut run = Recorded::new("ext_run");
    run.play(67..=67);
    let lost = run.lose();
    let said = run.play(66..=66);
    assert_said(
        &said[&66],
        &["turn User", "waiting i67", "a open answer \"chunk0 \""],
    );
    let said = run.play(68..=70);
    assert_said(&said[&68], &["returned i67"]);
    assert_said(&said[&69], &[]);
    assert_said(&said[&70], &[]);
    // The turn is omp's own and ends with its run.
    let (step, _) = run.answer(&lost, now(true, false));
    assert_eq!(step, Step::default());
    let said = run.play(71..=81);
    assert_eq!(said[&81].last().map(String::as_str), Some("end Completed"));
}

#[test]
fn a_late_settled_ends_nothing() {
    let mut run = Recorded::new("compact_manual");
    // Line 55 is `session_settled` in the middle of a compaction.
    let said = run.play(8..=55);
    assert_said(&said[&55], &[]);
    let replay = replay(Family::Omp, "compact_manual", &Play::default());
    assert_eq!(replay.asked_after, [0usize; 0]);

    let mut run = Recorded::new("turn");
    run.play(3..=17);
    let step = fed(&mut run.drive, json!({"type": "session_settled"}));
    assert_eq!(step.events, []);
    assert_eq!(types(&step), ["get_state"]);
    let (step, _) = run.answer(&step, now(true, false));
    assert_eq!(step, Step::default());
}

#[test]
fn lost_twice_ends_once() {
    let mut run = Recorded::new("turn");
    run.play(3..=64);
    let first = run.lose();
    let second = run.lose();
    let (asked, _) = run.answer(&first, rests());
    let (step, said) = run.answer(&second, rests());
    assert!(step.writes.is_empty() && said.is_empty(), "{step:?}");
    let (_, said) = run.answer(&asked, json!({"text": "All done."}));
    assert_said(&said, &["end Quiet"]);
}

#[test]
fn a_dialog_left_open_is_closed_before_a_quiet_end() {
    let mut run = Recorded::new("turn");
    run.play(3..=10);
    let line = json!({"type": "extension_ui_request", "id": "u1", "method": "confirm",
        "title": "Sure?"});
    fed(&mut run.drive, line);
    let (step, said) = run.found("");
    let request = "g1-u1".into();
    assert_eq!(step.events[0], Event::RequestClosed { request });
    assert_eq!(said.last().map(String::as_str), Some("end Quiet"));
}

#[test]
fn a_run_whose_start_was_lost_is_the_tools_without_an_instruction() {
    let mut drive = chat();
    let lost = drive.step(Input::Lost);
    let mut line = response(&lost);
    line["data"] = now(true, false);
    let step = fed(&mut drive, line);
    let by = TurnBy::Tool;
    assert!(
        matches!(step.events.last(), Some(Event::TurnStarted { by: b, .. }) if *b == by),
        "{step:?}"
    );
}

/// Lines that were not lost are never asked after.
#[test]
fn no_recorded_run_asks_how_it_went() {
    for (name, from) in runs(Family::Omp) {
        let play = Play {
            from,
            ..Play::default()
        };
        let replay = replay(Family::Omp, &name, &play);
        assert_eq!(replay.headless, [0usize; 0], "{name}@{from}");
        assert_eq!(replay.asked_after, [0usize; 0], "{name}@{from}");
    }
}

#[test]
fn losing_lines_while_opening_asks_nothing() {
    let mut drive = Drive::new(open());
    let too_long = |stream| Input::TooLong { stream };
    for input in [Input::Lost, too_long(Stream::Out), too_long(Stream::Err)] {
        assert_eq!(drive.step(input), Step::default());
    }
    let mut drive = chat();
    assert_eq!(drive.step(too_long(Stream::Err)), Step::default());
}

#[test]
fn a_line_that_cannot_be_read_is_a_lost_one() {
    let out = |line: &'static str| Input::Line {
        stream: Stream::Out,
        bytes: line.as_bytes(),
    };
    for line in [
        "Aborted.",
        "null",
        "[]",
        "{}",
        r#"{"type":7}"#,
        r#"{"type":"agent_st"#,
    ] {
        let step = chat().step(out(line));
        assert_eq!(step.events, [], "{line}");
        let [asked] = &written(&step)[..] else {
            panic!("{line}: {step:?}");
        };
        assert_eq!(asked["type"], "get_state", "{line}");
    }
    for blank in ["", " ", "\t\r"] {
        assert_eq!(chat().step(out(blank)), Step::default(), "{blank:?}");
    }
}

#[test]
fn what_a_wrapper_says_first_puts_no_instruction_in_doubt() {
    let first = |lines: &[&str]| {
        let mut drive = Drive::new(open());
        for line in lines {
            assert_eq!(drive.line(Stream::Out, line), Step::default());
        }
        fed(
            &mut drive,
            json!({"type": "ready", "supportedProtocolVersions": [1, 2]}),
        );
        drive.told(state(FRESH));
        let asked = instruct(&mut drive, "i1", "go");
        let mut events = fed(&mut drive, response(&asked)).events;
        events.extend(fed(&mut drive, json!({"type": "agent_start"})).events);
        let message = json!({"role": "user", "content": "go"});
        let line = json!({"type": "message_start", "message": message});
        events.extend(fed(&mut drive, line).events);
        events
    };
    assert_eq!(first(&["Now using node v24.18.0"]), first(&[]));
}
