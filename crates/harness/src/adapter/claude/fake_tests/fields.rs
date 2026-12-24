//! The lines of the fake against the recorded ones, kind by kind.

use super::run::{Folders, Launch, Run};
use crate::adapter::claude::replay::{trace, traces_folder};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// The inside of these is named by whoever fills them.
const FREE: [&str; 7] = [
    "input",
    "tool_input",
    "answers",
    "effective",
    "settings",
    "modelUsage",
    "model_usage_since_last_result",
];

const LINE: &[&str] = &["response.request_id"];
const R: &str = "response.response";
const SESSION: &str = "session_id";
const BELOW: &str = "parent_tool_use_id";

/// The kinds of the fake, and what the adapter reads of each.
fn table() -> Vec<(&'static str, Vec<String>)> {
    let words = |words: &[&str]| words.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
    let under = |prefix: &str, names: &[&str]| {
        names
            .iter()
            .map(|name| format!("{prefix}.{name}"))
            .collect::<Vec<_>>()
    };
    let control = |more: Vec<String>| [words(LINE), more].concat();
    let initialize = [
        words(&["response.pending_permission_requests"]),
        under(
            R,
            &[
                "claude_code_version",
                "current_permission_mode",
                "session_state",
                "models[].value",
                "models[].displayName",
                "models[].resolvedModel",
                "models[].supportedEffortLevels",
                "commands[].name",
                "commands[].description",
                "account.tokenSource",
                "account.apiProvider",
                "work_in_flight.background_tasks",
                "work_in_flight.session_cron_list",
            ],
        ),
    ]
    .concat();
    let named = |more: &[&str]| [words(&[SESSION]), words(more)].concat();
    let system = |more: &[&str]| named(more);
    let part = |more: &[&str]| [named(&[BELOW]), words(more)].concat();
    let said = |more: &[&str]| part(&[&["uuid", "message.model"], more].concat());
    let call = |more: &[&str]| {
        part(
            &[
                &[
                    "uuid",
                    "message.content[].tool_use_id",
                    "message.content[].content",
                    "tool_result_meta[].id",
                ],
                more,
            ]
            .concat(),
        )
    };
    let result = |more: &[&str]| named(&[&["is_error"], more].concat());
    vec![
        ("control_response/initialize", control(initialize)),
        (
            "control_response/get_settings",
            control(under(
                R,
                &["applied.model", "applied.effort", "effective", "sources"],
            )),
        ),
        ("control_response/set_model", control(under(R, &["model"]))),
        (
            "control_response/set_permission_mode",
            control(under(R, &["mode"])),
        ),
        (
            "control_response/get_context_usage",
            control(under(R, &["totalTokens", "maxTokens"])),
        ),
        ("control_response/interrupt", control(Vec::new())),
        ("control_response/apply_flag_settings", control(Vec::new())),
        (
            "control_response/error",
            control(words(&["response.error"])),
        ),
        (
            "control_request/can_use_tool",
            words(&[
                "request_id",
                "request.tool_name",
                "request.input",
                "request.tool_use_id",
            ]),
        ),
        ("control_cancel_request", words(&["request_id"])),
        ("command_lifecycle", named(&["command_uuid", "state"])),
        (
            "system/init",
            system(&["model", "permissionMode", "claude_code_version"]),
        ),
        ("system/status", system(&["status"])),
        (
            "system/api_retry",
            system(&["attempt", "max_retries", "error_status", "error"]),
        ),
        ("system/compact_boundary", system(&["compact_metadata"])),
        ("system/background_tasks_changed", system(&["tasks"])),
        (
            "system/task_started",
            system(&["task_id", "tool_use_id", "description"]),
        ),
        ("system/task_updated", system(&["task_id"])),
        (
            "system/task_notification",
            system(&["task_id", "tool_use_id", "status", "summary"]),
        ),
        ("stream_event/message_start", part(&["event.message.id"])),
        ("stream_event/message_delta", part(&[])),
        ("stream_event/message_stop", part(&[])),
        (
            "stream_event/content_block_start/text",
            part(&["event.index", "event.content_block.type"]),
        ),
        (
            "stream_event/content_block_start/tool_use",
            part(&["event.index", "event.content_block.type"]),
        ),
        (
            "stream_event/content_block_delta/text_delta",
            part(&["event.index", "event.delta.text"]),
        ),
        (
            "stream_event/content_block_delta/input_json_delta",
            part(&["event.index"]),
        ),
        ("stream_event/content_block_stop", part(&["event.index"])),
        (
            "assistant/text",
            said(&["message.content[].text", "message.id"]),
        ),
        (
            "assistant/tool_use",
            said(&[
                "message.content[].id",
                "message.content[].name",
                "message.content[].input",
                "message.id",
            ]),
        ),
        (
            "assistant/text/synthetic",
            said(&["message.content[].text"]),
        ),
        ("user/tool_result", call(&["tool_use_result"])),
        ("user/tool_result/below", call(&[])),
        ("user/text", part(&[])),
        ("user/string", part(&[])),
        (
            "result/success",
            result(&["result", "model_usage_since_last_result"]),
        ),
        ("result/error_during_execution", result(&["errors"])),
    ]
}

/// `asked` is the subtype of the control message a `control_response` answers.
fn kind(line: &Value, asked: &str) -> String {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let of = text(&line["type"]);
    match of.as_str() {
        "control_response" if line["response"]["subtype"] == "success" => format!("{of}/{asked}"),
        "control_response" => format!("{of}/error"),
        "control_request" => format!("{of}/{}", text(&line["request"]["subtype"])),
        "system" | "result" => format!("{of}/{}", text(&line["subtype"])),
        "stream_event" => {
            let event = &line["event"];
            let inner = if event["content_block"].is_object() {
                &event["content_block"]
            } else {
                &event["delta"]
            };
            let part = [of, text(&event["type"]), text(&inner["type"])];
            part.join("/").trim_end_matches('/').to_owned()
        }
        "assistant" | "user" => {
            let content = &line["message"]["content"];
            let mut what = match content.get(0) {
                Some(block) => text(&block["type"]),
                None => "string".to_owned(),
            };
            if line["message"]["model"] == "<synthetic>" {
                what.push_str("/synthetic");
            }
            if what == "tool_result" && line["parent_tool_use_id"].is_string() {
                what.push_str("/below");
            }
            format!("{of}/{what}")
        }
        _ => of,
    }
}

/// The names of the fields, all the way down; the elements of a list count together.
fn paths(value: &Value, at: &str, found: &mut BTreeSet<String>) {
    match value {
        Value::Object(fields) => {
            for (name, field) in fields {
                let path = if at.is_empty() {
                    name.clone()
                } else {
                    format!("{at}.{name}")
                };
                found.insert(path.clone());
                if !FREE.contains(&name.as_str()) {
                    paths(field, &path, found);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                paths(item, &format!("{at}[]"), found);
            }
        }
        _ => {}
    }
}

/// Of each kind: the names any line has, and the names every line has.
#[derive(Default)]
struct Kinds(BTreeMap<String, (BTreeSet<String>, BTreeSet<String>)>);

impl Kinds {
    fn add(&mut self, kind: String, line: &Value) {
        let mut found = BTreeSet::new();
        paths(line, "", &mut found);
        match self.0.get_mut(&kind) {
            Some((any, every)) => {
                any.extend(found.iter().cloned());
                every.retain(|path| found.contains(path));
            }
            None => {
                self.0.insert(kind, (found.clone(), found));
            }
        }
    }
}

/// The subtype of each control message of `sent`, by its id.
fn asked(sent: impl IntoIterator<Item = Value>) -> BTreeMap<String, String> {
    sent.into_iter()
        .filter(|line| line["type"] == "control_request")
        .filter_map(|line| {
            let id = line["request_id"].as_str()?.to_owned();
            Some((id, line["request"]["subtype"].as_str()?.to_owned()))
        })
        .collect()
}

fn asked_of<'a>(line: &Value, asked: &'a BTreeMap<String, String>) -> &'a str {
    let id = line["response"]["request_id"].as_str().unwrap_or_default();
    asked.get(id).map_or("", String::as_str)
}

fn recorded() -> Kinds {
    let mut kinds = Kinds::default();
    for entry in std::fs::read_dir(traces_folder()).expect("traces") {
        let path = entry.expect("a trace").path();
        if path
            .extension()
            .is_none_or(|extension| extension != "jsonl")
        {
            continue;
        }
        let name = path.file_stem().and_then(|name| name.to_str());
        let lines = trace(name.expect("a name"));
        let ours = lines.iter().filter(|line| line["dir"] == "out");
        let asked = asked(ours.map(|line| line["msg"].clone()));
        for line in lines.iter().filter(|line| line["dir"] == "in") {
            let line = &line["msg"];
            if line["type"].is_string() {
                kinds.add(kind(line, asked_of(line, &asked)), line);
            }
        }
    }
    kinds
}

fn set(run: &mut Run, key: SettingKey, value: &str) {
    let value = Some(value.to_owned());
    run.give(Input::Do(Command::Set { key, value }));
}

fn settled(event: &Event) -> bool {
    matches!(event, Event::Reported(_) | Event::SettingRefused { .. })
}

/// One conversation in which the fake writes every kind of line it has.
fn everything() -> Run {
    let folders = Folders::new(json!({}));
    let mut run = Run::start(&folders, Launch::permission("plan"));
    run.opened();
    run.give(Input::Do(Command::Compact));
    run.until(|event| matches!(event, Event::CompactFailed { .. }));
    run.say("plan");
    let (card, _, _) = run.request();
    run.choose(&card, ChatChoice::AllowOnce);
    run.ended();
    run.say("fail: 401");
    run.ended();
    run.give(Input::Do(Command::Compact));
    run.ended();
    let sets = [
        (SettingKey::Model, "sonnet"),
        (SettingKey::Effort, "low"),
        (SettingKey::Permission, "acceptEdits"),
        (SettingKey::Permission, "bypassPermissions"),
    ];
    for (key, value) in sets {
        set(&mut run, key, value);
        run.until(settled);
    }
    run.say("ask");
    run.request();
    run.interrupt("g1-t4");
    run.ended();
    run.say("agent: true");
    let (card, _, _) = run.request();
    run.choose(&card, ChatChoice::AllowOnce);
    // The turn the tool starts when the agent is done.
    run.until(|event| {
        matches!(
            event,
            Event::TurnStarted {
                by: TurnBy::Tool,
                ..
            }
        )
    });
    run.ended();
    run.close();
    run
}

#[test]
fn the_fake_answers_like_the_recorded_tool() {
    let run = everything();
    let asked = asked(run.wrote.clone());
    let mut fake = Kinds::default();
    for line in &run.out {
        fake.add(kind(line, asked_of(line, &asked)), line);
    }
    let table: BTreeMap<_, _> = table().into_iter().collect();
    let kinds: Vec<&str> = fake.0.keys().map(String::as_str).collect();
    assert_eq!(kinds, table.keys().copied().collect::<Vec<_>>());
    assert_eq!(kinds.len(), 36);

    let recorded = recorded();
    for (kind, (any, every)) in &fake.0 {
        let (real_any, real_every) = recorded.0.get(kind).unwrap_or_else(|| {
            panic!("{kind} was never recorded");
        });
        let more: Vec<_> = any.difference(real_any).collect();
        assert!(more.is_empty(), "{kind}: never recorded: {more:?}");
        for field in &table[kind.as_str()] {
            assert!(every.contains(field), "{kind}: the fake leaves out {field}");
            assert!(
                real_every.contains(field),
                "{kind}: a recorded line leaves out {field}"
            );
        }
    }
}
