//! The three answers that have the same shape in both tools.

use super::message;
use super::wire::{Line, odd};
use crate::adapter::{ChatCommand, Event, Step, TokenCount};
use crate::model::ChatModel;
use crate::model::text::clean;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// A command name is typed by the user, so a longer one is of no use.
const MAX_COMMAND_NAME: usize = 256;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Model {
    #[serde(deserialize_with = "odd")]
    pub provider: String,
    #[serde(deserialize_with = "odd")]
    pub id: String,
    #[serde(deserialize_with = "odd")]
    pub name: String,
    #[serde(deserialize_with = "odd")]
    pub reasoning: bool,
    /// Pi: the levels themselves.
    #[serde(deserialize_with = "odd")]
    pub thinking_levels: Option<Vec<String>>,
    /// Pi: what each level is sent as; `null` hides it.
    #[serde(deserialize_with = "odd")]
    pub thinking_level_map: BTreeMap<String, Option<String>>,
    /// Oh My Pi: the levels, besides "off" and "auto".
    #[serde(deserialize_with = "odd")]
    pub thinking: Option<Thinking>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Thinking {
    #[serde(deserialize_with = "odd")]
    pub efforts: Vec<String>,
}

impl Model {
    fn name(&self) -> String {
        let name = clean(&self.name);
        if name.is_empty() {
            clean(&self.id)
        } else {
            name
        }
    }
}

/// `Event::Models`. `standing` is the model the tool chose by itself.
pub fn models(
    step: &mut Step,
    models: &[Model],
    standing: Option<&str>,
    efforts: fn(&Model) -> Vec<String>,
) {
    let known: Vec<&Model> = models
        .iter()
        .filter(|model| !model.provider.is_empty() && !model.id.is_empty())
        .collect();
    let mut names: BTreeMap<String, u32> = BTreeMap::new();
    for model in &known {
        *names.entry(model.name()).or_default() += 1;
    }
    let chosen = known.iter().map(|model| {
        let value = format!("{}/{}", model.provider, model.id);
        let mut label = model.name();
        if names.get(&label).is_some_and(|times| *times > 1) {
            label = format!("{label} · {}", clean(&model.provider));
        }
        ChatModel {
            is_default: standing == Some(value.as_str()),
            value,
            label,
            efforts: efforts(model),
            default_effort: None,
        }
    });
    step.events.push(Event::Models(chosen.collect()));
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Listed {
    #[serde(deserialize_with = "odd")]
    pub name: String,
    #[serde(deserialize_with = "odd")]
    pub description: String,
    #[serde(deserialize_with = "odd")]
    pub source: String,
}

/// `Event::Commands`.
pub fn commands(step: &mut Step, listed: Vec<Listed>) {
    let mut seen = BTreeSet::new();
    let mut commands = Vec::new();
    for Listed {
        name, description, ..
    } in listed
    {
        // A name that would change on its way would not run what it says.
        let arrives = !name.is_empty()
            && name.len() <= MAX_COMMAND_NAME
            && !name.contains(char::is_whitespace)
            && clean(&name) == name;
        if arrives && seen.insert(name.clone()) {
            commands.push(ChatCommand {
                name,
                description: message(&description),
            });
        }
    }
    step.events.push(Event::Commands(commands));
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Answer {
    #[serde(deserialize_with = "odd")]
    data: Stats,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Stats {
    #[serde(deserialize_with = "odd")]
    tokens: Option<Used>,
    #[serde(deserialize_with = "odd")]
    context_usage: Option<Usage>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Used {
    #[serde(deserialize_with = "odd")]
    input: u64,
    #[serde(deserialize_with = "odd")]
    output: u64,
    #[serde(deserialize_with = "odd")]
    cache_read: u64,
    #[serde(deserialize_with = "odd")]
    cache_write: u64,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Usage {
    #[serde(deserialize_with = "odd")]
    tokens: Option<u64>,
    #[serde(deserialize_with = "odd")]
    context_window: Option<u64>,
}

/// `get_session_stats`: `Event::Tokens` and `Event::Context`.
pub fn totals(step: &mut Step, line: &Line<'_>) {
    let Stats {
        tokens,
        context_usage,
    } = line.read::<Answer>().data;
    if let Some(used) = tokens {
        let input = used.input.saturating_add(used.cache_read);
        step.events.push(Event::Tokens(TokenCount {
            input: input.saturating_add(used.cache_write),
            output: used.output,
            cache_read: used.cache_read,
            cache_write: used.cache_write,
        }));
    }
    if let Some(usage) = context_usage {
        step.events.push(Event::Context {
            used: usage.tokens,
            size: usage.context_window,
        });
    }
}
