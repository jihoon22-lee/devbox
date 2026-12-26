//! The words every fake tool knows: each is a real process behind its own adapter, and the same
//! instruction makes the same common events with all of them, but for what a tool cannot do.
#![cfg(unix)]

use devbox_harness::adapter::*;
use devbox_harness::model::*;
use serde_json::json;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use words_live::{ALL, BOTH, Live, PATIENCE, Place};

mod words_live;

fn status_of(body: &ChatItemBody) -> Option<ItemStatus> {
    match body {
        ChatItemBody::Command { status, .. }
        | ChatItemBody::Files { status, .. }
        | ChatItemBody::Compaction { status } => Some(*status),
        _ => None,
    }
}

/// What the tools have to agree on: the items in the order they appeared, each as it ended, and
/// how the turn ended. Ids, versions, the tool's own words and what it reports are left out.
fn common(events: &[Event]) -> Vec<String> {
    let mut items: Vec<(String, ChatItemBody)> = Vec::new();
    let mut end = String::new();
    for event in events {
        match event {
            Event::Item(update) => match items.iter_mut().find(|(key, _)| *key == update.key) {
                Some((_, body)) => *body = update.body.clone(),
                None => items.push((update.key.clone(), update.body.clone())),
            },
            Event::Append { key, text } => {
                let found = items.iter_mut().find(|(known, _)| known == key);
                assert!(found.expect("an open item").1.append(text), "{key}");
            }
            Event::Closed { key, status } => {
                if let Some((_, body)) = items.iter_mut().find(|(known, _)| known == key) {
                    body.end(*status);
                }
            }
            Event::TurnEnded { end: said, .. } => {
                end = match said {
                    TurnEnd::Failed { message, .. } => format!("failed: {message}"),
                    other => format!("{other:?}"),
                };
            }
            _ => {}
        }
    }
    let mut out: Vec<String> = items
        .iter()
        .map(|(_, body)| match body {
            ChatItemBody::Answer { text, .. } => format!("answer {text}"),
            ChatItemBody::Command {
                output, exit_code, ..
            } => format!(
                "command {:?} {:?} {}",
                status_of(body),
                exit_code,
                output.text
            ),
            ChatItemBody::Request(card) => {
                let action = match &card.ask {
                    ChatAsk::Permission { action, .. } => format!("{action:?}"),
                    ChatAsk::Question { fields, .. } => {
                        let fields: Vec<_> = fields
                            .iter()
                            .map(|field| {
                                let options: Vec<_> =
                                    field.options.iter().map(|o| o.label.as_str()).collect();
                                (
                                    field.name.as_str(),
                                    field.label.as_str(),
                                    field.kind,
                                    options,
                                    field.other,
                                    field.secret,
                                )
                            })
                            .collect();
                        format!("Question {fields:?}")
                    }
                };
                format!(
                    "request {action} allowOnce={} refuse={}",
                    card.answers.contains(&ChatChoice::AllowOnce),
                    card.answers.contains(&ChatChoice::Refuse)
                )
            }
            _ => format!("{} {:?}", body.kind(), status_of(body)),
        })
        .collect();
    out.push(end);
    out
}

fn choice(choice: ChatChoice) -> ChatAnswer {
    ChatAnswer::Choice { choice }
}

/// Which fields of the question among these events have to be filled in.
fn required(events: &[Event]) -> Vec<bool> {
    events
        .iter()
        .find_map(|event| match event {
            Event::Item(item) => match &item.body {
                ChatItemBody::Request(card) => match &card.ask {
                    ChatAsk::Question { fields, .. } => {
                        Some(fields.iter().map(|field| field.required).collect())
                    }
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        })
        .expect("the question")
}

/// Says each word to one tool and keeps what both have to agree on.
fn transcript(family: Family) -> Vec<(&'static str, Vec<String>)> {
    let place = Place::new(family);
    let say = json!({"head": "머리 ", "tail": ["가 ", "나"], "every": 10});
    std::fs::write(place.folder().join("say.json"), say.to_string()).expect("say");
    let mut live = Live::open(&place, "f-1", None);
    live.opened();
    let question = match family {
        Family::OpenCode => "q0",
        Family::Pi => "value",
        _ => "q1",
    };
    let fields = ChatAnswer::Fields {
        fields: vec![FieldAnswer {
            name: question.into(),
            values: vec!["빨강".into()],
        }],
    };
    let (allow, refuse) = match family {
        // A refusal ends their turn, and is offered as what it does.
        Family::OpenCode | Family::Antigravity => {
            (ChatChoice::AllowOnce, ChatChoice::RefuseAndStop)
        }
        // Pi has no approval: an extension asks whether to go on.
        Family::Pi => (ChatChoice::Accept, ChatChoice::Refuse),
        _ => (ChatChoice::AllowOnce, ChatChoice::Refuse),
    };
    let words = [
        ("run: echo hi", Some(choice(allow))),
        ("run: echo no; exit 3", Some(choice(allow))),
        ("run: touch refused", Some(choice(refuse))),
        ("patch: a.txt", Some(choice(allow))),
        ("patch: a.txt", Some(choice(refuse))),
        ("patch: a.txt", Some(choice(allow))),
        ("ask", Some(fields)),
        ("slow: 0.6", None),
        ("fail: 망가졌습니다", None),
        ("compact", None),
        ("many: 3", None),
        ("say: say.json", None),
        ("hello", None),
    ];
    let mut out = Vec::new();
    for (word, answer) in words {
        live.say(word);
        let mut events = Vec::new();
        if let Some(answer) = answer {
            let (before, request) = live.card();
            if word == "ask" {
                let wanted: &[bool] = match family {
                    Family::Synthetic => &[true, false],
                    // Its protocol cannot say that a field is required.
                    Family::Codex => &[false, false],
                    // Every question has to be answered and has something to pick.
                    Family::Claude => &[true],
                    // The same, but it can go without an answer.
                    Family::OpenCode | Family::Antigravity => &[false],
                    // An extension of Pi asks, and one dialog is one question.
                    Family::Pi => &[true],
                    // omp sends a form off with whatever is filled in.
                    Family::Omp => &[false, false],
                    Family::Registered => unreachable!("it speaks no words"),
                };
                assert_eq!(required(&before), wanted, "{family:?}");
            }
            events.extend(before);
            live.command(Command::Answer { request, answer });
        }
        events.extend(live.turn());
        out.push((word, common(&events)));
    }
    live.command(Command::Compact);
    out.push(("agents.compact", common(&live.turn())));
    assert!(!place.folder().join("refused").exists(), "{family:?}");
    let patched = std::fs::read_to_string(place.folder().join("a.txt")).expect("patched");
    assert_eq!(patched, "patched\npatched\n", "{family:?}");
    out
}

#[test]
fn both_tools_do_the_same_for_a_word() {
    let [synthetic, codex] = BOTH.map(transcript);
    for (one, other) in synthetic.iter().zip(&codex) {
        assert_eq!(one, other);
    }
    // Both could agree on nothing at all.
    let said = |word: &str| {
        let found = synthetic.iter().find(|(asked, _)| *asked == word);
        found.expect("asked").1.clone()
    };
    assert_eq!(
        said("run: echo hi"),
        [
            "command Some(Done) Some(0) hi\n",
            "request Command allowOnce=true refuse=true",
            "answer echo: run: echo hi",
            "Completed",
        ]
    );
    assert_eq!(said("run: touch refused")[0], "command Some(Refused) None ");
    assert_eq!(
        said("slow: 0.6"),
        [
            "answer 느림 느림 느림 ",
            "answer echo: slow: 0.6",
            "Completed"
        ]
    );
    assert_eq!(said("say: say.json")[0], "answer 머리 가 나");
    assert_eq!(said("fail: 망가졌습니다"), ["failed: 망가졌습니다"]);
    assert_eq!(said("many: 3").len(), 5);
    assert_eq!(
        said("agents.compact"),
        ["compaction Some(Done)", "Completed"]
    );
}

/// But for what Claude Code cannot do: it cuts the line feeds at the end of an output, and asks
/// nothing that need not be answered.
#[test]
fn claude_code_does_the_same_for_a_word() {
    let [synthetic, claude] = [Family::Synthetic, Family::Claude].map(transcript);
    for ((word, one), (_, other)) in synthetic.iter().zip(&claude) {
        let mut wanted: Vec<String> = one.iter().map(|line| line.trim_end().into()).collect();
        if *word == "ask" {
            let both = wanted[0].find(r#", ("q2""#).expect("the second question");
            let end = wanted[0].rfind("] allowOnce").expect("the end");
            wanted[0].replace_range(both..end, "");
        }
        let other: Vec<&str> = other.iter().map(|line| line.trim_end()).collect();
        assert_eq!(other, wanted, "{word}");
    }
}

#[test]
fn a_word_listens_while_it_works() {
    for family in ALL {
        let place = Place::new(family);
        let say = json!({"head": "머리", "tail": vec!["꼬리"; 100], "every": 100});
        std::fs::write(place.folder().join("say.json"), say.to_string()).expect("say");
        let mut live = Live::open(&place, "f-1", None);
        live.opened();
        for word in ["slow: 5", "say: say.json"] {
            live.say(word);
            let seen = live.piece();
            let turn = seen.iter().find_map(|event| match event {
                Event::TurnStarted { turn, .. } => Some(turn.clone()),
                _ => None,
            });
            let asked = Instant::now();
            live.command(Command::Interrupt {
                turn: turn.expect("a turn"),
            });
            let ended = live.turn();
            assert!(
                asked.elapsed() < Duration::from_secs(1),
                "{family:?} {word}"
            );
            assert!(
                matches!(
                    ended.last(),
                    Some(Event::TurnEnded {
                        end: TurnEnd::Interrupted,
                        ..
                    })
                ),
                "{family:?} {word}: {ended:?}"
            );
        }
        // Claude Code answers in a turn of its own: see its own tests. The others answer once
        // they have said what they were saying: see `acp.rs` and `rpc.rs`.
        if !BOTH.contains(&family) {
            continue;
        }
        // And it goes on with the next one.
        live.say("slow: 1");
        let seen = live.piece();
        let turn = seen.iter().find_map(|event| match event {
            Event::TurnStarted { turn, .. } => Some(turn.clone()),
            _ => None,
        });
        live.command(Command::Steer {
            id: "s-1".into(),
            turn: turn.expect("a turn"),
            content: ChatContent::Text {
                text: "더 ".into(),
                images: vec![],
            },
        });
        let mut events = seen;
        events.extend(live.turn());
        let answer = &common(&events)[0];
        assert!(answer.contains("더 "), "{family:?}: {answer}");
        assert_eq!(answer.matches("느림").count(), 5, "{family:?}: {answer}");
    }
}

#[test]
fn a_script_without_words_only_echoes() {
    let place = Place::new(Family::Synthetic);
    std::fs::write(place.script(), "[]").expect("script");
    let mut live = Live::open(&place, "f-1", None);
    live.opened();
    live.say("run: touch x");
    assert_eq!(
        common(&live.turn()),
        ["answer echo: run: touch x", "Completed"]
    );
    assert!(!place.folder().join("x").exists());
}

#[test]
fn two_conversations_share_a_script() {
    let first = Place::new(Family::Synthetic);
    let second = Place::new(Family::Synthetic);
    // Both tools are given the script of the first under one path: only the work folders differ.
    let shared = Place {
        family: Family::Synthetic,
        home: first.home.clone(),
        work: second.work,
    };
    let mut one = Live::open(&first, "f-1", None);
    let (conversation, _) = one.opened();
    let mut two = Live::open(&shared, "f-2", None);
    two.opened();
    for (live, text) in [(&mut one, "a1"), (&mut two, "b1")] {
        live.say(text);
        live.turn();
    }
    // The second writes last: what it keeps must not be what the first comes back to.
    for (live, text) in [(&mut one, "a2"), (&mut two, "b2")] {
        live.say(text);
        live.turn();
    }
    drop(one);
    let kept = Conversation {
        id: conversation.clone(),
        used: true,
    };
    let mut one = Live::open(&first, "f-3", Some(kept));
    assert_eq!(one.opened(), (conversation, false));
    one.say("a3");
    one.turn();
    let said = |folder: PathBuf| -> Vec<String> {
        first
            .record()
            .iter()
            .filter(|line| line["folder"] == json!(folder))
            .filter(|line| line["command"]["type"] == "instruct")
            .filter_map(|line| line["command"]["content"]["text"].as_str())
            .map(str::to_owned)
            .collect()
    };
    assert_eq!(said(first.folder()), ["a1", "a2", "a3"]);
    assert_eq!(said(shared.folder()), ["b1", "b2"]);
}

/// The models the tool told of in these events.
fn told(events: &[Event]) -> Vec<&str> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::Reported(settings) => settings.model.as_deref(),
            _ => None,
        })
        .collect()
}

fn position(events: &[Event], wanted: impl Fn(&Event) -> bool) -> usize {
    events.iter().position(wanted).expect("the event")
}

#[test]
fn the_settings_in_use_are_told() {
    for family in BOTH {
        let place = Place::new(family);
        let (usual, other) = match family {
            Family::Synthetic => ("small", "large"),
            Family::Codex => ("fake-model", "fake-other"),
            _ => unreachable!("an instruction names no model"),
        };
        if family == Family::Codex {
            let model = |name: &str, is_default: bool| {
                json!({"id": name, "model": name, "displayName": name, "hidden": false,
                    "supportedReasoningEfforts": [
                        {"reasoningEffort": "medium", "description": "medium"}],
                    "defaultReasoningEffort": "medium", "isDefault": is_default})
            };
            let setup = json!({"models": [model(usual, true), model(other, false)]});
            std::fs::write(place.home.path().join("fake.json"), setup.to_string()).expect("setup");
        }
        let mut live = Live::open(&place, "f-1", None);
        let mut opening = live.until("Reported", |event| matches!(event, Event::Reported(_)));
        assert_eq!(told(&opening), [usual], "{family:?}");
        let Some(Event::Reported(settings)) = opening.pop() else {
            unreachable!()
        };
        assert!(settings.permission.is_some(), "{family:?}");

        live.say_with("one", Some(other));
        let events = live.turn();
        assert_eq!(told(&events), [other], "{family:?}: {events:?}");
        let reported = position(&events, |event| matches!(event, Event::Reported(_)));
        let started = position(&events, |event| matches!(event, Event::TurnStarted { .. }));
        assert!(reported < started, "{family:?}: {events:?}");

        live.say_with("two", Some(other));
        let events = live.turn();
        assert_eq!(told(&events), [""; 0], "{family:?}: {events:?}");

        live.say_with("three", Some("refused"));
        let events = live.until("Refused", |event| matches!(event, Event::Refused { .. }));
        assert!(
            matches!(events.last(), Some(Event::Refused { message, .. })
                if message == "이 모델을 쓸 수 없습니다"),
            "{family:?}: {events:?}"
        );
        live.say_with("four", Some(other));
        let events = live.turn();
        let turns = events
            .iter()
            .filter(|event| matches!(event, Event::TurnStarted { .. }))
            .count();
        assert_eq!(
            (turns, told(&events).len()),
            (1, 0),
            "{family:?}: {events:?}"
        );
        assert_eq!(common(&events)[0], "answer echo: four", "{family:?}");

        live.say("five");
        let events = live.turn();
        assert_eq!(told(&events), [usual], "{family:?}: {events:?}");

        if family == Family::Synthetic {
            live.command(Command::Set {
                key: SettingKey::Effort,
                value: Some("refused".into()),
            });
            live.until("SettingRefused", |event| {
                matches!(
                    event,
                    Event::SettingRefused {
                        key: SettingKey::Effort,
                        ..
                    }
                )
            });
        }
    }
}

fn running(pid: u64) -> bool {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    stat.rsplit_once(") ")
        .is_some_and(|(_, rest)| !rest.starts_with(['Z', 'X']))
}

/// Claude Code tells of its work in the turn, the others after it.
fn work_after(live: &mut Live, turn: &[Event]) -> Vec<ChatWork> {
    let told = turn.iter().rev().find_map(|event| match event {
        Event::Work(work) => work.clone().filter(|work| !work.is_empty()),
        _ => None,
    });
    told.unwrap_or_else(|| live.work())
}

/// The command that a word left running last.
fn spawned(place: &Place) -> Option<u64> {
    let record = place.record();
    let mut lines = record.iter().rev();
    lines.find_map(|line| line["spawned"].as_u64())
}

#[test]
fn a_command_that_stays_is_one_piece_of_work_until_it_is_ended() {
    // Pi does not tell of what it left: see `rpc.rs`.
    for family in ALL.into_iter().filter(|family| *family != Family::Pi) {
        let place = Place::new(family);
        let mut live = Live::open(&place, "f-1", None);
        live.opened();
        live.say("stay: 60");
        let events = live.turn();
        assert!(
            common(&events).contains(&"answer echo: stay: 60".to_owned()),
            "{family:?}: {events:?}"
        );
        let work = work_after(&mut live, &events);
        assert_eq!(work.len(), 1, "{family:?}: {work:?}");
        let pid = spawned(&place);
        // A subagent and a schedule are no commands: see `acp.rs`.
        let process = !matches!(family, Family::OpenCode | Family::Antigravity);
        assert_eq!(work[0].process, process, "{family:?}: {work:?}");
        assert_eq!(pid.is_some(), process, "{family:?}");
        assert!(pid.is_none_or(running), "{family:?}");
        live.command(Command::EndWork {
            work: work[0].id.clone(),
        });
        assert_eq!(live.work(), [], "{family:?}");
        let Some(pid) = pid else { continue };
        let started = Instant::now();
        while running(pid) {
            assert!(started.elapsed() < PATIENCE, "{family:?}: the sleep stays");
            std::thread::sleep(Duration::from_millis(20));
        }

        // One that still runs ends with the tool.
        live.say("stay: 60");
        let events = live.turn();
        assert_eq!(work_after(&mut live, &events).len(), 1, "{family:?}");
        let pid = spawned(&place).expect("the second sleep");
        assert!(running(pid), "{family:?}");
        drop(live);
        let started = Instant::now();
        while running(pid) {
            assert!(
                started.elapsed() < PATIENCE,
                "{family:?}: the sleep outlives the tool"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
