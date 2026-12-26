//! What the user's settings forbid or want asked. The last rule that matches wins, so rules of
//! ours would lift these: every `deny` and `ask` is said again after ours. The Markdown agents of
//! the built-in names are not read.

use super::own::{EFFECTS, Object};
use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use serde_json::value::RawValue;
use serde_json::{Value, json};
use std::fmt;

/// The agents OpenCode comes with: a rule of one of these wins over a top level one.
pub(super) const AGENTS: [&str; 4] = ["build", "plan", "general", "explore"];

/// Every rule of the user's settings, in the order OpenCode reads them, in the new form.
#[derive(Default)]
pub(super) struct Rules {
    top: Vec<Value>,
    /// Of one of [`AGENTS`] alone, in their order.
    agents: [Agent; 4],
    others: bool,
}

#[derive(Default)]
struct Agent {
    rules: Vec<Value>,
    disabled: bool,
}

type Fields = Vec<(String, Box<RawValue>)>;

fn field<'a>(fields: &'a Fields, name: &str) -> Option<&'a RawValue> {
    let found = fields.iter().find(|(key, _)| key == name);
    found.map(|(_, value)| &**value)
}

impl Rules {
    /// Of one set of settings, which OpenCode reads after those added before.
    pub(super) fn add(&mut self, config: &Object) {
        listed(
            &|name| config.get(name).map(|value| &**value),
            &mut self.top,
        );
        // The last of these that names an agent is its entry.
        for (container, disabled) in [
            ("agent", "disable"),
            ("mode", "disable"),
            ("agents", "disabled"),
        ] {
            for (name, agent) in inside(config, container) {
                let agent = entries(&agent);
                let disabled = field(&agent, disabled).is_some_and(|on| on.get() == "true");
                let Some(index) = AGENTS.iter().position(|own| *own == name) else {
                    let rights = ["permission", "permissions", "tools"];
                    self.others |=
                        disabled || rights.iter().any(|name| field(&agent, name).is_some());
                    continue;
                };
                let own = &mut self.agents[index];
                listed(&|name| field(&agent, name), &mut own.rules);
                own.disabled = disabled;
            }
        }
    }

    /// The rules of the top level as the user wrote them.
    pub(super) fn listed(&self) -> &[Value] {
        &self.top
    }

    /// What has to follow the rules of the top level.
    pub(super) fn top(&self) -> Vec<Value> {
        kept(&self.top)
    }

    /// The same for one agent, whose own rules come after all of the top level.
    pub(super) fn agent(&self, index: usize) -> Vec<Value> {
        kept(&[&self.top[..], &self.agents[index].rules].concat())
    }

    /// The agent has a `deny` or an `ask` of its own.
    pub(super) fn stricter_agent(&self, index: usize) -> bool {
        !kept(&self.agents[index].rules).is_empty()
    }

    /// The user switched the agent off. Any entry read later brings it back.
    pub(super) fn disabled(&self, index: usize) -> bool {
        self.agents[index].disabled
    }

    /// There is a `deny` or an `ask` somewhere, or an agent is switched off.
    pub(super) fn stricter(&self) -> bool {
        !kept(&self.top).is_empty()
            || (0..AGENTS.len()).any(|index| self.stricter_agent(index) || self.disabled(index))
    }

    /// An agent that is not one of [`AGENTS`] has rights of its own or is switched off.
    pub(super) fn others(&self) -> bool {
        self.others
    }
}

/// The rules of an agent's entry in the old form. OpenCode does not look at it next to an entry in
/// the new form.
pub(super) fn old_entry(config: &Object, agent: &str) -> Vec<Value> {
    let mut rules = Vec::new();
    for container in ["mode", "agent"] {
        if let Some(entry) = field(&inside(config, container), agent) {
            let entry = entries(entry);
            listed(&|name| field(&entry, name), &mut rules);
            break;
        }
    }
    rules
}

/// The policies as written. The old name still counts, before the new one.
pub(super) fn policies(config: &Object) -> Vec<Box<RawValue>> {
    let experimental = inside(config, "experimental");
    let old = field(&experimental, "policies");
    [old, config.get("policies").map(|new| &**new)]
        .into_iter()
        .flatten()
        .filter_map(|list| serde_json::from_str::<Vec<Box<RawValue>>>(list.get()).ok())
        .flatten()
        .collect()
}

pub(super) fn is_denial(rule: &Value) -> bool {
    rule["effect"] == "deny"
}

/// Every `deny` and `ask` in their order. An `allow` after a denial of its action is an exception
/// to it, which is asked; any other is left out. Never less strict than what was written.
fn kept(rules: &[Value]) -> Vec<Value> {
    let mut denied: Vec<&Value> = Vec::new();
    let mut kept = Vec::new();
    for rule in rules {
        let action = &rule["action"];
        if is_denial(rule) || rule["effect"] == "ask" {
            if is_denial(rule) {
                denied.push(action);
            }
            kept.push(rule.clone());
        } else if denied.iter().any(|one| *one == "*" || *one == action) {
            let mut asked = rule.clone();
            asked["effect"] = "ask".into();
            kept.push(asked);
        }
    }
    kept
}

/// An object with its keys as written: the last match wins, so their order says something.
struct Ordered(Fields);

impl<'de> Deserialize<'de> for Ordered {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct Keys;
        impl<'de> Visitor<'de> for Keys {
            type Value = Ordered;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Ordered, A::Error> {
                let mut entries = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    entries.push(entry);
                }
                Ok(Ordered(entries))
            }
        }
        from.deserialize_map(Keys)
    }
}

/// Nothing for what is not an object.
fn entries(value: &RawValue) -> Fields {
    serde_json::from_str::<Ordered>(value.get()).map_or_else(|_| Vec::new(), |object| object.0)
}

/// The entries of one field of a settings object.
fn inside(config: &Object, name: &str) -> Fields {
    config
        .get(name)
        .map_or_else(Vec::new, |value| entries(value))
}

fn effect(value: &RawValue) -> Option<String> {
    let word: String = serde_json::from_str(value.get()).ok()?;
    EFFECTS.contains(&word.as_str()).then_some(word)
}

fn rule(action: &str, resource: &str, effect: &str) -> Value {
    json!({"action": action, "resource": resource, "effect": effect})
}

/// The name OpenCode gives an old name of a tool.
fn action(tool: &str) -> &str {
    match tool {
        "write" | "patch" | "apply_patch" => "edit",
        "task" => "subagent",
        "bash" => "shell",
        "experimental_image_generate" => "generate_image",
        "experimental_video_generate" => "generate_video",
        tool => tool,
    }
}

/// The rules of one settings object or agent: the old form, the new one, which wins over it, and
/// the tools switched off.
fn listed<'a>(field: &dyn Fn(&str) -> Option<&'a RawValue>, into: &mut Vec<Value>) {
    if let Some(old) = field("permission") {
        if let Some(word) = effect(old) {
            into.push(rule("*", "*", &word));
        }
        for (tool, said) in entries(old) {
            if let Some(word) = effect(&said) {
                into.push(rule(action(&tool), "*", &word));
            }
            for (pattern, said) in entries(&said) {
                if let Some(word) = effect(&said) {
                    into.push(rule(action(&tool), &pattern, &word));
                }
            }
        }
    }
    let new: Vec<Value> = field("permissions")
        .and_then(|list| serde_json::from_str(list.get()).ok())
        .unwrap_or_default();
    for one in new {
        if let (Some(action), Some(resource), Some(effect)) = (
            one["action"].as_str(),
            one["resource"].as_str(),
            one["effect"].as_str().filter(|word| EFFECTS.contains(word)),
        ) {
            into.push(rule(action, resource, effect));
        }
    }
    for (tool, on) in field("tools").map_or_else(Vec::new, entries) {
        if on.get() == "false" {
            into.push(rule(action(&tool), "*", "deny"));
        }
    }
}
