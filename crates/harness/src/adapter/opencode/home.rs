//! The settings below home that leaving the project out drops too. What they forbid is said again.

use super::denials::{Rules, policies};
use super::own::{agent_files, below_home, read};
use crate::adapter::Place;
use serde_json::value::RawValue;

#[derive(Default)]
pub(super) struct Dropped {
    pub(super) rules: Rules,
    /// In the order OpenCode goes through them, the files from the last to the first.
    pub(super) policies: Vec<Box<RawValue>>,
    /// Something of them is not known or cannot be said again: an agent file, the rights of an
    /// agent of the user's own, a file that cannot be read.
    pub(super) lost: bool,
}

pub(super) fn dropped(place: &Place<'_>) -> Dropped {
    let mut dropped = Dropped::default();
    let mut said = Vec::new();
    for folder in below_home(place) {
        dropped.lost |= folder.ends_with(".opencode") && agent_files(&folder);
        for file in super::trust::SETTINGS.map(|name| folder.join(name)) {
            match read(&file) {
                Ok(Some(config)) => {
                    dropped.rules.add(&config);
                    said.push(policies(&config));
                }
                Ok(None) => {}
                Err(_) => dropped.lost = true,
            }
        }
    }
    dropped.lost |= dropped.rules.others();
    dropped.policies = said.into_iter().rev().flatten().collect();
    dropped
}
