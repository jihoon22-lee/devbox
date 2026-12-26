//! The scripted omp as a real process: its lines have the shapes of the recorded ones, and the
//! adapter talks with it over real pipes.

mod scripted;

use devbox_harness::adapter::*;
use devbox_harness::model::*;
use scripted::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const FRESH: &str = "01900000-0000-7000-8000-000000000001";
const FAKE: &str = "omp/fake-omp.py";

/// What the adapter reads, by kind of line.
const REQUIRED: [(&str, &str); 36] = [
    ("ready:", "supportedProtocolVersions"),
    ("available_commands_update:", "commands"),
    (
        "response:get_state",
        "data.sessionId data.sessionFile data.model data.thinkingLevel data.thinkingLevels \
         data.configuredThinkingLevel data.messageCount data.isStreaming data.isCompacting \
         data.isSettled data.hasPendingAsyncWork data.contextUsage",
    ),
    ("response:get_available_models", "data.models"),
    (
        "response:get_session_stats",
        "data.sessionId data.tokens data.contextUsage",
    ),
    ("response:get_last_assistant_text", "data.text"),
    ("response:set_model", "data.id data.provider"),
    ("response:set_thinking_level", "id success"),
    ("response:prompt", "id success data.agentInvoked"),
    (
        "response:abort_and_restore_queue",
        "data.steering data.followUp",
    ),
    ("response:compact", "data.summary"),
    ("response:error", "error command"),
    ("thinking_level_changed:", "thinkingLevel"),
    ("message_start:user", "message.content"),
    ("message_start:custom", "message.customType message.details"),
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
        "toolCallId result isError result.content result.details.async.jobId \
         result.details.async.state",
    ),
    (
        "extension_ui_request:select",
        "id title options approval toolCallId",
    ),
    ("extension_ui_request:form", "id html"),
    ("extension_ui_request:cancel", "targetId"),
    ("extension_ui_request:notify", "message notifyType"),
    ("command_output:", "text"),
    (
        "prompt_result:",
        "id agentInvoked status sessionSettled error",
    ),
    ("queue_update:", "steering followUp"),
    ("agent_end:", "isTerminal yielded awaitingAsyncWork"),
    ("session_settled:", ""),
    ("auto_retry_start:", "errorMessage"),
    ("auto_retry_end:", "success"),
    ("auto_compaction_start:", "reason action"),
    ("auto_compaction_end:", "aborted action"),
    ("manual_compaction_start:", ""),
    ("manual_compaction_end:", "result aborted"),
];

/// The lines of the fake, asked by hand.
struct Spoken {
    fake: Fake,
    seen: BTreeMap<String, BTreeSet<String>>,
    number: u32,
}

impl Spoken {
    /// Reads up to the line that `last` accepts.
    fn hear(&mut self, last: impl Fn(&Value) -> bool) -> Value {
        loop {
            let line: Value = serde_json::from_slice(&self.fake.line()).expect("JSON");
            let names = self.seen.entry(kind(&line)).or_default();
            names.extend(fields(&line));
            if last(&line) {
                return line;
            }
        }
    }

    fn write(&mut self, line: &Value) {
        self.fake.write(format!("{line}\n").as_bytes());
    }

    fn send(&mut self, mut command: Value) -> String {
        self.number += 1;
        let id = format!("t{}", self.number);
        command["id"] = id.clone().into();
        self.write(&command);
        id
    }

    fn ask(&mut self, command: Value) -> Value {
        let id = self.send(command);
        self.hear(|line| line["type"] == "response" && line["id"] == id.as_str())
    }

    fn prompt(&mut self, text: &str) -> String {
        self.send(json!({"type": "prompt", "message": text}))
    }

    fn asked(&mut self, method: &str) -> Value {
        self.hear(|line| line["method"] == method)
    }

    fn approve(&mut self) {
        let asked = self.asked("select");
        let id = &asked["id"];
        self.write(&json!({"type": "extension_ui_response", "id": id, "value": "Approve"}));
    }

    fn settled(&mut self) {
        self.hear(|line| line["type"] == "session_settled");
    }

    /// The id of the job that the next background result names.
    fn backgrounded(&mut self) -> String {
        let line = self.hear(|line| line["result"]["details"]["async"].is_object());
        let id = line["result"]["details"]["async"]["jobId"].as_str();
        id.expect("a job").to_owned()
    }

    fn end_job(&mut self, job: &str) {
        self.prompt(&format!("/jobs kill {job}"));
        self.settled();
    }
}

#[test]
fn the_fake_answers_like_the_recorded_tool() {
    let sandbox = Sandbox::new();
    let cwd = format!("--cwd={}", sandbox.path("work").display());
    let arguments = [
        "--mode",
        "rpc-ui",
        &cwd,
        "--session-id",
        FRESH,
        "--approval-mode",
        "always-ask",
    ]
    .map(String::from);
    let mut omp = Spoken {
        fake: Fake::spawn(FAKE, &sandbox, &arguments),
        seen: BTreeMap::new(),
        number: 0,
    };
    for command in [
        json!({"type": "set_event_filter", "events": null, "messageUpdates": "delta"}),
        json!({"type": "get_state"}),
        json!({"type": "get_available_models"}),
        json!({"type": "set_model", "provider": "mock", "modelId": "mock-b"}),
        json!({"type": "set_model", "provider": "mock", "modelId": "nope"}),
        json!({"type": "set_thinking_level", "level": "low"}),
        json!({"type": "compact"}),
        json!({"type": "abort_and_restore_queue"}),
        json!({"type": "nope"}),
    ] {
        omp.ask(command);
    }
    omp.prompt("/hello");
    omp.hear(|line| line["type"] == "prompt_result");
    for text in ["run: echo hi", "patch: made.txt"] {
        omp.prompt(text);
        omp.approve();
        omp.settled();
    }
    for text in ["fail: 500", "fail: 400", "retry: later", "compact"] {
        omp.prompt(text);
        omp.settled();
    }
    omp.prompt("serve: true");
    omp.approve();
    omp.settled();
    omp.ask(json!({"type": "get_last_assistant_text"}));
    omp.ask(json!({"type": "get_session_stats"}));

    omp.prompt("ask");
    let form = omp.asked("form");
    let data = json!({"db": "redis", "extra": ["logs"], "days": 7, "note": "n"});
    omp.write(&json!({"type": "extension_ui_response", "id": form["id"], "data": data}));
    omp.settled();

    // Refusing it ends the run, as in `ask.jsonl`.
    omp.prompt("ask");
    let form = omp.asked("form");
    omp.write(&json!({"type": "extension_ui_response", "id": form["id"], "cancelled": true}));
    let ended = omp.hear(|line| line["type"] == "tool_execution_end");
    let said = &ended["result"]["content"][0]["text"];
    assert_eq!(said, "Ask tool was cancelled by the user");
    let result = omp.hear(|line| line["type"] == "prompt_result");
    assert_eq!(result["status"], "aborted", "{result}");
    omp.settled();

    // A job that ends by itself starts a turn, one that is ended says so.
    omp.prompt("back: echo later");
    omp.approve();
    omp.settled();
    omp.prompt("back: sleep 30");
    omp.approve();
    let job = omp.backgrounded();
    omp.hear(|line| line["type"] == "prompt_result");
    omp.end_job(&job);

    // A steering instruction puts the running command into the background.
    omp.prompt("slow: 30");
    omp.approve();
    omp.hear(|line| line["type"] == "tool_execution_update");
    let also = json!({"type": "prompt", "message": "also", "streamingBehavior": "steer"});
    let steered = omp.send(also);
    let job = omp.backgrounded();
    // The steering instruction has a result of its own, before that of the run.
    let result = omp.hear(|line| line["type"] == "prompt_result");
    assert_eq!(result["id"], steered.as_str(), "{result}");
    omp.hear(|line| line["type"] == "prompt_result");
    omp.end_job(&job);

    // A stop gives back what was not put in and takes the dialog back.
    omp.prompt("ask");
    omp.asked("form");
    omp.prompt("too early");
    omp.send(json!({"type": "prompt", "message": "kept", "streamingBehavior": "steer"}));
    let stop = omp.send(json!({"type": "abort_and_restore_queue"}));
    let given = omp.hear(|line| line["id"] == stop.as_str());
    assert_eq!(given["data"]["steering"][0]["text"], "kept");
    omp.settled();
    assert_eq!(omp.fake.close(), Some(0));

    compare(&omp.seen, "omp/19.8.0", &REQUIRED);
}

fn open(sandbox: &Sandbox) -> Open {
    let mut open = Open {
        generation: 1,
        folder: sandbox.path("work"),
        fresh: FRESH.into(),
        client: "0.0.0".into(),
        ..Open::default()
    };
    open.settings.permission = Some("always-ask".into());
    open
}

/// Opened, with the name of the conversation.
fn start(sandbox: &Sandbox, open: Open) -> (Run, String, bool) {
    let mut run = Run::start(FAKE, Family::Omp, sandbox, open);
    let events = run.until(|event| matches!(event, Event::Opened { .. }));
    let (conversation, replaced) = opened(&events);
    let conversation = conversation.to_owned();
    (run, conversation, replaced)
}

/// The events up to the card, and the id of the card.
fn card(run: &mut Run) -> (Vec<Event>, String) {
    let of = |event: &Event| match event {
        Event::Item(update) => match &update.body {
            ChatItemBody::Request(request) if request.state == RequestState::Open => {
                Some(request.id.clone())
            }
            _ => None,
        },
        _ => None,
    };
    let events = run.until(|event| of(event).is_some());
    let request = events.iter().find_map(of).expect("a card");
    (events, request)
}

/// Reads on, up to the line that `last` accepts.
fn until_line(run: &mut Run, last: impl Fn(&Value) -> bool) {
    loop {
        let bytes = run.fake.line();
        let line: Value = serde_json::from_slice(&bytes).expect("JSON");
        let done = last(&line);
        run.heard.push(line);
        run.give(Input::Line {
            stream: Stream::Out,
            bytes: &bytes,
        });
        if done {
            return;
        }
    }
}

fn answer(run: &mut Run, request: String, answer: ChatAnswer) {
    run.give(Input::Do(Command::Answer { request, answer }));
}

fn choose(run: &mut Run, choice: ChatChoice) -> Vec<Event> {
    let (events, request) = card(run);
    answer(run, request, ChatAnswer::Choice { choice });
    events
}

/// Instructs, and gives the events up to the end of the turn.
fn finish(run: &mut Run) -> Vec<Event> {
    let events = run.until(ended);
    assert_eq!(end_of(&events), &TurnEnd::Completed, "{events:?}");
    events
}

fn works(event: &Event) -> Option<&[ChatWork]> {
    match event {
        Event::Work(work) => work.as_deref(),
        _ => None,
    }
}

fn noticed(events: &[Event]) -> bool {
    events.iter().any(|event| {
        matches!(event, Event::Item(update) if matches!(update.body, ChatItemBody::Notice { .. }))
    })
}

#[test]
fn a_conversation_is_stopped_and_opened_again() {
    let sandbox = Sandbox::new();
    let marker = sandbox.path("work").join("marker");
    let first = open(&sandbox);
    let (mut run, conversation, _) = start(&sandbox, first.clone());

    run.instruct("i1", "run: echo x >> marker");
    let (_, request) = card(&mut run);
    assert!(!marker.exists(), "it ran before the answer");
    let allow = ChatChoice::AllowOnce;
    answer(&mut run, request, ChatAnswer::Choice { choice: allow });
    finish(&mut run);
    assert_eq!(std::fs::read_to_string(&marker).expect("a marker"), "x\n");

    run.instruct("i2", "ask");
    let (_, request) = card(&mut run);
    let fields = [
        ("db", "redis"),
        ("extra", "logs"),
        ("days", "7"),
        ("note", "n"),
    ]
    .map(|(name, value)| FieldAnswer {
        name: name.into(),
        values: vec![value.into()],
    })
    .into();
    answer(&mut run, request, ChatAnswer::Fields { fields });
    let events = finish(&mut run);
    assert!(format!("{events:?}").contains("redis"), "{events:?}");

    run.instruct("i3", "back: sleep 30");
    choose(&mut run, ChatChoice::AllowOnce);
    let events = finish(&mut run);
    let job = events.iter().rev().find_map(works).and_then(<[_]>::first);
    let work = job.unwrap_or_else(|| panic!("{events:?}")).id.clone();
    run.give(Input::Do(Command::EndWork { work }));
    let events = run.until(|event| works(event).is_some_and(<[_]>::is_empty));
    assert!(!noticed(&events), "{events:?}");

    run.instruct("i4", "slow: 30");
    let events = choose(&mut run, allow);
    let turn = events.iter().find_map(|event| match event {
        Event::TurnStarted { turn, .. } => Some(turn.clone()),
        _ => None,
    });
    let turn = turn.expect("a turn");
    until_line(&mut run, |line| line["type"] == "tool_execution_update");
    run.give(Input::Do(Command::Interrupt { turn }));
    let events = run.until(ended);
    assert_eq!(end_of(&events), &TurnEnd::Interrupted, "{events:?}");
    assert_eq!(run.end(), Some(0));
    drop(run);

    let again = Open {
        generation: 2,
        conversation: Some(Conversation {
            id: conversation.clone(),
            used: true,
        }),
        fresh: "01900000-0000-7000-8000-000000000002".into(),
        ..first
    };
    let (mut run, reopened, replaced) = start(&sandbox, again);
    assert_eq!((reopened, replaced), (conversation, false));
    let state = run.heard.iter().find(|line| line["command"] == "get_state");
    let count = state.and_then(|line| line["data"]["messageCount"].as_u64());
    assert!(count.is_some_and(|count| count > 0), "{state:?}");
    assert_eq!(run.end(), Some(0));
    assert_eq!(std::fs::read_to_string(&marker).expect("a marker"), "x\n");
}

#[test]
fn a_refused_command_does_not_run() {
    let sandbox = Sandbox::new();
    let (mut run, _, _) = start(&sandbox, open(&sandbox));
    run.instruct("i1", "run: echo x >> marker");
    choose(&mut run, ChatChoice::Refuse);
    finish(&mut run);
    assert_eq!(run.end(), Some(0));
    assert!(!sandbox.path("work").join("marker").exists());
}

/// What it does for one is in `words.rs`.
#[test]
fn the_words_are_said_in_the_lines_of_the_recorded_tool() {
    say_words(FAKE, Family::Omp, "omp/19.8.0");
}
