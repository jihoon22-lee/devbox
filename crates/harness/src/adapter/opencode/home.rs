//! The settings below home that leaving the project out drops too. What they forbid is said again.

use super::denials::{Rules, policies};
use super::own::{agent_files, below_home, read};
use crate::adapter::Place;
use serde_json::value::RawValue;

/// What they say here may switch off something that the user's other files switch on.
const SWITCHES: [&str; 8] = [
    "mcp",
    "disabled_providers",
    "enabled_providers",
    "automations",
    "formatter",
    "lsp",
    "plugins",
    "share",
];

#[derive(Default)]
pub(super) struct Dropped {
    pub(super) rules: Rules,
    /// In the order OpenCode goes through them, the files from the last to the first.
    pub(super) policies: Vec<Box<RawValue>>,
    /// Rights that cannot be said again: an agent file, or an agent of the user's own.
    pub(super) agents: bool,
    /// Something of them cannot be said again or is not known: `agents`, one of [`SWITCHES`], a
    /// file that cannot be read.
    pub(super) lost: bool,
}

pub(super) fn dropped(place: &Place<'_>) -> Dropped {
    let mut dropped = Dropped::default();
    let mut said = Vec::new();
    for folder in below_home(place) {
        dropped.agents |= folder.ends_with(".opencode") && agent_files(&folder);
        for file in super::trust::SETTINGS.map(|name| folder.join(name)) {
            match read(&file) {
                Ok(Some(config)) => {
                    dropped.rules.add(&config);
                    dropped.lost |= SWITCHES.iter().any(|name| config.contains_key(*name));
                    said.push(policies(&config));
                }
                Ok(None) => {}
                Err(_) => dropped.lost = true,
            }
        }
    }
    dropped.agents |= dropped.rules.others();
    dropped.lost |= dropped.agents;
    dropped.policies = said.into_iter().rev().flatten().collect();
    dropped
}
