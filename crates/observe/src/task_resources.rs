//! Read-only samples of a single daemon-resolved target.
mod history;
mod owner;
mod scan;
#[cfg(test)]
mod tests;

use crate::{ObserveError, ObserveService, R};
use devbox_protocol::Internal;
pub(crate) use history::History;
pub use owner::{ResourceAccounting, ResourceOwner};
use serde::{Deserialize, Serialize};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum TaskResourceKind {
    Agent,
    Run,
    Terminal,
    Unit,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskResourcesQuery {
    pub kind: TaskResourceKind,
    pub id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ResourceAttribution {
    Scope,
    Unit,
    Session,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ResourceStatus {
    Observed,
    Partial,
    Inactive,
    Unavailable,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ResourceSample {
    pub at_ms: i64,
    pub status: ResourceStatus,
    pub cpu_percent: Option<f64>,
    pub memory_bytes: Option<u64>,
    pub process_count: Option<u32>,
    pub port_count: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ResourceProcess {
    pub pid: u32,
    pub parent_pid: Option<u32>,
    /// A fixed tool label from the allowlist. No command, user-defined title, path or arguments.
    pub name: Option<String>,
    pub start_time_ms: u64,
    pub cpu_percent: Option<f64>,
    pub memory_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TaskResources {
    pub attribution: ResourceAttribution,
    pub samples: Vec<ResourceSample>,
    pub processes: Vec<ResourceProcess>,
    pub ports: Vec<u16>,
    pub ports_complete: bool,
    pub limited: bool,
}

struct Reading {
    status: ResourceStatus,
    process_ms: u64,
    counter_ms: Option<u64>,
    ports_complete: bool,
    attribution: ResourceAttribution,
    epoch: Option<String>,
    accounting: Option<ResourceAccounting>,
    processes: Vec<scan::Row>,
    ports: Vec<u16>,
    incomplete_processes: bool,
    limited: bool,
}

impl Reading {
    fn missing(status: ResourceStatus) -> Self {
        Self {
            status,
            process_ms: 0,
            counter_ms: None,
            ports_complete: false,
            attribution: ResourceAttribution::None,
            epoch: None,
            accounting: None,
            processes: Vec::new(),
            ports: Vec::new(),
            incomplete_processes: true,
            limited: false,
        }
    }
}

impl ObserveService {
    /// Only a detail request samples a task. A dropped request cannot leave an unbounded
    /// number of blocking proc readers: the worker owns its shared host slot until it exits.
    pub async fn task_resources(
        &self,
        query: TaskResourcesQuery,
        owner: ResourceOwner,
    ) -> R<TaskResources> {
        if query.id.trim().is_empty()
            || query.id.len() > 256
            || query.id.chars().any(char::is_control)
        {
            return Err(ObserveError::InvalidInput.into());
        }
        let started = std::time::Instant::now();
        let reading =
            match tokio::time::timeout(Duration::from_secs(3), self.inspect(&query, owner)).await {
                Ok(Ok(read)) => read,
                Ok(Err(error)) => return Err(error),
                Err(_) => Reading::missing(ResourceStatus::Unavailable),
            };
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64;
        // A slow manager or terminal lookup does not hold the history of other tasks.
        self.task_history
            .lock()
            .await
            .record(query, reading, now, &self.proc, started)
    }

    async fn inspect(&self, query: &TaskResourcesQuery, owner: ResourceOwner) -> R<Reading> {
        if self.cancel.is_cancelled() {
            return Err(ObserveError::SourceUnavailable.into());
        }
        let permit = self
            .host_slots
            .clone()
            .acquire_owned()
            .await
            .internal("acquire task resource slot")?;
        let (target, confirm) = match owner.resolve(query, &self.systemctl).await {
            Ok(source) => source,
            Err(status) => return Ok(Reading::missing(status)),
        };
        let proc = self.proc.clone();
        let cancel = self.cancel.clone();
        let (snapshot, _permit) =
            tokio::task::spawn_blocking(move || (scan::read(&proc, target, &cancel), permit))
                .await
                .internal("read task resources")?;
        let confirmed = match snapshot {
            Some(reading) => confirm.finish(reading, &self.systemctl, &self.proc).await,
            None => None,
        };
        Ok(confirmed.unwrap_or_else(|| Reading::missing(ResourceStatus::Unavailable)))
    }
}
