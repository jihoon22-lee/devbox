//! Completion criteria are observations. No criterion initiates a run, an approval, or a close.
use crate::{
    AgentTask, AgentsError, AgentsService, GetAgent,
    service::Result,
    state::AgentState,
    store,
    task_info::{CompletionCriterion, CriterionSource, TaskCriteria},
};
use devbox_protocol::{Done, Fail, Internal};
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, time::Duration};
use tokio::time::{Instant, timeout_at};
use ts_rs::TS;

mod receipt;
#[cfg(test)]
mod tests;

const MAX_ITEMS: usize = 32;
const CHECK_BUDGET: Duration = Duration::from_secs(8);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum CriterionStatus {
    Passed,
    Failed,
    Pending,
    ChangedDuring,
    ChangedAfter,
    #[default]
    Unknown,
}

/// Only the daemon joins a check to an execution. The client supplies the definition ID alone.
#[derive(Debug)]
pub struct CheckTarget {
    pub task: String,
    pub project_id: Option<String>,
    pub workdir: String,
    pub definition: String,
}

#[derive(Clone, Debug, Default)]
pub struct CheckEvidence {
    pub run_id: Option<String>,
    pub status: CriterionStatus,
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CriterionView {
    pub label: String,
    pub source: CriterionSource,
    pub status: CriterionStatus,
    pub run_id: Option<String>,
    pub result_mark: Option<String>,
    pub result_ms: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CriteriaView {
    pub id: String,
    pub version: u32,
    pub items: Vec<CriterionView>,
    /// A closed task reports a receipt from the closing transaction, never today's worktree.
    pub closed_ms: Option<i64>,
}

fn valid(value: &str, max: usize) -> bool {
    !value.trim().is_empty() && value.len() <= max && !value.chars().any(char::is_control)
}

fn valid_item(label: &str, source: &CriterionSource) -> bool {
    valid(label, 1024)
        && match source {
            CriterionSource::Check { definition } => valid(definition, 128),
            CriterionSource::Result { task } => valid(task, 256),
            _ => true,
        }
}

impl From<CompletionCriterion> for CriterionView {
    fn from(item: CompletionCriterion) -> Self {
        let status = match &item.source {
            CriterionSource::Manual { checked: true }
            | CriterionSource::Review { reviewed: true } => CriterionStatus::Passed,
            CriterionSource::Manual { .. } | CriterionSource::Review { .. } => {
                CriterionStatus::Pending
            }
            _ => CriterionStatus::Unknown,
        };
        Self {
            label: item.label,
            source: item.source,
            status,
            run_id: None,
            result_mark: None,
            result_ms: None,
        }
    }
}

fn read(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Option<CriteriaView>> {
    tx.prepare_cached(
        "SELECT version,CASE WHEN length(CAST(body AS BLOB)) <= 131072 THEN body ELSE '' END
         FROM agents_criteria WHERE task=?1",
    )?
    .query_row([id], |r| {
        let body: String = r.get(1)?;
        let view: CriteriaView =
            serde_json::from_str(&body).map_err(|_| rusqlite::Error::InvalidQuery)?;
        if view.id != id
            || view.version == 0
            || view.version != r.get::<_, u32>(0)?
            || view.items.len() > MAX_ITEMS
            || !view
                .items
                .iter()
                .all(|item| valid_item(&item.label, &item.source))
        {
            return Err(rusqlite::Error::InvalidQuery);
        }
        Ok(view)
    })
    .optional()
}

fn save(tx: &Transaction<'_>, view: &CriteriaView) -> rusqlite::Result<()> {
    let body = serde_json::to_string(view)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    tx.execute(
        "INSERT INTO agents_criteria(task,version,body) VALUES(?1,?2,?3)
        ON CONFLICT(task) DO UPDATE SET version=excluded.version,body=excluded.body",
        params![view.id, view.version, body],
    )?;
    Ok(())
}

/// Only the source is authoritative while the task is open. A historical check cannot be
/// re-established by the writer. A result is the sole automatic receipt saved at close.
fn resolve(tx: &Transaction<'_>, view: &mut CriteriaView, closed: bool) -> rusqlite::Result<()> {
    if !closed {
        view.closed_ms = None;
    }
    for item in &mut view.items {
        if closed && matches!(item.source, CriterionSource::Result { .. }) {
            if item.run_id.is_some()
                || item.result_mark.as_ref().is_some_and(|m| !valid(m, 256))
                || item.result_ms.is_some() != item.result_mark.is_some()
                || item.status == CriterionStatus::Passed && item.result_ms.is_none()
            {
                return Err(rusqlite::Error::InvalidQuery);
            }
            continue;
        }
        *item = CompletionCriterion {
            label: std::mem::take(&mut item.label),
            source: item.source.clone(),
        }
        .into();
        if let CriterionSource::Result { task } = &item.source {
            let receipt = receipt::current(tx, task)?;
            item.status = receipt.status;
            item.result_mark = receipt.mark;
            item.result_ms = receipt.at;
        }
    }
    Ok(())
}

/// First close only. The writer cannot inspect a live worktree, so automatic checks remain
/// unverified. Editing a title later cannot overwrite this receipt with a different result.
pub(crate) fn freeze(tx: &Transaction<'_>, task: &AgentTask) -> rusqlite::Result<()> {
    let mut view = match read(tx, &task.id) {
        Ok(Some(view)) => view,
        // An unreadable optional record must not prevent a task closing after a merge.
        Ok(None)
        | Err(
            rusqlite::Error::InvalidQuery
            | rusqlite::Error::FromSqlConversionFailure(..)
            | rusqlite::Error::InvalidColumnType(..)
            | rusqlite::Error::IntegralValueOutOfRange(..),
        ) => return Ok(()),
        Err(error) => return Err(error),
    };
    if !tx
        .prepare_cached("SELECT 1 FROM agents_tasks WHERE id=?1 AND state<>'closed'")?
        .exists([&task.id])?
    {
        return Ok(());
    }
    resolve(tx, &mut view, false)?;
    view.closed_ms = Some(task.closed_ms.unwrap_or(task.updated_ms));
    save(tx, &view)
}

fn load(tx: &Transaction<'_>, id: &str) -> rusqlite::Result<Option<(AgentTask, CriteriaView)>> {
    let Some(task) = store::get(tx, id)? else {
        return Ok(None);
    };
    let mut view = read(tx, id)?.unwrap_or_else(|| CriteriaView {
        id: id.to_owned(),
        version: 0,
        items: vec![],
        closed_ms: None,
    });
    let closed = task.state == AgentState::Closed;
    if closed {
        if view.version > 0
            && (view.closed_ms.is_none()
                || task.closed_ms.is_some() && view.closed_ms != task.closed_ms)
        {
            return Err(rusqlite::Error::InvalidQuery);
        }
        view.closed_ms
            .get_or_insert(task.closed_ms.unwrap_or(task.updated_ms));
    }
    resolve(tx, &mut view, closed)?;
    Ok(Some((task, view)))
}

impl AgentsService {
    async fn read_criteria(&self, id: &str) -> Result<(AgentTask, CriteriaView)> {
        let key = id.to_owned();
        self.db
            .read(move |tx| load(tx, &key))
            .await
            .internal("read task criteria")?
            .ok_or_else(|| AgentsError::NotFound { id: id.to_owned() }.into())
    }

    pub async fn criteria<F, Fut>(&self, p: GetAgent, evaluate: F) -> Result<CriteriaView>
    where
        F: Fn(CheckTarget) -> Fut + Send,
        Fut: Future<Output = CheckEvidence> + Send,
    {
        let (task, view) = self.read_criteria(&p.id).await?;
        if view.closed_ms.is_some()
            || !view
                .items
                .iter()
                .any(|i| matches!(i.source, CriterionSource::Check { .. }))
        {
            return Ok(view);
        }
        // Worktree inspection is outside the read transaction, serial and once per definition.
        let mut evidence = HashMap::new();
        let deadline = Instant::now() + CHECK_BUDGET;
        for item in &view.items {
            if let CriterionSource::Check { definition } = &item.source
                && !evidence.contains_key(definition)
            {
                if Instant::now() >= deadline {
                    break;
                }
                let check = evaluate(CheckTarget {
                    task: task.id.clone(),
                    project_id: task.owner_project().ok().map(str::to_owned),
                    workdir: task.workdir.clone(),
                    definition: definition.clone(),
                });
                let Ok(found) = timeout_at(deadline, check).await else {
                    break;
                };
                if Instant::now() >= deadline {
                    break;
                }
                evidence.insert(definition.clone(), found);
            }
        }
        // A close, edit or folder move may have committed while the daemon was inspecting code.
        let (current, mut latest) = self.read_criteria(&p.id).await?;
        if latest.closed_ms.is_some()
            || latest.version != view.version
            || current.workdir != task.workdir
            || current.owner_project().ok() != task.owner_project().ok()
        {
            return Ok(latest);
        }
        for item in &mut latest.items {
            if let CriterionSource::Check { definition } = &item.source
                && let Some(found) = evidence.get(definition)
                && found.run_id.as_ref().is_some_and(|id| valid(id, 256))
            {
                item.status = found.status;
                item.run_id.clone_from(&found.run_id);
            }
        }
        Ok(latest)
    }

    /// Clearing criteria keeps a versioned empty row so an old window cannot recreate them.
    pub async fn set_criteria(&self, p: TaskCriteria) -> Result<Done> {
        if !valid(&p.id, 256)
            || p.items.len() > MAX_ITEMS
            || !p.items.iter().all(|i| valid_item(&i.label, &i.source))
        {
            return Err(AgentsError::InvalidInput.into());
        }
        let hub = self.hub.clone();
        let (_, rev) = self
            .db
            .write_checked_with_commit(
                move |tx| {
                    let Some(task) = store::get(tx, &p.id)? else {
                        return Ok(Err(AgentsError::NotFound { id: p.id }));
                    };
                    if task.state == AgentState::Closed {
                        return Ok(Err(AgentsError::BadState {
                            state: "closed".into(),
                        }));
                    }
                    let version = read(tx, &p.id)?.map_or(0, |v| v.version);
                    if version != p.version || version == u32::MAX {
                        return Ok(Err(AgentsError::ListChanged));
                    }
                    let view = CriteriaView {
                        id: p.id,
                        version: version + 1,
                        items: p.items.into_iter().map(CriterionView::from).collect(),
                        closed_ms: None,
                    };
                    save(tx, &view)?;
                    Ok(Ok(view.id))
                },
                move |id, rev| crate::events::changed_id(&hub, id, rev),
            )
            .await
            .internal("set task criteria")?
            .map_err(Fail::Domain)?;
        Ok(Done {
            rev: rev.to_string(),
        })
    }
}
