//! What the user's settings forbid. The last rule that matches wins, so rules of ours would lift
//! an earlier denial: they are said again after ours. The Markdown agents of the built-in names
//! are not read.

use super::own::Object;
use serde_json::{Value, json};

/// The agents OpenCode comes with: a rule of one of these wins over a top level one.
pub(super) const AGENTS: [&str; 4] = ["build", "plan", "general", "explore"];

#[derive(Default)]
pub(super) struct Denials {
    pub(super) all: Vec<Value>,
    /// Of one of [`AGENTS`] alone, in their order.
    pub(super) agents: [Vec<Value>; 4],
}

impl Denials {
    /// Of one set of settings.
    pub(super) fn add(&mut self, config: &Object) {
        let config: Value = config
            .iter()
            .filter_map(|(name, value)| {
                Some((name.clone(), serde_json::from_str(value.get()).ok()?))
            })
            .collect::<serde_json::Map<_, _>>()
            .into();
        denied(&config, &mut self.all);
        for (name, own) in AGENTS.iter().zip(&mut self.agents) {
            for container in ["agents", "agent", "mode"] {
                denied(&config[container][*name], own);
            }
        }
    }
}

fn rule(action: &str, resource: &str) -> Value {
    json!({"action": action, "resource": resource, "effect": "deny"})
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

/// The denials of one settings object, in the new form and in both old ones.
fn denied(config: &Value, into: &mut Vec<Value>) {
    for one in config["permissions"].as_array().into_iter().flatten() {
        if one["effect"] == "deny"
            && let (Some(action), Some(resource)) =
                (one["action"].as_str(), one["resource"].as_str())
        {
            into.push(rule(action, resource));
        }
    }
    let old = &config["permission"];
    if old == "deny" {
        into.push(rule("*", "*"));
    }
    for (tool, said) in old.as_object().into_iter().flatten() {
        if said == "deny" {
            into.push(rule(action(tool), "*"));
        }
        for (pattern, effect) in said.as_object().into_iter().flatten() {
            if effect == "deny" {
                into.push(rule(action(tool), pattern));
            }
        }
    }
    for (tool, on) in config["tools"].as_object().into_iter().flatten() {
        if on == &Value::Bool(false) {
            into.push(rule(action(tool), "*"));
        }
    }
}
