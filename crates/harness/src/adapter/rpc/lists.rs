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
const MAX_MODELS: usize = 500;
/// Of one model.
const MAX_EFFORTS: usize = 32;

/// Whether a value can be sent back to the tool as it was listed.
fn choosable(value: &str) -> bool {
    !value.is_empty() && message(value) == value
}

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

/// The models that can be chosen. `standing` is the one the tool chose by itself.
pub fn models(
    models: &[Model],
    standing: Option<&str>,
    efforts: fn(&Model) -> Vec<String>,
) -> Vec<ChatModel> {
    let known: Vec<(&Model, String)> = models
        .iter()
        .filter(|model| !model.provider.is_empty() && !model.id.is_empty())
        .map(|model| (model, format!("{}/{}", model.provider, model.id)))
        .filter(|(_, value)| choosable(value))
        .take(MAX_MODELS)
        .collect();
    let mut names: BTreeMap<String, u32> = BTreeMap::new();
    for (model, _) in &known {
        *names.entry(model.name()).or_default() += 1;
    }
    let chosen = known.into_iter().map(|(model, value)| {
        let mut label = model.name();
        if names.get(&label).is_some_and(|times| *times > 1) {
            label = format!("{label} · {}", model.provider);
        }
        let mut efforts = efforts(model);
        efforts.retain(|effort| choosable(effort));
        efforts.truncate(MAX_EFFORTS);
        ChatModel {
            is_default: standing == Some(value.as_str()),
            value,
            label: message(&label),
            efforts,
            default_effort: None,
        }
    });
    chosen.collect()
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
