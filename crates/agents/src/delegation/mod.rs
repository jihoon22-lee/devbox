//! Targets the user has confirmed for one conversation.

pub(crate) mod again;
pub(crate) mod calls;
pub(crate) mod ends;
pub(crate) mod news;
pub(crate) mod opening;
pub(crate) mod pairs;
pub(crate) mod result;
pub(crate) mod run;
pub(crate) mod seats;
mod selection;
pub(crate) mod send;
pub(crate) mod settings;
pub(crate) mod settings_hash;
pub(crate) mod start;
pub(crate) mod stop;
pub(crate) mod store;
pub(crate) mod text;
pub(crate) mod view;
pub(crate) mod workers;

#[cfg(test)]
mod ends_tests;
#[cfg(test)]
mod pairs_tests;
#[cfg(test)]
pub(crate) mod seats_tests;
#[cfg(test)]
mod settings_hash_tests;
#[cfg(test)]
mod settings_tests;

use crate::TaskRef;
use devbox_harness::{model::ChosenSettings, rights::Rights};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use ts_rs::TS;

use opening::supported;
pub const AVAILABLE: bool = true;

/// Revoke saved grants before any host can replay its calls.
pub(crate) fn switch_off_all(tx: &rusqlite::Transaction<'_>) -> rusqlite::Result<()> {
    let enabled = tx
        .prepare("SELECT parent FROM agents_delegation WHERE enabled=1")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for parent in enabled {
        settings::switch_off(tx, &parent)?;
    }
    Ok(())
}

fn is_child(tx: &rusqlite::Transaction<'_>, task: &crate::AgentTask) -> rusqlite::Result<bool> {
    Ok(task.delegated_by.is_some()
        || tx
            .prepare("SELECT 1 FROM agents_children WHERE task=?1")?
            .exists([&task.id])?)
}

pub const STARTS: u32 = 3;
pub const RUNNING: u32 = 2;
pub const PAIRS: usize = 8;
pub const INSTRUCTION: usize = 32 * 1024;
pub const RESULT: usize = 32 * 1024;
pub use devbox_harness::ask_wire::{MAX_ASK, MAX_ASKS};
#[cfg(test)]
pub const HOLD: Duration = Duration::from_millis(300);
#[cfg(not(test))]
pub const HOLD: Duration = Duration::from_secs(45);
pub const CONNECT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DelegationPair {
    pub id: String,
    pub name: String,
    pub profile: String,
    pub settings: ChosenSettings,
    pub place: PairPlace,
    pub shared: bool,
    pub step: Rights,
    pub cap: Rights,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PairPlace {
    Project {
        project_id: String,
        base_branch: String,
    },
    Folder {
        path: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PairChoice {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub id: Option<String>,
    pub name: String,
    pub profile: String,
    pub settings: ChosenSettings,
    pub place: PairPlace,
    pub shared: bool,
    pub confirm: bool,
    // Required on confirmation. A rename keeps the stored step.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub step: Option<Rights>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Recheck {
    Profile,
    Folder,
    Settings,
    Project,
    Permission,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RefusedStart {
    pub name: String,
    // Present only for a follow-up to an existing child.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub child: Option<u32>,
    pub why: RefusedWhy,
    pub at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RefusedWhy {
    Confirm { recheck: Recheck },
    Permission {},
    Shared { task: TaskRef },
}

#[cfg(test)]
pub(crate) async fn selected(
    f: &crate::chat::test_fixture::Fixture,
    folder: &std::path::Path,
    mode: &str,
) -> store::StoredPair {
    std::fs::create_dir_all(folder).expect("folder");
    let choice = pairs_tests::choice(folder, "claude", mode);
    let mut stored = f
        .svc
        .prepare_targets(&[choice], None, Rights::Edits, None, None, None)
        .await
        .expect("selection");
    stored.pairs.remove(0)
}
