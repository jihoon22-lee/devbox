//! Opening, against the recorded traces and made-up lines.

mod failures;
mod lines;
mod tools;

use super::plain::Plain;
use super::replay::{ANTIGRAVITY, OPENCODE, Traced, replay, written};
use super::{Part, Session};
use crate::adapter::antigravity::Antigravity;
use crate::adapter::opencode::OpenCode;
use crate::adapter::registered::Registered;
use crate::adapter::tests::Contract;
use crate::adapter::*;
use crate::model::{ChatModel, ReportedPermission, ReportedSettings};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const WORK: &str = "/w";
const TOOLS: [&dyn Part; 2] = [&OpenCode, &Antigravity];

fn opening() -> Open {
    Open {
        generation: 1,
        folder: WORK.into(),
        client: "1.2.3".into(),
        ..Open::default()
    }
}

/// An `Open` that resumes the conversation `c1`.
fn resuming(used: bool) -> Open {
    Open {
        conversation: Some(Conversation {
            id: "c1".into(),
            used,
        }),
        ..opening()
    }
}

/// A conversation with a made-up tool: every write arrives, and the state goes through `save` and
/// `load` after every step.
pub(super) struct Talk {
    part: &'static dyn Part,
    session: Session,
    contract: Contract,
    pub(super) written: Vec<Value>,
    pub(super) events: Vec<Event>,
}

impl Talk {
    pub(super) fn start(part: &'static dyn Part, open: Open) -> Self {
        let mut talk = Self {
            part,
            session: Session::new(part, open),
            contract: Contract::default(),
            written: Vec::new(),
            events: Vec::new(),
        };
        talk.feed(Input::Started);
        talk
    }

    /// One step, and the `Wrote` of all it wrote. The step has the events and writes of those
    /// `Wrote`s.
    pub(super) fn feed(&mut self, input: Input<'_>) -> Step {
        let mut step = self.give(input);
        let mut at = 0;
        while let Some(id) = step.writes.get(at).map(|write| write.id) {
            at += 1;
            let after = self.give(Input::Wrote(id));
            assert!(after.process.is_none());
            step.events.extend(after.events);
            step.writes.extend(after.writes);
        }
        step
    }

    pub(super) fn check_complete(&self) {
        self.contract.finish().expect("a complete trace");
    }

    pub(super) fn saved(&self) -> String {
        self.session.save().state
    }

    /// One step, with nothing said of what it wrote.
    pub(super) fn give(&mut self, input: Input<'_>) -> Step {
        let step = self.session.step(input.clone());
        self.contract.see(&input, &step).expect("the contract");
        self.written.extend(written(&step));
        self.events.extend(step.events.clone());
        let saved = self.session.save();
        let loaded = Session::load(self.part, &saved).expect("loads");
        assert_eq!(loaded.wake(), self.session.wake());
        self.session = loaded;
        step
    }

    pub(super) fn wake(&self) -> Option<std::time::Duration> {
        self.session.wake()
    }

    pub(super) fn raw(&mut self, line: &[u8]) -> Step {
        self.feed(Input::Line {
            stream: Stream::Out,
            bytes: line,
        })
    }

    /// The state as it would be kept.
    pub(super) fn save(&self) -> String {
        self.session.save().state
    }

    pub(super) fn line(&mut self, line: &Value) -> Step {
        self.raw(line.to_string().as_bytes())
    }

    /// The method of the latest request.
    pub(super) fn asked(&self) -> &str {
        let request = self.request();
        request["method"].as_str().unwrap_or_default()
    }

    pub(super) fn request(&self) -> &Value {
        let mut requests = self.written.iter().rev();
        let request = requests.find(|line| !line["id"].is_null() && !line["method"].is_null());
        request.expect("a request")
    }

    /// The reply to the latest request.
    pub(super) fn reply(&mut self, result: Value) -> Step {
        let id = self.request()["id"].clone();
        self.line(&json!({"id": id, "result": result}))
    }

    pub(super) fn error(&mut self, code: i64, message: &str) -> Step {
        let id = self.request()["id"].clone();
        self.line(&json!({"id": id, "error": {"code": code, "message": message}}))
    }

    pub(super) fn methods(&self) -> Vec<&str> {
        let lines = self.written.iter();
        lines.filter_map(|line| line["method"].as_str()).collect()
    }

    pub(super) fn failure(&self) -> &OpenFailure {
        match self.events.as_slice() {
            [Event::OpenFailed(failure)] => failure,
            events => panic!("one OpenFailed: {events:?}"),
        }
    }
}

/// What a current tool of either kind says.
pub(super) fn initialized(version: Value) -> Value {
    json!({
        "protocolVersion": 1,
        "agentInfo": {"version": version},
        "agentCapabilities": {
            "promptCapabilities": {"image": true},
            "_meta": {"opencode/child-session-updates": true},
        },
        "_meta": {"steering": {"supported": true}},
    })
}

/// A tool that answered `initialize`.
pub(super) fn answered(part: &'static dyn Part, open: Open) -> Talk {
    let mut talk = Talk::start(part, open);
    talk.reply(initialized(json!("9.0.0")));
    talk
}

fn opened(conversation: &str, version: &str) -> Event {
    Event::Opened {
        conversation: conversation.into(),
        version: Some(version.into()),
        replaced: false,
    }
}

#[test]
fn every_recorded_opening_gives_its_events() {
    let failed = |failure| Event::OpenFailed(failure);
    let ended = || {
        failed(OpenFailure::Tool {
            message: String::new(),
        })
    };
    let rows: [(&Traced, &str, usize, Event); 10] = [
        (
            &OPENCODE,
            "01-start",
            4,
            opened("ses_d5d4174d1ffe7qH0Q18e72ZS52", "2.6.3"),
        ),
        (
            &OPENCODE,
            "07-resume",
            4,
            opened("ses_d5d39fc97ffeBdQ9DnQNB45RFS", "2.6.3"),
        ),
        (
            &OPENCODE,
            "08-restore-resume",
            4,
            opened("ses_d5d374fadffeLi7xq1Lhd69Eeh", "2.6.3"),
        ),
        (&OPENCODE, "07-bad-ids", 10, failed(OpenFailure::Gone)),
        (&OPENCODE, "11-concurrent-fresh-2", 3, ended()),
        (&ANTIGRAVITY, "01-start", 4, failed(OpenFailure::SignIn)),
        (
            &ANTIGRAVITY,
            "03-first-turn",
            4,
            opened("e71f7212-8e30-4988-8af5-abc178633ee8", "1.6.3"),
        ),
        (
            &ANTIGRAVITY,
            "07-resume",
            5,
            opened("33960447-ece1-458e-87bb-b3f2ddc0cd1b", "1.6.3"),
        ),
        (
            &ANTIGRAVITY,
            "08-restore-resume",
            4,
            opened("5d1c6edd-01f8-4188-8c0e-ef76d2f8b58e", "1.6.3"),
        ),
        (&ANTIGRAVITY, "07-bad-ids", 6, failed(OpenFailure::Gone)),
    ];
    for (traced, name, line, expected) in rows {
        let replay = replay(traced, name);
        let outcomes: Vec<(usize, &Event)> = replay
            .events
            .iter()
            .flat_map(|(line, events)| events.iter().map(move |event| (*line, event)))
            .filter(|(_, event)| {
                matches!(
                    event,
                    Event::Opened { .. } | Event::OpenFailed(_) | Event::Features(_)
                )
            })
            .collect();
        let mut wanted = vec![(line, &expected)];
        let features = Event::Features(traced.part.features());
        if matches!(expected, Event::Opened { .. }) {
            wanted.push((line, &features));
        }
        assert_eq!(outcomes, wanted, "{name}");
    }
}

#[test]
fn every_recorded_opening_reports_its_settings() {
    let reported =
        |model: &str, effort: &str, value: Option<&str>, detail: &str| ReportedSettings {
            model: Some(model.into()),
            effort: Some(effort.into()),
            permission: Some(ReportedPermission {
                value: value.map(str::to_owned),
                detail: detail.into(),
            }),
        };
    let mock = |effort: &str, detail: &str| reported("mock/m1", effort, None, detail);
    let neon = || reported("gemini-4-neon", "high", Some("default"), "Default");
    let rows: [(&Traced, &str, usize, ReportedSettings); 6] = [
        (&OPENCODE, "01-start", 4, mock("default", "Build")),
        (&OPENCODE, "07-resume", 4, mock("default", "Build")),
        (&OPENCODE, "08-restore-resume", 4, mock("low", "Plan")),
        (&ANTIGRAVITY, "03-first-turn", 4, neon()),
        (&ANTIGRAVITY, "07-resume", 5, neon()),
        (&ANTIGRAVITY, "08-restore-resume", 4, neon()),
    ];
    for (traced, name, line, expected) in rows {
        let replay = replay(traced, name);
        let events = &replay.events[&line];
        let at = |wanted: fn(&Event) -> bool| events.iter().position(wanted);
        let models = at(|event| matches!(event, Event::Models(_)));
        let opened = at(|event| matches!(event, Event::Opened { .. }));
        assert!(models.is_some() && models < opened, "{name}");
        assert_eq!(
            events[opened.unwrap_or(0) + 1],
            Event::Reported(expected),
            "{name}"
        );
    }

    let models = |traced, name| {
        let replay = replay(traced, name);
        let mut told = replay
            .events
            .values()
            .flatten()
            .filter_map(|event| match event {
                Event::Models(models) => Some(models.clone()),
                _ => None,
            });
        let models = told.next().expect("models");
        assert_eq!(told.next(), None, "{name}");
        models
    };
    let model = |value: &str, label: &str, efforts: &[&str], is_default| ChatModel {
        value: value.into(),
        label: label.into(),
        efforts: efforts.iter().map(|effort| (*effort).into()).collect(),
        default_effort: None,
        is_default,
    };
    let start = models(&OPENCODE, "01-start");
    assert_eq!(start.len(), 13);
    let first = model("mock/m1", "Mock / Mock One", &["low", "high"], true);
    assert_eq!(start[0], first);
    assert_eq!(start[1], model("mock/m2", "Mock / Mock Two", &[], false));
    let resumed = models(&OPENCODE, "07-resume");
    assert_eq!(resumed.len(), 13);
    assert!(resumed.iter().all(|model| !model.is_default));
    let turn = models(&ANTIGRAVITY, "03-first-turn");
    assert_eq!(turn.len(), 8);
    let efforts = ["low", "medium", "high", "xhigh"];
    assert_eq!(
        turn[0],
        model("gemini-4-neon", "Gemini 4 Neon", &efforts, true)
    );
    let carbon = model("gemini-4-carbon", "Gemini 4 Carbon", &efforts[..3], false);
    assert_eq!(turn[1], carbon);
}

#[test]
fn every_trace_keeps_the_contract() {
    for traced in [&OPENCODE, &ANTIGRAVITY] {
        for name in traced.names() {
            // The replay panics on the first step that breaks it.
            let replay = replay(traced, &name);
            assert!(!replay.writes.is_empty(), "{name}");
        }
    }
}

#[test]
fn the_first_line_says_what_devbox_can_do() {
    let elicitation = json!({"form": {}});
    let parts: [(&'static dyn Part, Value); 3] = [
        (&Plain, json!({"elicitation": elicitation, "subagents": {}})),
        (
            &Antigravity,
            json!({"elicitation": elicitation, "subagents": {}}),
        ),
        (
            &OpenCode,
            json!({
                "elicitation": elicitation,
                "subagents": {},
                "session": {"compaction": {}},
                "_meta": {"opencode/child-session-updates": true},
            }),
        ),
    ];
    for (part, capabilities) in parts {
        let talk = Talk::start(part, opening());
        let first = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": 1,
                "clientCapabilities": capabilities,
                "clientInfo": {"name": "devbox", "title": "Devbox", "version": "1.2.3"},
            },
        });
        assert_eq!(talk.written, [first]);
    }
}

#[test]
fn only_known_fields_are_written() {
    fn fields(line: &Value) -> Option<(String, BTreeSet<String>)> {
        let method = line["method"].as_str()?.to_owned();
        let params = line["params"].as_object()?;
        Some((method, params.keys().cloned().collect()))
    }
    for (traced, part) in [(&OPENCODE, TOOLS[0]), (&ANTIGRAVITY, TOOLS[1])] {
        let mut known: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for name in traced.names() {
            let lines = traced.lines(&name);
            let out = lines.iter().filter(|line| line["dir"] == "out");
            for (method, names) in out.filter_map(|line| fields(&line["msg"])) {
                known.entry(method).or_default().extend(names);
            }
        }
        let fresh = answered(part, opening());
        let mut resumed = answered(part, resuming(true));
        if resumed.asked() == "session/list" {
            resumed.reply(json!({"sessions": []}));
        }
        let mut chosen = opening();
        chosen.settings.model = Some("b".into());
        let mut set = answered(part, chosen);
        let option = json!({
            "id": "model",
            "category": "model",
            "currentValue": "a",
            "options": [{"value": "a"}, {"value": "b"}],
        });
        set.reply(json!({"sessionId": "n1", "configOptions": [option]}));
        assert_eq!(set.asked(), "session/set_config_option");
        let lines = [&fresh, &resumed, &set].into_iter();
        let lines = lines.flat_map(|talk| &talk.written);
        let mut seen = BTreeSet::new();
        for (method, names) in lines.filter_map(fields) {
            let known = known.get(&method);
            assert!(
                known.is_some_and(|known| names.is_subset(known)),
                "{method} {names:?}"
            );
            seen.insert(method);
        }
        let listed = usize::from(part.lists_first());
        assert_eq!(seen.len(), 4 + listed, "{seen:?}");
    }
}

#[test]
fn a_tool_that_does_not_announce_images_takes_none() {
    let image = |takes: Value| json!({"promptCapabilities": {"image": takes}});
    let rows: [(&'static dyn Part, Value, bool); 6] = [
        (&Registered, image(json!(true)), true),
        (&Registered, image(json!(false)), false),
        (&Registered, image(json!("yes")), false),
        (&Registered, json!({"promptCapabilities": {}}), false),
        (&Registered, json!({}), false),
        (&OpenCode, json!({}), false),
    ];
    for (part, abilities, takes) in rows {
        let mut talk = Talk::start(part, opening());
        let mut told = initialized(json!("9.0.0"));
        told["agentCapabilities"] = abilities.clone();
        talk.reply(told);
        talk.reply(json!({"sessionId": "n1"}));
        let features = talk.events.iter().find_map(|event| match event {
            Event::Features(features) => Some(*features),
            _ => None,
        });
        let features = features.unwrap_or(part.features());
        assert_eq!(features.images, takes, "{abilities}");
    }
}

#[test]
fn a_third_tool_opens_without_a_change() {
    let less = Event::Features(ChatFeatures {
        steer: false,
        compact: true,
        slash_text: true,
        stops_subagents: false,
        work: false,
        images: true,
    });
    for (open, method, conversation) in [
        (opening(), "session/new", "n1"),
        (resuming(true), "session/resume", "c1"),
    ] {
        let mut talk = Talk::start(&Plain, open);
        // Features are not told before the tool is open.
        assert_eq!(
            talk.reply(initialized(json!("0.0.1"))).events,
            [] as [Event; 0]
        );
        assert_eq!(talk.asked(), method);
        let step = talk.reply(json!({ "sessionId": conversation }));
        let reported = Event::Reported(ReportedSettings {
            permission: Some(ReportedPermission::default()),
            ..ReportedSettings::default()
        });
        assert_eq!(
            step.events,
            [opened(conversation, "0.0.1"), reported, less.clone()]
        );
        // Nothing more is told.
        let close = talk.feed(Input::Close);
        assert_eq!(close.process, Some(ProcessStep::CloseInput));
        assert_eq!(close.events, [] as [Event; 0]);
    }
}
