//! Opening: the lines sent and what makes it fail. The rights are in `rights.rs`.

mod rights;

use super::replay::written;
use super::{Codex, codex_version};
use crate::adapter::tests::Contract;
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::PathBuf;

/// An adapter given its replies by method, held to the contract at every step.
pub(super) struct Drive {
    pub adapter: Box<dyn Adapter>,
    contract: Contract,
    /// Everything written, in order.
    pub sent: Vec<Value>,
    pub events: Vec<Event>,
    /// Write ids not yet confirmed.
    unconfirmed: VecDeque<u64>,
}

pub(super) fn open_of(folder: &str) -> Open {
    Open {
        generation: 1,
        folder: PathBuf::from(folder),
        conversation: None,
        fresh: "f-1".into(),
        settings: ChosenSettings::default(),
        reported: ReportedSettings::default(),
        tokens: None,
        trust: FolderSettings::NotAsked,
        shown: Vec::new(),
        unsettled: Vec::new(),
        client: "1.2.3".into(),
    }
}

impl Drive {
    pub fn new(open: Open) -> Self {
        let mut drive = Self {
            adapter: Codex.open(open),
            contract: Contract::default(),
            sent: Vec::new(),
            events: Vec::new(),
            unconfirmed: VecDeque::new(),
        };
        drive.input(Input::Started);
        drive
    }

    /// One step, held to the contract and the schema; its writes stay unconfirmed.
    pub fn unconfirmed(&mut self, input: Input<'_>) -> Step {
        let step = self.adapter.step(input.clone());
        self.contract.see(&input, &step).expect("the contract");
        self.sent.extend(written(&step));
        self.events.extend(step.events.clone());
        step
    }

    /// The step's events; its writes are confirmed.
    pub fn input(&mut self, input: Input<'_>) -> Step {
        let step = self.unconfirmed(input.clone());
        self.unconfirmed
            .extend(step.writes.iter().map(|write| write.id));
        if !matches!(input, Input::Wrote(_) | Input::NotWritten(_)) {
            while let Some(id) = self.unconfirmed.pop_front() {
                let done = self.adapter.step(Input::Wrote(id));
                self.contract
                    .see(&Input::Wrote(id), &done)
                    .expect("the contract");
            }
        }
        step
    }

    pub fn line(&mut self, line: &Value) -> Step {
        let bytes = line.to_string().into_bytes();
        self.input(Input::Line {
            stream: Stream::Out,
            bytes: &bytes,
        })
    }

    pub fn command(&mut self, command: Command) -> Step {
        self.input(Input::Do(command))
    }

    /// The last request of `method`.
    pub fn asked(&self, method: &str) -> &Value {
        let found = self.sent.iter().rev().find(|line| line["method"] == method);
        found.unwrap_or_else(|| panic!("no {method} in {:?}", self.sent))
    }

    pub fn reply(&mut self, method: &str, result: Value) -> Step {
        let id = self.asked(method)["id"].clone();
        self.line(&json!({"id": id, "result": result}))
    }

    pub fn error(&mut self, method: &str, message: &str) -> Step {
        let id = self.asked(method)["id"].clone();
        self.line(&json!({"id": id, "error": {"code": -32600, "message": message}}))
    }

    /// Up to the request for a thread.
    pub fn configured(open: Open, layers: Value) -> Self {
        let mut drive = Self::new(open);
        drive.reply("initialize", json!({"userAgent": "devbox/0.180.0 (x)"}));
        drive.reply(
            "account/read",
            json!({"account": null, "requiresOpenaiAuth": false}),
        );
        drive.reply(
            "model/list",
            json!({"data": [
                {"model": "gpt-a", "isDefault": false, "defaultReasoningEffort": "high"},
                {"model": "gpt-d", "isDefault": true, "defaultReasoningEffort": "medium"},
            ]}),
        );
        drive.reply("config/read", json!({"layers": layers}));
        drive
    }

    pub fn thread_request(&self) -> &Value {
        let found = self
            .sent
            .iter()
            .find(|line| line["method"] == "thread/start" || line["method"] == "thread/resume");
        found.expect("a thread request")
    }

    pub fn failure(&self) -> Option<&OpenFailure> {
        self.events.iter().find_map(|event| match event {
            Event::OpenFailed(failure) => Some(failure),
            _ => None,
        })
    }

    /// The reply to the thread request that gives what was asked, with `change` made to it.
    pub fn answer(&mut self, change: impl FnOnce(&mut Value)) -> Step {
        let request = self.thread_request().clone();
        let params = &request["params"];
        let mut result = json!({
            "thread": {"id": params["threadId"].as_str().unwrap_or("t-1")},
            "model": params["model"].as_str().unwrap_or("gpt-d"),
            "reasoningEffort": params["config"]["model_reasoning_effort"],
            "approvalPolicy": params["approvalPolicy"],
            "approvalsReviewer": params["approvalsReviewer"],
            "activePermissionProfile": null,
        });
        let write = &params["config"]["sandbox_workspace_write"];
        result["sandbox"] = match params["sandbox"].as_str() {
            Some("read-only") => json!({"type": "readOnly", "networkAccess": false}),
            Some("danger-full-access") => json!({"type": "dangerFullAccess"}),
            _ => json!({
                "type": "workspaceWrite",
                "writableRoots": write["writable_roots"],
                "networkAccess": write["network_access"],
            }),
        };
        if let Some(profile) = params["permissions"].as_str() {
            result["activePermissionProfile"] = json!({"id": profile});
        }
        change(&mut result);
        let method = request["method"].as_str().expect("a method").to_owned();
        self.reply(&method, result)
    }

    /// A thread that is open.
    pub fn opened(open: Open) -> Self {
        let mut drive = Self::configured(open, json!([]));
        drive.answer(|_| {});
        drive
    }
}

pub(super) fn user_layer(config: Value) -> Value {
    json!({"name": {"type": "user", "file": "/h/.codex/config.toml"}, "config": config})
}

#[test]
fn a_new_conversation_sends_these_lines() {
    let mut drive = Drive::configured(open_of("/w"), json!([]));
    let expected = [
        json!({"id": 1, "method": "initialize", "params": {
            "clientInfo": {"name": "devbox", "title": "Devbox", "version": "1.2.3"},
            "capabilities": {"experimentalApi": true, "requestAttestation": false},
        }}),
        json!({"method": "initialized"}),
        json!({"id": 2, "method": "account/read", "params": {"refreshToken": false}}),
        json!({"id": 3, "method": "model/list", "params": {}}),
        json!({"id": 4, "method": "config/read", "params": {"cwd": "/w", "includeLayers": true}}),
        json!({"id": 5, "method": "skills/list", "params": {"cwds": ["/w"]}}),
        json!({"id": 6, "method": "thread/start", "params": {
            "cwd": "/w",
            "approvalPolicy": "on-request",
            "approvalsReviewer": "user",
            "sandbox": "workspace-write",
            "config": {
                "projects": {"/w": {"trust_level": "untrusted"}, "/": {"trust_level": "untrusted"}},
                "sandbox_workspace_write": {
                    "writable_roots": [], "network_access": false,
                    "exclude_tmpdir_env_var": false, "exclude_slash_tmp": false,
                },
            },
        }}),
    ];
    assert_eq!(drive.sent, expected);

    let step = drive.answer(|_| {});
    assert_eq!(
        step.events,
        [
            Event::Opened {
                conversation: "t-1".into(),
                version: Some("0.180.0".into()),
                replaced: false,
            },
            Event::Reported(ReportedSettings {
                model: Some("gpt-d".into()),
                effort: Some("medium".into()),
                permission: Some(ReportedPermission {
                    value: Some("workspace".into()),
                    detail: "on-request · workspaceWrite".into(),
                }),
            }),
        ]
    );
}

#[test]
fn the_thread_waits_for_the_three_replies_but_not_for_the_skills() {
    let mut drive = Drive::new(open_of("/w"));
    drive.reply("initialize", json!({"userAgent": "devbox/0.180.0 (x)"}));
    drive.reply("config/read", json!({"layers": []}));
    drive.reply("model/list", json!({"data": []}));
    assert!(
        drive
            .sent
            .iter()
            .all(|line| line["method"] != "thread/start")
    );
    let step = drive.reply(
        "account/read",
        json!({"account": {}, "requiresOpenaiAuth": true}),
    );
    assert_eq!(step.writes.len(), 1);
    drive.asked("thread/start");
}

#[test]
fn a_stored_conversation_is_resumed_with_the_model_it_would_start_with() {
    let resume = |settings: ChosenSettings, layers: Value| {
        let mut open = open_of("/w");
        open.conversation = Some(Conversation {
            id: "t-9".into(),
            used: true,
        });
        open.settings = settings;
        let drive = Drive::configured(open, layers);
        assert_eq!(drive.thread_request()["method"], "thread/resume");
        drive.thread_request()["params"].clone()
    };
    let usual = resume(ChosenSettings::default(), json!([]));
    assert_eq!(usual["threadId"], "t-9");
    assert_eq!(usual["excludeTurns"], true);
    assert_eq!(usual["cwd"], "/w");
    assert_eq!(usual["model"], "gpt-d");
    assert_eq!(usual["config"]["model_reasoning_effort"], "medium");

    let layers = json!([user_layer(json!({"model": "gpt-a"}))]);
    let users = resume(ChosenSettings::default(), layers.clone());
    assert_eq!(users["model"], "gpt-a");
    assert_eq!(users["config"]["model_reasoning_effort"], "high");

    let chosen = ChosenSettings {
        model: Some("gpt-x".into()),
        effort: Some("low".into()),
        permission: None,
    };
    let picked = resume(chosen.clone(), layers);
    assert_eq!(picked["model"], "gpt-x");
    assert_eq!(picked["config"]["model_reasoning_effort"], "low");

    // A new conversation carries only what was chosen.
    let mut open = open_of("/w");
    open.settings = chosen;
    let layers = json!([user_layer(
        json!({"model": "gpt-a", "model_reasoning_effort": "high"})
    )]);
    let params = Drive::configured(open, layers.clone()).thread_request()["params"].clone();
    assert_eq!(params["model"], "gpt-x");
    assert_eq!(params["config"]["model_reasoning_effort"], "low");
    let params = Drive::configured(open_of("/w"), layers).thread_request()["params"].clone();
    assert!(params.get("model").is_none());
    assert!(params["config"].get("model_reasoning_effort").is_none());
}

#[test]
fn another_conversation_than_the_asked_one_is_refused() {
    let mut open = open_of("/w");
    open.conversation = Some(Conversation {
        id: "t-9".into(),
        used: true,
    });
    let mut drive = Drive::configured(open, json!([]));
    drive.answer(|result| result["thread"]["id"] = json!("t-other"));
    assert_eq!(drive.failure(), Some(&OpenFailure::OtherConversation));
}

#[test]
fn an_old_version_is_refused_and_an_unreadable_one_passes() {
    let mut drive = Drive::new(open_of("/w"));
    drive.reply("initialize", json!({"userAgent": "devbox/0.179.9 (x)"}));
    let version = "0.179.9".into();
    assert_eq!(drive.failure(), Some(&OpenFailure::TooOld { version }));
    assert_eq!(drive.sent.len(), 1);

    for agent in ["devbox/next (x)", "something else"] {
        let mut drive = Drive::new(open_of("/w"));
        drive.reply("initialize", json!({"userAgent": agent}));
        assert_eq!(drive.failure(), None);
        drive.asked("account/read");
    }
    assert_eq!(
        codex_version("devbox/0.180.0 (x) y"),
        Some("0.180.0".into())
    );
    assert_eq!(codex_version("devbox/next"), None);
    assert_eq!(older("0.179.9", "0.180.0"), Some(true));
    assert_eq!(older("0.180.0", "0.180.0"), Some(false));
    assert_eq!(older("1.0.0", "0.180.0"), Some(false));
    assert_eq!(older("0.1000.0", "0.180.0"), Some(false));
    assert_eq!(older("0.180", "0.180.0"), None);
}

#[test]
fn a_missing_sign_in_fails_the_opening() {
    let mut drive = Drive::new(open_of("/w"));
    drive.reply("initialize", json!({"userAgent": "devbox/0.180.0 (x)"}));
    drive.reply(
        "account/read",
        json!({"account": null, "requiresOpenaiAuth": true}),
    );
    assert_eq!(drive.failure(), Some(&OpenFailure::SignIn));
    // A later reply starts nothing and fails nothing again.
    drive.reply("model/list", json!({"data": []}));
    drive.error("config/read", "late");
    assert_eq!(drive.events.len(), 1);
}

#[test]
fn the_tools_errors_fail_the_opening_with_its_words() {
    let tool = |message: &str| OpenFailure::Tool {
        message: message.into(),
    };
    // `T:01-protocol-errors` and the legacy `profile` setting.
    let profile = "legacy profile = \"x\" config is no longer supported; use --profile x with \
                   x.config.toml instead";
    let table = [
        ("initialize", "Already initialized"),
        ("account/read", "Not initialized"),
        ("model/list", "Not initialized"),
        ("config/read", profile),
    ];
    for (method, message) in table {
        let mut drive = Drive::new(open_of("/w"));
        if method != "initialize" {
            drive.reply("initialize", json!({"userAgent": "devbox/0.180.0 (x)"}));
        }
        drive.error(method, message);
        assert_eq!(drive.failure(), Some(&tool(message)), "{method}");
    }
    let message = "thread/start.dynamicTools requires experimentalApi capability";
    let mut drive = Drive::configured(open_of("/w"), json!([]));
    drive.error("thread/start", message);
    assert_eq!(drive.failure(), Some(&tool(message)));

    // The list of skills is not needed to open.
    let mut drive = Drive::configured(open_of("/w"), json!([]));
    drive.error("skills/list", "no");
    drive.answer(|_| {});
    assert_eq!(drive.failure(), None);
}

#[test]
fn a_tool_that_ends_before_it_opens_says_why_on_standard_error() {
    let err = |drive: &mut Drive, bytes: &[u8]| {
        drive.input(Input::Line {
            stream: Stream::Err,
            bytes,
        });
    };
    let mut drive = Drive::new(open_of("/w"));
    err(&mut drive, &[b'x'; 5000]);
    err(&mut drive, b"Error: \x1b[31mbad config\x1b[0m");
    drive.input(Input::Ended {
        code: Some(1),
        signal: None,
    });
    let Some(OpenFailure::Tool { message }) = drive.failure() else {
        panic!("{:?}", drive.events);
    };
    assert!(message.len() <= 4096 && message.ends_with("\nError: bad config"));

    let mut drive = Drive::opened(open_of("/w"));
    err(&mut drive, b"dropped");
    let saved = drive.adapter.save();
    assert!(!saved.state.contains("dropped"));
    let step = drive.input(Input::Ended {
        code: Some(0),
        signal: None,
    });
    assert!(step.events.is_empty());
}

#[test]
fn a_request_of_the_server_is_answered_with_an_error() {
    let mut drive = Drive::opened(open_of("/w"));
    for id in [json!(0), json!("a")] {
        let step = drive.line(&json!({"id": id, "method": "item/tool/call", "params": {}}));
        assert!(step.events.is_empty());
        assert_eq!(step.writes.len(), 1);
        let sent = drive.sent.last().expect("a reply");
        assert_eq!(sent["id"], id);
        assert_eq!(sent["error"]["code"], -32601);
    }
}

#[test]
fn a_protocol_line_that_does_not_arrive_is_written_once_more() {
    let mut drive = Drive::new(open_of("/w"));
    let step = drive.unconfirmed(Input::Line {
        stream: Stream::Out,
        bytes: br#"{"id":1,"result":{"userAgent":"devbox/0.180.0"}}"#,
    });
    let first = &step.writes[0];
    let again = drive.unconfirmed(Input::NotWritten(first.id));
    assert_eq!(again.writes[0].bytes, first.bytes);
    assert!(again.events.is_empty());
}

#[test]
fn what_the_daemon_knows_of_codex_before_it_runs() {
    assert_eq!(serde_json::to_value(Family::Codex).expect("JSON"), "codex");
    let codex = tool(Family::Codex);
    assert_eq!(codex.arguments(&open_of("/w")), ["app-server"]);
    assert_eq!(
        codex.features(),
        ChatFeatures {
            steer: true,
            compact: true,
            slash_text: false,
            work: true,
        }
    );
}

#[test]
fn a_warning_that_comes_before_the_resumed_thread_is_shown() {
    let mut open = open_of("/w");
    open.conversation = Some(Conversation {
        id: "t-9".into(),
        used: true,
    });
    let mut drive = Drive::configured(open, json!([]));
    let line = |method: &str, thread: &str| {
        json!({"method": method, "params": {"threadId": thread,
            "message": format!("{method} of {thread}"), "turn": {"id": "u-1"}}})
    };
    assert!(drive.line(&line("warning", "t-other")).events.is_empty());
    assert!(drive.line(&line("turn/started", "t-9")).events.is_empty());
    let step = drive.line(&line("warning", "t-9"));
    assert!(matches!(
        &step.events[..],
        [Event::Item(update)] if matches!(
            &update.body,
            ChatItemBody::Notice { text, .. } if text == "warning of t-9"
        )
    ));
    drive.answer(|_| {});
    assert_eq!(drive.failure(), None);
}

#[test]
fn a_resume_sends_these_lines_in_this_order() {
    let mut open = open_of("/w");
    open.conversation = Some(Conversation {
        id: "t-9".into(),
        used: true,
    });
    let drive = Drive::configured(open, json!([]));
    let sent: Vec<(Option<u64>, &str)> = drive
        .sent
        .iter()
        .map(|line| {
            (
                line["id"].as_u64(),
                line["method"].as_str().expect("a method"),
            )
        })
        .collect();
    assert_eq!(
        sent,
        [
            (Some(1), "initialize"),
            (None, "initialized"),
            (Some(2), "account/read"),
            (Some(3), "model/list"),
            (Some(4), "config/read"),
            (Some(5), "skills/list"),
            (Some(6), "thread/resume"),
        ]
    );
}

#[test]
fn a_saved_state_without_a_later_field_still_loads() {
    let mut drive = Drive::opened(open_of("/w"));
    drive.command(Command::Instruct {
        id: "i-1".into(),
        content: ChatContent::Text { text: "hi".into() },
        settings: ChosenSettings::default(),
    });
    let saved = drive.adapter.save();
    let state: Value = serde_json::from_str(&saved.state).expect("JSON");
    // Enums with values are tagged, so that a later variant or field can be told apart.
    assert_eq!(
        state["rights"]["access"],
        json!({"type": "mode", "value": "workspace-write"})
    );
    assert_eq!(state["pending"]["7"]["type"], "turn");

    let loads = |state: &Value| {
        Codex
            .load(&Saved {
                version: saved.version,
                state: state.to_string(),
            })
            .is_some()
    };
    let at = [
        "",
        "/rights",
        "/config",
        "/config/workspace",
        "/models/0",
        "/pending/7",
    ];
    for pointer in at {
        let object = state.pointer(pointer).expect("there").as_object();
        for key in object.expect("an object").keys() {
            if key == "open" || key == "type" {
                continue;
            }
            let mut without = state.clone();
            let object = without.pointer_mut(pointer).expect("there");
            object.as_object_mut().expect("an object").remove(key);
            assert!(loads(&without), "{pointer}/{key}");
        }
    }
}

#[test]
fn a_config_reply_without_its_layers_is_not_read_as_none() {
    for reply in [json!({}), json!({"layers": null}), json!({"config": {}})] {
        let mut drive = Drive::new(open_of("/w"));
        drive.reply("initialize", json!({"userAgent": "devbox/0.180.0 (x)"}));
        drive.reply(
            "account/read",
            json!({"account": {}, "requiresOpenaiAuth": true}),
        );
        drive.reply("model/list", json!({"data": []}));
        drive.reply("config/read", reply.clone());
        let message = "Codex의 답을 읽지 못했습니다.".into();
        assert_eq!(
            drive.failure(),
            Some(&OpenFailure::Tool { message }),
            "{reply}"
        );
    }
}
