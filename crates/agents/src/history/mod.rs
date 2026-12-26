//! Past tasks: every closed task, by when it closed or by the words of its title, its instructions
//! and its answers. `index.db` only says where the words are; what is shown is read from
//! `devbox.db`, with the known tokens masked in both.

mod delete;
mod doc;
mod index;
mod keep;
mod query;
mod upkeep;

pub use delete::{DeleteHistory, DeletedHistory, DeletedIds, GetDeleted, KeptHistory, KeptReason};
pub(crate) use index::HistoryIndex;
pub(crate) use keep::{DAY_MS, HOUR_MS, doubt};
pub use keep::{GetKeep, HistoryKeep, SetKeep};

use crate::{
    chat::fault::Fault,
    model::{AgentMode, TaskLocation},
    service::{AgentsService, Result},
    state::CloseHow,
};
use devbox_core::IndexDb;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

// The types have names of their own in TypeScript: the HTTP tool exports a `HistoryPage` too.

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(rename = "GetAgentHistory")]
pub struct GetHistory {
    /// 0 to 200 characters. Without a word, the last closed tasks are listed.
    pub text: String,
    #[serde(default)]
    #[ts(optional)]
    pub profile: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub place: Option<HistoryPlace>,
    /// Closed at this time or later.
    #[serde(default)]
    #[ts(optional)]
    pub from_ms: Option<i64>,
    /// Closed before this time.
    #[serde(default)]
    #[ts(optional)]
    pub to_ms: Option<i64>,
    /// The `next` of the page before.
    #[serde(default)]
    #[ts(optional)]
    pub cursor: Option<String>,
    /// 1 to 50, 30 when left out.
    #[serde(default)]
    #[ts(optional)]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
#[ts(rename = "AgentHistoryPlace")]
pub enum HistoryPlace {
    /// Tasks of no project.
    Unlinked,
    Project {
        project_id: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(rename = "AgentHistoryPage")]
pub struct HistoryPage {
    /// The last closed first. A page can be shorter than asked for and still have a `next`.
    pub items: Vec<HistoryEntry>,
    pub next: Option<String>,
    /// Some past tasks are not in the index yet, so a search may miss some.
    pub filling: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(rename = "AgentHistoryEntry")]
pub struct HistoryEntry {
    pub id: String,
    pub title: String,
    pub profile: String,
    pub mode: AgentMode,
    pub location: TaskLocation,
    pub project_id: Option<String>,
    pub workdir: String,
    pub closed_ms: i64,
    pub closed_how: Option<CloseHow>,
    /// The first text of the task that has the words. `None` when none were asked for.
    pub found: Option<HistoryFound>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(rename = "AgentHistoryFound")]
pub struct HistoryFound {
    pub part: HistoryPart,
    pub text: String,
    /// Where the words are in `text`, in UTF-16 units.
    pub ranges: Vec<(u32, u32)>,
    /// The row of the conversation. Titles and command-line tasks have none.
    pub position: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(rename = "AgentHistoryPart")]
pub enum HistoryPart {
    Title,
    Instruction,
    Answer,
}

impl AgentsService {
    /// Opens the index of past tasks and fills in the background what it lacks. Without it past
    /// tasks are still listed, but not searched.
    pub fn start_history(&self, index: IndexDb) -> Result<()> {
        let halts = self.stops_at(Fault::DeleteHalfIndexed);
        let history = HistoryIndex::start(self.db.clone(), index, &self.hub, halts)?;
        // The daemon calls this once; a second index would only end again.
        let _ = self.history.set(history);
        Ok(())
    }

    pub async fn history(&self, p: GetHistory) -> Result<HistoryPage> {
        query::read(&self.db, self.history.get(), p).await
    }
}

#[cfg(test)]
mod consent_tests;
#[cfg(test)]
mod delete_tests;
#[cfg(test)]
mod index_tests;
#[cfg(test)]
mod keep_tests;
#[cfg(test)]
mod query_tests;
#[cfg(test)]
mod test_fixture;
#[cfg(test)]
mod upkeep_tests;
