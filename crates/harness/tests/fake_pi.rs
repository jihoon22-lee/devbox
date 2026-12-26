//! The scripted Pi as a real process: its lines have the shapes of the recorded ones, and the
//! adapter talks with it over real pipes.

mod scripted;

use devbox_harness::adapter::*;
use devbox_harness::model::*;
use scripted::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

const FRESH: &str = "a1111111-2222-4333-8444-555555555555";
const FAKE: &str = "pi/fake-pi.py";

/// What the adapter reads, by kind of line.
const REQUIRED: [(&str, &str); 24] = [
    (
        "response:get_state",
        "data.sessionId data.sessionFile data.model data.thinkingLevel data.messageCount \
         data.isStreaming data.isCompacting",
    ),
    ("response:get_available_models", "data.models"),
    ("response:get_commands", "data.commands"),
    (
        "response:get_session_stats",
        "data.sessionId data.tokens data.contextUsage",
    ),
    ("response:get_last_assistant_text", "data.text"),
    ("response:set_model", "data.id data.provider"),
    ("response:set_thinking_level", "id success"),
    ("response:prompt", "data.disposition"),
    ("response:clear_queue", "data.steering data.followUp"),
    ("response:abort", "id success"),
    ("response:compact", "data.summary"),
    ("response:error", "error command"),
    ("message_start:user", "message.content"),
    (
        "message_end:assistant",
        "message.content message.stopReason",
    ),
    (
        "message_update:text_delta",
        "assistantMessageEvent.delta assistantMessageEvent.contentIndex",
    ),
    ("message_update:text_end", "assistantMessageEvent.content"),
    ("tool_execution_start:", "toolCallId toolName args"),
    ("tool_execution_update:", "toolCallId partialResult"),
    (
        "tool_execution_end:",
        "toolCallId result isError result.content",
    ),
    ("extension_ui_request:confirm", "id title message"),
    ("extension_ui_request:notify", "message notifyType"),
    ("queue_update:", "steering"),
    ("auto_retry_start:", "errorMessage"),
    ("agent_settled:", "aborted"),
];

#[test]
fn the_fake_answers_like_the_recorded_tool() {
    let sandbox = Sandbox::new();
    let arguments = ["--mode", "rpc", "--session-id", FRESH].map(String::from);
    let mut fake = Fake::spawn(FAKE, &sandbox, &arguments);
    let mut seen: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut number = 0;
    let mut tell = |fake: &mut Fake, mut command: Value, done: &dyn Fn(&Value) -> bool| {
        number += 1;
        if command["type"] != "extension_ui_response" {
            command["id"] = format!("t{number}").into();
        }
        fake.write(format!("{command}\n").as_bytes());
        loop {
            let line: Value = serde_json::from_slice(&fake.line()).expect("JSON");
            seen.entry(kind(&line)).or_default().extend(fields(&line));
            if done(&line) {
                return line;
            }
        }
    };
    let answered = |line: &Value| line["type"] == "response";
    let settled = |line: &Value| line["type"] == "agent_settled";
    let prompt = |text: &str| json!({"type": "prompt", "message": text});
    for command in [
        json!({"type": "get_state"}),
        json!({"type": "get_available_models"}),
        json!({"type": "get_commands"}),
        json!({"type": "set_model", "provider": "mock", "modelId": "mock-b"}),
        json!({"type": "set_model", "provider": "mock", "modelId": "nope"}),
        json!({"type": "set_thinking_level", "level": "low"}),
        prompt("/hello"),
        json!({"type": "compact"}),
        json!({"type": "abort"}),
        json!({"type": "nope"}),
    ] {
        tell(&mut fake, command, &answered);
    }
    for text in [
        "run: echo hi",
        "patch: made.txt",
        "fail: 500",
        "retry: later",
        "compact",
    ] {
        tell(&mut fake, prompt(text), &settled);
    }
    tell(
        &mut fake,
        json!({"type": "get_last_assistant_text"}),
        &answered,
    );
    tell(&mut fake, json!({"type": "get_session_stats"}), &answered);
    let asked = tell(&mut fake, prompt("ask"), &|line| {
        line["method"] == "confirm"
    });
    let answer = json!({"type": "extension_ui_response", "id": asked["id"], "confirmed": true});
    tell(&mut fake, answer, &settled);
    tell(&mut fake, prompt("slow: 20"), &|line| {
        line["type"] == "tool_execution_start"
    });
    let steer = json!({"type": "prompt", "message": "also", "streamingBehavior": "steer"});
    tell(&mut fake, steer, &answered);
    tell(&mut fake, prompt("too early"), &answered);
    tell(&mut fake, json!({"type": "clear_queue"}), &answered);
    tell(&mut fake, json!({"type": "abort"}), &answered);
    assert_eq!(fake.close(), Some(0));

    compare(&seen, "pi/1.10.0", &REQUIRED);
}

#[test]
fn a_conversation_is_stopped_and_opened_again() {
    let sandbox = Sandbox::new();
    let open = Open {
        generation: 1,
        folder: sandbox.path("work"),
        fresh: FRESH.into(),
        client: "0.0.0".into(),
        ..Open::default()
    };
    let mut run = Run::start(FAKE, Family::Pi, &sandbox, open.clone());
    let events = run.until(|event| matches!(event, Event::Opened { .. }));
    let conversation = opened(&events).0.to_owned();

    run.instruct("i1", "run: echo x >> marker");
    let events = run.until(ended);
    assert_eq!(end_of(&events), &TurnEnd::Completed);

    run.instruct("i2", "ask");
    let events = run.until(|event| {
        matches!(event, Event::Item(update) if matches!(update.body, ChatItemBody::Request(_)))
    });
    let request = events.iter().find_map(|event| match event {
        Event::Item(update) => match &update.body {
            ChatItemBody::Request(request) => Some(request.id.clone()),
            _ => None,
        },
        _ => None,
    });
    run.give(Input::Do(Command::Answer {
        request: request.expect("a request"),
        answer: ChatAnswer::Choice {
            choice: ChatChoice::Accept,
        },
    }));
    let events = run.until(ended);
    assert_eq!(end_of(&events), &TurnEnd::Completed);

    run.instruct("i3", "slow: 30");
    let events = run.until(|event| {
        matches!(event, Event::Item(update) if matches!(update.body, ChatItemBody::Command { .. }))
    });
    let turn = events.iter().find_map(|event| match event {
        Event::TurnStarted { turn, .. } => Some(turn.clone()),
        _ => None,
    });
    let stopped = Instant::now();
    run.give(Input::Do(Command::Interrupt {
        turn: turn.expect("a turn"),
    }));
    let events = run.until(ended);
    assert_eq!(end_of(&events), &TurnEnd::Interrupted);
    assert!(stopped.elapsed() < Duration::from_secs(15));
    assert_eq!(run.end(), Some(0));
    drop(run);

    let open = Open {
        generation: 2,
        conversation: Some(Conversation {
            id: conversation.clone(),
            used: true,
        }),
        fresh: "b1111111-2222-4333-8444-555555555555".into(),
        ..open
    };
    let mut run = Run::start(FAKE, Family::Pi, &sandbox, open);
    let events = run.until(|event| matches!(event, Event::Opened { .. }));
    assert_eq!(opened(&events), (conversation.as_str(), false));
    let count = run.heard[0]["data"]["messageCount"].as_u64();
    assert!(count.is_some_and(|count| count > 0), "{:?}", run.heard[0]);
    assert_eq!(run.end(), Some(0));
    let marker = std::fs::read_to_string(sandbox.path("work").join("marker")).expect("a marker");
    assert_eq!(marker, "x\n");
}

/// What it does for one is in `words.rs`.
#[test]
fn the_words_are_said_in_the_lines_of_the_recorded_tool() {
    say_words(FAKE, Family::Pi, "pi/1.10.0");
}

fn delegated(sandbox: &Sandbox) -> Open {
    let pi = tool(Family::Pi);
    let file = sandbox.path("host.js");
    let delegate = devbox_harness::delegate::Delegate {
        file: Some(file.clone()),
        server: "devbox_delegate_1a2b3c4d".into(),
        program: "python3".into(),
        arguments: vec![
            format!("{}/tests/words_live/ping.py", env!("CARGO_MANIFEST_DIR")),
            sandbox.path("ping.jsonl").display().to_string(),
            "list_targets".into(),
        ],
    };
    std::fs::write(&file, pi.delegate_file(&delegate).expect("extension")).expect("fixture");
    Open {
        fresh: FRESH.into(),
        folder: sandbox.path("work"),
        delegate: Some(delegate),
        ..Open::default()
    }
}

#[test]
fn without_extensions_it_is_missing() {
    let sandbox = Sandbox::new();
    let open = delegated(&sandbox);
    let mut args = tool(Family::Pi).arguments(&open);
    args.push("--no-extensions".into());
    let mut fake = Fake::spawn(FAKE, &sandbox, &args);
    let mut pi = tool(Family::Pi).open(open);
    pi.step(Input::Started);
    let bytes = fake.line();
    let step = pi.step(Input::Line {
        stream: Stream::Out,
        bytes: &bytes,
    });
    assert!(step.events.contains(&Event::Delegates(false)));
    assert!(!sandbox.path("ping.jsonl").exists());
    assert_eq!(fake.close(), Some(0));
}

#[test]
fn nothing_is_written_below_the_users_folder() {
    let sandbox = Sandbox::new();
    let entries = || {
        std::fs::read_dir(sandbox.path("home"))
            .expect("fake home")
            .map(|e| e.expect("entry").path())
            .collect::<Vec<_>>()
    };
    let before = entries();
    std::fs::write(sandbox.path("agent/fake.json"), r#"{"words":true}"#).expect("script");
    let mut run = Run::start(FAKE, Family::Pi, &sandbox, delegated(&sandbox));
    run.until(|e| matches!(e, Event::Opened { .. }));
    run.instruct("i", "call: list_targets {}");
    let events = run.until(ended);
    assert!(events.iter().any(|e| match e {
        Event::Item(i) => matches!(&i.body,ChatItemBody::Answer{text,..} if text.contains("pong")),
        Event::Append { text, .. } => text.contains("pong"),
        _ => false,
    }));
    assert_eq!(run.end(), Some(0));
    assert_eq!(entries(), before);
}
