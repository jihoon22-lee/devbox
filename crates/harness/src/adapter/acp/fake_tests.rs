//! `fake-acp.py` run as a process: that it speaks like the recorded tools, and the two adapters
//! against it.

mod background;
mod fields;
mod pipe;
mod run;
mod stops;
mod words;

use crate::adapter::*;
use crate::model::*;
use fields::Kinds;
use run::{Folders, Launch, Run};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

const BOTH: [Family; 2] = [Family::OpenCode, Family::Antigravity];

/// What a conversation starts with in these tests: OpenCode is told to ask.
fn launch(family: Family) -> Launch {
    let ask = (family == Family::OpenCode).then(|| "ask".to_owned());
    Launch {
        settings: ChosenSettings {
            permission: ask,
            ..ChosenSettings::default()
        },
        ..Launch::default()
    }
}

fn is_end(event: &Event) -> bool {
    matches!(event, Event::TurnEnded { .. })
}

/// The next events up to the end of a turn, and that end.
fn end(run: &mut Run) -> (Vec<Event>, TurnEnd) {
    let events = run.until(is_end);
    match events.last() {
        Some(Event::TurnEnded { end, .. }) => (events.clone(), end.clone()),
        _ => unreachable!(),
    }
}

/// The turn that starts next, and by whom.
fn begun(run: &mut Run) -> (String, TurnBy) {
    let events = run.until(|event| matches!(event, Event::TurnStarted { .. }));
    match events.last() {
        Some(Event::TurnStarted { turn, by, .. }) => (turn.clone(), *by),
        _ => unreachable!(),
    }
}

/// The next card.
fn card(run: &mut Run) -> ChatRequest {
    let of = |event: &Event| match event {
        Event::Item(ItemUpdate {
            open: true,
            body: ChatItemBody::Request(card),
            ..
        }) => Some(card.clone()),
        _ => None,
    };
    let events = run.until(|event| of(event).is_some());
    events.last().and_then(of).expect("a card")
}

/// What these events show, as it is at last, in the order it came: the items with their status.
fn shown(events: &[Event]) -> Vec<Value> {
    let mut items: Vec<(&str, Value)> = Vec::new();
    for event in events {
        let key = match event {
            Event::Item(item) => &item.key,
            Event::Append { key, .. } | Event::Closed { key, .. } => key,
            _ => continue,
        };
        let at = items.iter().position(|(known, _)| known == key);
        match (event, at) {
            (Event::Item(item), at) => {
                let body = serde_json::to_value(&item.body).expect("JSON");
                match at {
                    Some(at) => items[at].1 = body,
                    None => items.push((key, body)),
                }
            }
            (Event::Append { text, .. }, Some(at)) => {
                let shown = &mut items[at].1["text"];
                *shown = [shown.as_str().unwrap_or_default(), text].concat().into();
            }
            (Event::Closed { status, .. }, Some(at)) => items[at].1["status"] = json!(status),
            _ => {}
        }
    }
    items.into_iter().map(|(_, shown)| shown).collect()
}

fn of_kind(events: &[Event], name: &str) -> Vec<Value> {
    let items = shown(events).into_iter();
    items.filter(|item| item["kind"] == name).collect()
}

fn answers(events: &[Event]) -> Vec<String> {
    let answers = of_kind(events, "answer").into_iter();
    let text = |answer: Value| answer["text"].as_str().map(|text| text.trim().to_owned());
    answers.filter_map(text).collect()
}

fn reported(events: &[Event]) -> ReportedSettings {
    let mut reported = events.iter().rev().filter_map(|event| match event {
        Event::Reported(reported) => Some(reported.clone()),
        _ => None,
    });
    reported.next().expect("Reported")
}

fn open(run: &mut Run) -> Vec<Event> {
    let events = run.until(|event| matches!(event, Event::Opened { .. } | Event::OpenFailed(_)));
    assert!(
        matches!(events.last(), Some(Event::Opened { .. })),
        "{events:?}"
    );
    events
}

/// Instructs, answers the card that comes up and gives the rest of the turn.
fn asked(run: &mut Run, text: &str, choice: ChatChoice) -> (ChatRequest, Vec<Event>, TurnEnd) {
    run.say(text);
    let from = run.events.len();
    let card = card(run);
    assert_eq!(
        card.answers,
        [ChatChoice::AllowOnce, ChatChoice::RefuseAndStop]
    );
    run.choose(&card.id, choice);
    let (_, end) = end(run);
    (card, run.events[from..].to_vec(), end)
}

/// Everything a conversation of the user can be asked for. The lines the fake wrote, with what
/// each was about.
fn works(family: Family) -> Vec<(String, Value)> {
    let opencode = family == Family::OpenCode;
    let folders = Folders::new(family);
    let mut run = Run::start(&folders, launch(family));
    open(&mut run);
    let set = |model: &str, effort: &str, value: &str, detail: &str| ReportedSettings {
        model: Some(model.into()),
        effort: Some(effort.into()),
        permission: Some(ReportedPermission {
            value: Some(value.into()),
            detail: detail.into(),
        }),
    };
    let first = if opencode {
        set("mock/m1", "default", "ask", "Build")
    } else {
        set("gemini-4-neon", "high", "default", "Default")
    };
    assert_eq!(reported(&run.events), first);

    commands_and_files(&folders, &mut run);
    questions(&mut run);
    answers_under_way(&mut run);

    run.act(Command::Compact);
    let (events, compacted) = end(&mut run);
    assert_eq!(compacted, TurnEnd::Completed);
    let compaction = json!({"kind": "compaction", "status": "done"});
    assert_eq!(of_kind(&events, "compaction"), [compaction]);

    run.say(if opencode { "fail: quota" } else { "fail: 429" });
    let (_, failed) = end(&mut run);
    let limit = FailReason::UsageLimit;
    assert!(
        matches!(&failed, TurnEnd::Failed { reason, .. } if *reason == limit),
        "{failed:?}"
    );

    let second = if opencode {
        set("mock/m2", "default", "ask", "Build")
    } else {
        set("gemini-4-carbon", "medium", "default", "Default")
    };
    run.act(Command::Set {
        key: SettingKey::Model,
        value: second.model.clone(),
    });
    run.until(|event| matches!(event, Event::Reported(_)));
    assert_eq!(reported(&run.events), second);

    run.say("run: sleep 60");
    let request = card(&mut run).id;
    run.choose(&request, ChatChoice::AllowOnce);
    folders.wait_for("sleep");
    let closing = Instant::now();
    assert_eq!(run.close(), Some(0));
    assert!(closing.elapsed() < Duration::from_secs(5));
    assert_eq!(folders.processes(), [0_u32; 0]);

    let conversation = conversation(&run);
    let mut again = Run::start(
        &folders,
        Launch {
            conversation: Some(conversation.clone()),
            reported: second.clone(),
            ..launch(family)
        },
    );
    let events = open(&mut again);
    let opened = Event::Opened {
        conversation: conversation.id,
        version: Some(if opencode { "2.6.3" } else { "1.6.3" }.into()),
        replaced: false,
    };
    assert_eq!(events.last(), Some(&opened));
    assert_eq!(reported(&again.events).model, second.model);
    echoes(&mut again, "again");
    assert_eq!(again.close(), Some(0));
    [run.told(), again.told()].concat()
}

fn conversation(run: &Run) -> Conversation {
    let mut ids = run.events.iter().filter_map(|event| match event {
        Event::Opened { conversation, .. } => Some(conversation.clone()),
        _ => None,
    });
    Conversation {
        id: ids.next().expect("Opened"),
        used: true,
    }
}

fn echoes(run: &mut Run, text: &str) {
    run.say(text);
    let (events, end) = end(run);
    assert_eq!(answers(&events), [format!("echo: {text}")]);
    assert_eq!(end, TurnEnd::Completed);
}

fn commands_and_files(folders: &Folders, run: &mut Run) {
    let opencode = folders.family == Family::OpenCode;
    let command = "run: echo x >> marker";
    for (choice, status, last) in [
        (ChatChoice::AllowOnce, "done", TurnEnd::Completed),
        (ChatChoice::RefuseAndStop, "refused", TurnEnd::Interrupted),
    ] {
        let (card, events, end) = asked(run, command, choice);
        let ChatAsk::Permission {
            action, subject, ..
        } = card.ask
        else {
            panic!("{card:?}")
        };
        assert_eq!(action, PermissionAction::Command);
        assert_eq!(subject, "echo x >> marker");
        let commands = of_kind(&events, "command");
        assert_eq!(commands.len(), 1, "{commands:?}");
        assert_eq!(commands[0]["status"], status);
        let ran = choice == ChatChoice::AllowOnce;
        assert_eq!(commands[0]["exitCode"] == 0, ran);
        assert_eq!(
            answers(&events).as_slice(),
            ["ran"].get(..usize::from(ran)).expect("one")
        );
        assert_eq!(end, last);
        assert_eq!(folders.marker("marker").as_deref(), Some("x\n"));
    }

    // The second time the file is there.
    for there in [false, true] {
        let (card, events, end) = asked(run, "write: a.txt", ChatChoice::AllowOnce);
        let ChatAsk::Permission { files, reason, .. } = card.ask else {
            panic!("{card:?}")
        };
        let changes: Vec<&ChatFileChange> = files.iter().map(|file| &file.change).collect();
        // Antigravity's request does not show what was there.
        let (asks, says) = match (there, opencode) {
            (false, _) => (ChatFileChange::Add, None),
            (true, true) => (ChatFileChange::Edit, None),
            (true, false) => (
                ChatFileChange::Write,
                Some("같은 이름의 파일이 있으면 통째로 바꿉니다."),
            ),
        };
        assert_eq!(changes, [&asks]);
        assert_eq!(reason.as_deref(), says);
        let written = of_kind(&events, "files");
        assert_eq!(written.len(), 1, "{written:?}");
        assert_eq!(written[0]["status"], "done");
        let wrote = if there { "edit" } else { "add" };
        assert_eq!(written[0]["files"][0]["change"]["type"], wrote);
        assert_eq!(folders.marker("a.txt").as_deref(), Some("fake\n"));
        assert_eq!(end, TurnEnd::Completed);
    }
}

fn questions(run: &mut Run) {
    run.say("ask");
    let card = card(run);
    let ChatAsk::Question { fields, .. } = &card.ask else {
        panic!("{card:?}")
    };
    let [field] = fields.as_slice() else {
        panic!("{fields:?}")
    };
    assert!(field.other);
    run.act(Command::Answer {
        request: card.id.clone(),
        answer: ChatAnswer::Fields {
            fields: vec![FieldAnswer {
                name: field.name.clone(),
                values: vec![field.options[0].value.clone(), "typed".into()],
            }],
        },
    });
    let (events, end) = end(run);
    let answered = if field.name == "q0" {
        r#"answered: {"q0": "bun", "q0_custom": "typed"}"#
    } else {
        r#"answered: {"q1": "1", "q1_other": "typed"}"#
    };
    assert_eq!(answers(&events), [answered]);
    assert_eq!(end, TurnEnd::Completed);
}

fn answers_under_way(run: &mut Run) {
    let has_text = |event: &Event| matches!(event, Event::Item(item) if matches!(item.body, ChatItemBody::Answer { .. }));
    let from = run.events.len();
    run.say("slow: 1");
    let (turn, _) = begun(run);
    run.until(has_text);
    run.steer(&turn, "more");
    let (_, ended) = end(run);
    let events = &run.events[from..];
    let accepted = |event: &&Event| matches!(event, Event::Accepted { .. });
    assert_eq!(events.iter().filter(accepted).count(), 2);
    assert_eq!(events.iter().filter(|event| is_end(event)).count(), 1);
    let said = answers(events).concat();
    assert!(said.starts_with("tick0 tick1 "), "{said}");
    assert!(said.ends_with("echo: more"), "{said}");
    assert_eq!(ended, TurnEnd::Completed);

    // A log line in the middle of an answer that is then silent.
    run.say("log: 0.3");
    let (events, ended) = end(run);
    assert_eq!(answers(&events), ["before after"]);
    assert_eq!(run.plain, [None]);
    assert_eq!(ended, TurnEnd::Completed);

    run.say("slow: 30");
    let (turn, _) = begun(run);
    run.until(has_text);
    let stopping = Instant::now();
    run.act(Command::Interrupt { turn });
    assert_eq!(end(run).1, TurnEnd::Interrupted);
    assert!(stopping.elapsed() < Duration::from_secs(2));
}

/// What a tool does without a turn of the user, and how that is stopped.
fn starts_by_itself(family: Family) -> Vec<(String, Value)> {
    let opencode = family == Family::OpenCode;
    let folders = Folders::new(family);
    let mut run = Run::start(&folders, launch(family));
    open(&mut run);

    run.say("later: 0.2 slow: 30");
    assert_eq!(end(&mut run).1, TurnEnd::Completed);
    stop_its_turn(&mut run, opencode);
    echoes(&mut run, "again");

    let is_work = |event: &Event| matches!(event, Event::Work(_));
    run.say("stay: 30");
    let events = run.until(is_work);
    let Some(Event::Work(Some(work))) = events.last() else {
        panic!("{events:?}")
    };
    let [work] = work.as_slice() else {
        panic!("{work:?}")
    };
    assert_eq!(end(&mut run).1, TurnEnd::Completed);
    run.act(Command::EndWork {
        work: work.id.clone(),
    });
    let events = run.until(is_work);
    assert_eq!(events.last(), Some(&Event::Work(Some(Vec::new()))));
    if opencode {
        // The end of a subagent makes it answer.
        stop_its_turn(&mut run, opencode);
    }

    let (_, events, ended) = asked(&mut run, "bg: sleep 1", ChatChoice::AllowOnce);
    assert_eq!(ended, TurnEnd::Completed);
    let status = |events: &[Event]| of_kind(events, "command")[0]["status"].clone();
    assert_eq!(status(&events), if opencode { "done" } else { "running" });
    let from = run.events.len() - events.len();
    let (turn, by) = begun(&mut run);
    assert_eq!(by, TurnBy::Tool);
    assert_eq!(status(&run.events[from..]), "done");
    let from = run.events.len();
    let stopping = Instant::now();
    run.act(Command::Interrupt { turn });
    assert_eq!(end(&mut run).1, TurnEnd::Interrupted);
    if opencode {
        // Opened again, the conversation would not hear of the command.
        assert_eq!(of_kind(&run.events[from..], "notice").len(), 1);
    } else {
        assert!(stopping.elapsed() >= Duration::from_secs(2));
        assert_eq!(run.process, []);
        run.say("die");
        let (_, died) = end(&mut run);
        assert!(matches!(died, TurnEnd::Failed { .. }), "{died:?}");
    }
    assert_eq!(run.process, [ProcessStep::CloseInput]);
    assert_eq!(run.finish(), Some(0));
    assert_eq!(folders.processes(), [0_u32; 0]);
    run.told()
}

/// The turn the tool starts next is stopped: OpenCode by closing and opening the conversation,
/// Antigravity by a sign that it does not answer.
fn stop_its_turn(run: &mut Run, opencode: bool) {
    let (turn, by) = begun(run);
    assert_eq!(by, TurnBy::Tool);
    let sent = run.wrote.len();
    let stopping = Instant::now();
    run.act(Command::Interrupt { turn });
    assert_eq!(end(run).1, TurnEnd::Interrupted);
    let sent: Vec<&Value> = run.wrote[sent..]
        .iter()
        .map(|line| &line["method"])
        .collect();
    if opencode {
        assert_eq!(sent, ["session/close", "session/resume"]);
        assert!(stopping.elapsed() < Duration::from_secs(2));
    } else {
        assert_eq!(sent, ["session/cancel"]);
        assert!(stopping.elapsed() >= Duration::from_secs(2));
    }
}

#[test]
fn the_fake_answers_like_the_recorded_tool() {
    for family in BOTH {
        let kinds = Kinds::recorded(family);
        let told = [works(family), starts_by_itself(family)].concat();
        let wrong = told
            .iter()
            .filter_map(|(about, line)| kinds.wrong(about, line));
        let wrong: BTreeSet<String> = wrong.collect();
        assert!(wrong.is_empty(), "{family:?}: {wrong:#?}");
    }
}

#[test]
fn both_tools_work_with_the_fake() {
    for family in BOTH {
        works(family);
    }
}

#[test]
fn what_the_tool_starts_by_itself() {
    for family in BOTH {
        starts_by_itself(family);
    }
}

/// What `Tool::probe` runs, and what `fake.json` changes.
#[test]
fn the_fake_is_called_like_the_tool() {
    for family in BOTH {
        let opencode = family == Family::OpenCode;
        let folders = Folders::new(family);
        let call = |words: &[&str]| {
            let words: Vec<String> = words.iter().map(|word| (*word).to_owned()).collect();
            let output = folders.command(&words).output().expect("python3");
            let text = |bytes: Vec<u8>| String::from_utf8(bytes).expect("UTF-8");
            let code = output.status.code();
            (code, text(output.stdout), text(output.stderr))
        };
        let version = if opencode { "2.6.3\n" } else { "1.6.3\n" };
        assert_eq!(call(&["--version"]).1, version);
        let models: &[&str] = if opencode {
            &["models", "--standalone"]
        } else {
            &["models"]
        };
        let (code, listed, _) = call(models);
        assert_eq!(code, Some(0));
        let first = if opencode {
            "mock/m1"
        } else {
            "gemini-4-neon-low\tGemini 4 Neon (Low)"
        };
        assert_eq!(listed.lines().next(), Some(first));
        let (code, _, said) = call(&["acp", "--other"]);
        assert_eq!(code, Some(1));
        assert!(said.contains("--other"), "{said}");

        folders.script(&json!({"signedOut": true, "version": "9.9.9"}));
        assert_eq!(call(&["--version"]).1, "9.9.9\n");
        let mut run = Run::start(&folders, launch(family));
        if opencode {
            open(&mut run);
            run.say("again");
            let (_, end) = end(&mut run);
            let signed_out = FailReason::SignIn;
            assert!(matches!(end, TurnEnd::Failed { reason, .. } if reason == signed_out));
        } else {
            let (code, _, said) = call(models);
            assert_eq!(code, Some(1));
            assert!(said.contains("Please sign in"), "{said}");
            let failed = |event: &Event| matches!(event, Event::OpenFailed(OpenFailure::SignIn));
            run.until(failed);
        }
        run.close();
    }
}

#[test]
fn opencode_asks_only_when_told() {
    let folders = Folders::new(Family::OpenCode);
    let bare = Launch {
        bare: true,
        ..Launch::default()
    };
    let mut run = Run::start(&folders, bare);
    open(&mut run);
    run.say("run: echo x > ran");
    let (events, ended) = end(&mut run);
    assert_eq!(of_kind(&events, "request"), [Value::Null; 0]);
    assert_eq!(ended, TurnEnd::Completed);
    assert_eq!(folders.marker("ran").as_deref(), Some("x\n"));
    assert_eq!(run.close(), Some(0));

    let mut run = Run::start(&folders, launch(Family::OpenCode));
    open(&mut run);
    run.say("run: echo x > asked");
    let request = card(&mut run).id;
    assert_eq!(folders.marker("asked"), None);
    run.choose(&request, ChatChoice::AllowOnce);
    assert_eq!(end(&mut run).1, TurnEnd::Completed);
    assert_eq!(folders.marker("asked").as_deref(), Some("x\n"));
    assert_eq!(run.close(), Some(0));

    // What the adapter hands on was given to the second process only.
    let received = folders.received();
    let starts = received
        .iter()
        .filter(|entry| entry["arguments"].is_array());
    let given: Vec<usize> = starts
        .map(|entry| {
            entry["opencode"]
                .as_object()
                .map_or(0, serde_json::Map::len)
        })
        .collect();
    assert_eq!(given, [0, 3]);
}

#[test]
fn a_conversation_of_another_folder_stays_closed() {
    let folders = Folders::new(Family::Antigravity);
    let mut run = Run::start(&folders, launch(Family::Antigravity));
    open(&mut run);
    echoes(&mut run, "here");
    assert_eq!(run.close(), Some(0));

    let other = folders.other();
    let mut again = Run::start(
        &folders,
        Launch {
            conversation: Some(conversation(&run)),
            folder: Some(other),
            ..launch(Family::Antigravity)
        },
    );
    let events = again.until(|event| matches!(event, Event::OpenFailed(_)));
    let failed = Event::OpenFailed(OpenFailure::OtherConversation);
    assert_eq!(events.last(), Some(&failed));
    assert_eq!(again.close(), Some(0));
    let received = folders.received();
    let mut lines = received.iter().map(|entry| &entry["line"]["method"]);
    assert!(lines.all(|method| method != "session/resume"));
}
