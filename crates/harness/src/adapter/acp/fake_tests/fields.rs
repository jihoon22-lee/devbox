//! The lines of the fake against the recorded ones, kind by kind.

use super::run::about;
use crate::adapter::Family;
use crate::adapter::acp::replay::{ANTIGRAVITY, OPENCODE};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// The inside of these depends on the call, the models or the user.
const FREE: [&str; 12] = [
    "rawInput",
    "args",
    "rawOutput",
    "requestedSchema",
    "configOptions",
    "models",
    "modes",
    "availableCommands",
    "sessions",
    "agentCapabilities",
    "authMethods",
    "data",
];

/// The fields a kind of line had at least once, and those it had every time.
struct Fields {
    any: BTreeSet<String>,
    every: BTreeSet<String>,
}

pub(super) struct Kinds(BTreeMap<String, Fields>);

/// What a line is about, the update in it, its state, and whether it is an error.
pub(super) fn kind(about: &str, line: &Value) -> String {
    let params = &line["params"];
    let update = &params["update"];
    let more = [
        &params["type"],
        &params["status"],
        &update["sessionUpdate"],
        &update["status"],
    ];
    let more = more.into_iter().filter_map(Value::as_str);
    let words: Vec<&str> = std::iter::once(about).chain(more).collect();
    words.join(" ")
}

fn fields(value: &Value, at: &str, found: &mut BTreeSet<String>) {
    match value {
        Value::Object(fields_of) => {
            for (name, value) in fields_of {
                let at = if at.is_empty() {
                    name.clone()
                } else {
                    format!("{at}.{name}")
                };
                if !FREE.contains(&name.as_str()) {
                    fields(value, &at, found);
                }
                found.insert(at);
            }
        }
        Value::Array(all) => {
            for value in all {
                fields(value, &format!("{at}[]"), found);
            }
        }
        _ => {}
    }
}

fn all(line: &Value) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    fields(line, "", &mut found);
    found
}

impl Kinds {
    /// Of every trace of the tool.
    pub fn recorded(family: Family) -> Self {
        let traced = match family {
            Family::OpenCode => &OPENCODE,
            _ => &ANTIGRAVITY,
        };
        let mut kinds: BTreeMap<String, Fields> = BTreeMap::new();
        for name in traced.names() {
            let lines = traced.lines(&name);
            let of = |dir: &str| -> Vec<Value> {
                let lines = lines.iter().filter(|line| line["dir"] == dir);
                let lines = lines.map(|line| line["msg"].clone());
                lines.filter(Value::is_object).collect()
            };
            let asked = of("out");
            for line in of("in") {
                let now = all(&line);
                kinds
                    .entry(kind(&about(&line, &asked), &line))
                    .and_modify(|fields| {
                        fields.any.extend(now.iter().cloned());
                        fields.every.retain(|field| now.contains(field));
                    })
                    .or_insert_with(|| Fields {
                        any: now.clone(),
                        every: now,
                    });
            }
        }
        Self(kinds)
    }

    /// What is wrong with a line of the fake.
    pub fn wrong(&self, about: &str, line: &Value) -> Option<String> {
        let kind = kind(about, line);
        let Some(fields) = self.0.get(&kind) else {
            return Some(format!("{kind}: never recorded"));
        };
        let now = all(line);
        let missing: Vec<&String> = fields.every.difference(&now).collect();
        let unknown: Vec<&String> = now.difference(&fields.any).collect();
        (!missing.is_empty() || !unknown.is_empty())
            .then(|| format!("{kind}: missing {missing:?}, never recorded {unknown:?}"))
    }
}
