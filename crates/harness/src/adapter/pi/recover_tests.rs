//! Finding out what became of a turn after lines were lost.

mod unread;

use super::open_tests::{Drive, FRESH, open, state};
use super::turn_tests::{begun, chat, command, fed, instruct, response, sent};
use crate::adapter::rpc::replay::{Play, replay, runs};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::ops::RangeInclusive;

/// A recorded run given to an open conversation line by line, so that lines can be left out.
struct Recorded {
    drive: Drive,
    lines: Vec<Value>,
    /// The id we wrote for a recorded id.
    ids: HashMap<String, Value>,
    /// Our commands, not yet paired with a recorded one.
    unpaired: Vec<Value>,
    turn: String,
}

impl Recorded {
    fn new(name: &str) -> Self {
        let file = format!(
            "{}/fixtures/pi/1.10.0/{name}.jsonl",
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
            unpaired: Vec::new(),
            turn: String::new(),
        }
    }

    fn keep(&mut self, step: &Step) {
        self.unpaired.extend(sent(step));
        for event in &step.events {
            if let Event::TurnStarted { turn, .. } = event {
                self.turn = turn.clone();
            }
        }
    }

    /// Gives these lines and collects the events of each.
    fn play(&mut self, lines: RangeInclusive<usize>) -> HashMap<usize, Vec<Event>> {
        let mut events = HashMap::new();
        for at in lines {
            let line = self.lines[at - 1].clone();
            let msg = &line["msg"];
            let step = match line["dir"].as_str() {
                Some("out") => self.ask(at, msg),
                Some("in") if msg["type"] == "response" => {
                    let ours = msg["id"].as_str().and_then(|id| self.ids.get(id));
                    // The totals name the recorded conversation.
                    let ours = ours.filter(|_| msg["command"] != "get_session_stats");
                    let mut msg = msg.clone();
                    match ours {
                        Some(id) => msg["id"] = id.clone(),
                        None => continue,
                    }
                    fed(&mut self.drive, msg)
                }
                Some("in") => fed(&mut self.drive, msg.clone()),
                _ => continue,
            };
            self.keep(&step);
            events.insert(at, step.events);
        }
        events
    }

    /// The user's action behind a recorded command, and which of our lines stands for it.
    fn ask(&mut self, at: usize, msg: &Value) -> Step {
        let text = msg["message"].as_str().unwrap_or_default();
        let content = ChatContent::Text {
            text: text.into(),
            images: vec![],
        };
        let kind = msg["type"].as_str().unwrap_or_default();
        let behavior = msg["streamingBehavior"].as_str();
        let step = match (kind, behavior) {
            ("prompt", None) => instruct(&mut self.drive, &format!("i{at}"), text),
            ("prompt", Some("steer")) | ("steer", None) => command(
                &mut self.drive,
                Command::Steer {
                    id: format!("s{at}"),
                    turn: self.turn.clone(),
                    content,
                },
            ),
            ("compact", _) => command(&mut self.drive, Command::Compact),
            ("clear_queue", _) => {
                let turn = self.turn.clone();
                command(&mut self.drive, Command::Interrupt { turn })
            }
            ("abort", _) if !self.unpaired.iter().any(|line| line["type"] == "abort") => {
                let turn = self.turn.clone();
                command(&mut self.drive, Command::Interrupt { turn })
            }
            ("abort", _) => Step::default(),
            _ => return Step::default(),
        };
        let mut written = self.unpaired.clone();
        written.extend(sent(&step));
        // A steer is written as a `prompt`.
        let kind = if kind == "steer" { "prompt" } else { kind };
        if let Some(ours) = written.iter().find(|line| line["type"] == kind) {
            let id = msg["id"].as_str().unwrap_or_default().to_owned();
            self.ids.insert(id, ours["id"].clone());
            self.unpaired.retain(|line| line["id"] != ours["id"]);
        }
        let mut step = step;
        // The paired line is not offered again.
        let paired: Vec<Value> = self.ids.values().cloned().collect();
        step.writes.retain(|write| {
            let line: Value = serde_json::from_slice(&write.bytes).expect("JSON");
            !paired.contains(&line["id"])
        });
        step
    }

    fn lose(&mut self) -> Step {
        let step = self.drive.step(Input::Lost);
        self.keep(&step);
        step
    }

    fn answer(&mut self, question: &Step, data: Value) -> Step {
        let line = response(question, data);
        let step = fed(&mut self.drive, line);
        self.keep(&step);
        step
    }
}

fn now(streaming: bool) -> Value {
    let mut data = state(FRESH, "/w/s.jsonl", 1);
    data["isStreaming"] = streaming.into();
    data["isCompacting"] = false.into();
    data
}

fn types(step: &Step) -> Vec<String> {
    let lines = sent(step).into_iter();
    lines
        .map(|line| line["type"].as_str().expect("a type").to_owned())
        .collect()
}

/// Only the command of this type that a step wrote, as a step of its own.
fn only(step: &Step, kind: &str) -> Step {
    let writes = step.writes.iter().zip(types(step));
    Step {
        writes: writes
            .filter(|(_, t)| t == kind)
            .map(|(write, _)| write.clone())
            .collect(),
        ..Step::default()
    }
}

/// Loses lines of an idle tool and answers the two questions that follow. Gives the step of the
/// last answer.
fn found(run: &mut Recorded, last: Value) -> Step {
    let lost = run.lose();
    assert_eq!(types(&lost), ["get_state"]);
    let asked = run.answer(&lost, now(false));
    assert_eq!(asked.events, []);
    assert_eq!(types(&asked), ["get_last_assistant_text"]);
    run.answer(&asked, last)
}

fn ended(step: &Step) -> &TurnEnd {
    match step.events.last() {
        Some(Event::TurnEnded { end, .. }) => end,
        _ => panic!("{:?}", step.events),
    }
}

fn answer(event: &Event) -> (&str, &str, bool) {
    match event {
        Event::Item(ItemUpdate {
            key,
            open,
            body: ChatItemBody::Answer { text, .. },
            ..
        }) => (key, text, *open),
        other => panic!("{other:?}"),
    }
}

fn accepted(id: &str) -> Event {
    Event::Accepted {
        instruction: id.into(),
    }
}

fn finished(id: &str) -> Event {
    Event::Finished {
        instruction: id.into(),
    }
}

#[test]
fn a_turn_whose_end_was_lost_is_found_out() {
    let text = json!({"text": "All done."});
    // Only the end was lost: the same answer is not shown twice.
    let mut run = Recorded::new("turn");
    run.play(4..=60);
    let step = found(&mut run, text.clone());
    assert!(
        matches!(step.events[..], [Event::TurnEnded { .. }]),
        "{step:?}"
    );
    assert_eq!(ended(&step), &TurnEnd::Quiet);
    assert_eq!(types(&step), ["get_session_stats"]);

    // The open answer is closed with the text.
    let mut run = Recorded::new("turn");
    let events = run.play(4..=59);
    let (key, _, open) = answer(&events[&59][0]);
    assert!(open);
    let key = key.to_owned();
    let step = found(&mut run, text.clone());
    assert_eq!(answer(&step.events[0]), (&*key, "All done.", false));
    assert_eq!(step.events.len(), 2, "{step:?}");
    assert_eq!(ended(&step), &TurnEnd::Quiet);

    // Nothing of it was shown.
    let mut run = Recorded::new("turn");
    run.play(4..=58);
    let step = found(&mut run, text);
    let (_, shown, open) = answer(&step.events[0]);
    assert_eq!((shown, open), ("All done.", false));
    assert_eq!(step.events.len(), 2, "{step:?}");
    assert_eq!(ended(&step), &TurnEnd::Quiet);

    // The start was lost and Pi still runs.
    for late in [false, true] {
        let mut run = Recorded::new("turn");
        run.play(4..=4);
        let lost = run.lose();
        let mut events = HashMap::new();
        let started = if late {
            events = run.play(14..=19);
            let step = run.answer(&lost, now(true));
            assert_eq!(step, Step::default());
            events[&14].clone()
        } else {
            run.answer(&lost, now(true)).events
        };
        assert!(
            matches!(
                started.first(),
                Some(Event::TurnStarted {
                    by: TurnBy::User,
                    ..
                })
            ),
            "{started:?}"
        );
        events.extend(run.play(if late { 20..=68 } else { 14..=68 }));
        // No line that names the instruction was heard.
        let instruction = "i4".into();
        assert_eq!(started[1], Event::Waiting { instruction });
        let first = &events[&14];
        assert!(
            matches!(&first[if late { 2 } else { 0 }], Event::Item(update)
                if matches!(update.body, ChatItemBody::Thinking { .. })),
            "{first:?}"
        );
        let end = TurnEnd::Completed;
        let turn = run.turn.clone();
        let over = &events[&64];
        assert!(matches!(over[0], Event::Item(_)), "{over:?}");
        assert_eq!(over[1..], [accepted("i4"), Event::TurnEnded { turn, end }]);
    }

    // One line too long to read: the turn goes on.
    let mut run = Recorded::new("turn");
    run.play(4..=27);
    let lost = run.drive.step(Input::TooLong {
        stream: Stream::Out,
    });
    run.keep(&lost);
    assert_eq!(run.answer(&lost, now(true)), Step::default());
    let events = run.play(29..=30);
    let [Event::Item(update)] = &events[&30][..] else {
        panic!("{events:?}");
    };
    let ChatItemBody::Command {
        output,
        exit_code,
        status,
        ..
    } = &update.body
    else {
        panic!("{update:?}");
    };
    assert_eq!(
        (output.text.as_str(), *exit_code, *status),
        ("one\ntwo\n", None, ItemStatus::Done)
    );

    // A failed answer was seen.
    let mut run = Recorded::new("err_400");
    run.play(4..=15);
    let step = found(&mut run, json!({}));
    assert!(
        matches!(
            ended(&step),
            TurnEnd::Failed {
                reason: FailReason::Other,
                ..
            }
        ),
        "{step:?}"
    );

    // A compaction.
    let mut run = Recorded::new("compact");
    run.play(70..=71);
    let lost = run.lose();
    let step = run.answer(&lost, now(false));
    assert!(
        matches!(
            step.events[..],
            [
                Event::Closed {
                    status: ItemStatus::Stopped,
                    ..
                },
                Event::TurnEnded {
                    end: TurnEnd::Quiet,
                    ..
                }
            ]
        ),
        "{step:?}"
    );
    assert_eq!(types(&step), ["get_session_stats"]);
    let events = run.play(78..=91);
    let turn = run.turn.clone();
    let end = TurnEnd::Completed;
    assert!(events[&91].contains(&Event::TurnEnded { turn, end }));

    // Stopped.
    let mut run = Recorded::new("abort_command");
    run.play(4..=22);
    let step = found(&mut run, json!({}));
    assert!(
        matches!(
            step.events[..],
            [
                Event::Closed {
                    status: ItemStatus::Stopped,
                    ..
                },
                Event::TurnEnded {
                    end: TurnEnd::Interrupted,
                    ..
                }
            ]
        ),
        "{step:?}"
    );
}

#[test]
fn what_was_steered_into_a_lost_turn_is_settled() {
    for given_back in [vec![], vec!["steer command"]] {
        let mut run = Recorded::new("queue");
        run.play(4..=56);
        let step = found(&mut run, json!({"text": "First request done."}));
        let (_, shown, _) = answer(&step.events[0]);
        assert_eq!(shown, "First request done.");
        assert_eq!(step.events.len(), 2, "{step:?}");
        assert_eq!(ended(&step), &TurnEnd::Quiet);
        assert_eq!(types(&step), ["get_session_stats", "clear_queue"]);
        let question = only(&step, "clear_queue");
        let data = json!({"steering": given_back, "followUp": []});
        let mut step = run.answer(&question, data);
        // Nothing names what left the queue in the lost lines.
        assert!(matches!(step.events[0], Event::Item(_)) == given_back.is_empty());
        step.events.retain(|event| !matches!(event, Event::Item(_)));
        let expected = if given_back.is_empty() {
            vec![
                accepted("s20"),
                accepted("s26"),
                finished("s20"),
                finished("s26"),
            ]
        } else {
            let instruction = "s26".into();
            vec![
                Event::Returned { instruction },
                accepted("s20"),
                finished("s20"),
            ]
        };
        assert_eq!(step.events, expected);
    }

    // After a stop no steer is left without an end.
    let mut run = Recorded::new("stop_batch");
    run.play(4..=27);
    let step = found(&mut run, json!({}));
    let [
        Event::Item(notice),
        steered,
        Event::Closed {
            status: ItemStatus::Stopped,
            ..
        },
        Event::TurnEnded {
            end: TurnEnd::Interrupted,
            ..
        },
    ] = &step.events[..]
    else {
        panic!("{step:?}");
    };
    let told = ChatItemBody::Notice {
        level: NoticeLevel::Warning,
        code: NoticeCode::Tool,
        text: "보낸 지시가 전달됐는지 확인하지 못했습니다. 답에 반영되지 않았으면 다시 보내세요."
            .into(),
    };
    assert_eq!(notice.body, told);
    assert_eq!(*steered, accepted("s24"));
}

#[test]
fn a_lost_start_without_an_instruction_is_the_tools() {
    let mut drive = chat();
    let lost = drive.step(Input::Lost);
    let step = fed(&mut drive, response(&lost, now(true)));
    let started =
        |by| move |event: &Event| matches!(event, Event::TurnStarted { by: b, .. } if *b == by);
    assert!(step.events.iter().any(started(TurnBy::Tool)), "{step:?}");
}

#[test]
fn a_change_whose_answer_was_lost_still_ends() {
    let mut drive = chat();
    command(
        &mut drive,
        Command::Set {
            key: SettingKey::Model,
            value: Some("mock/mock-b".into()),
        },
    );
    let lost = drive.step(Input::Lost);
    let mut data = now(false);
    data["model"]["id"] = "mock-b".into();
    let step = fed(&mut drive, response(&lost, data));
    let reported = ReportedSettings {
        model: Some("mock/mock-b".into()),
        effort: Some("medium".into()),
        permission: None,
    };
    assert_eq!(step.events, [Event::Reported(reported)]);
}

#[test]
fn a_dialog_left_open_is_closed_before_a_quiet_end() {
    let mut run = Recorded::new("turn");
    run.play(4..=7);
    let line = json!({"type": "extension_ui_request", "id": "u1", "method": "confirm",
        "title": "Sure?"});
    fed(&mut run.drive, line);
    let step = found(&mut run, json!({}));
    let request = "g1-u1".into();
    assert_eq!(step.events[0], Event::RequestClosed { request });
    assert_eq!(ended(&step), &TurnEnd::Quiet);
}

/// A start that was not lost is never guessed at.
#[test]
fn no_recorded_run_lacks_a_start() {
    for (name, from) in runs(Family::Pi) {
        let play = Play {
            from,
            ..Play::default()
        };
        let replay = replay(Family::Pi, &name, &play);
        assert_eq!(replay.headless, [0usize; 0], "{name}@{from}");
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
        let [asked] = &sent(&step)[..] else {
            panic!("{line}: {step:?}");
        };
        assert_eq!(asked["type"], "get_state", "{line}");
    }
    for blank in ["", " ", "\t\r"] {
        assert_eq!(chat().step(out(blank)), Step::default(), "{blank:?}");
    }
}

#[test]
fn half_a_character_in_a_question_leaves_only_refusing() {
    let line =
        r#"{"type":"extension_ui_request","id":"u1","method":"confirm","title":"Run \ud83d?"}"#;
    let step = chat().step(Input::Line {
        stream: Stream::Out,
        bytes: line.as_bytes(),
    });
    let [
        Event::Item(ItemUpdate {
            body: ChatItemBody::Request(card),
            ..
        }),
    ] = &step.events[..]
    else {
        panic!("{step:?}");
    };
    assert_eq!(
        (card.complete, &card.answers[..]),
        (false, &[ChatChoice::Refuse][..])
    );
    let ChatAsk::Question { text, .. } = &card.ask else {
        panic!("{card:?}");
    };
    assert!(text.starts_with("Run \u{fffd}?\n"), "{text}");
}
