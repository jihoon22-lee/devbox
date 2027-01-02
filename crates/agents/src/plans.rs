//! Plans are snapshots, never instructions or evidence of completion.
mod outline;
#[cfg(test)]
mod tests;
use crate::{
    AgentsError, AgentsService,
    service::{Result, now_ms},
    state::AgentState,
    store,
    task_info::{PlanProgress, PlanSource, PlanStep, TaskPlan},
};
use devbox_harness::model::{ChatPlanProgress, ChatPlanStep};
use devbox_protocol::{Done, Fail, Internal};
pub use outline::{AnchorKind, GetOutline, Outline, OutlineAnchor};
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetPlan {
    pub id: String,
    pub source: PlanSource,
    pub version: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EditPlan {
    pub id: String,
    pub version: u32,
    pub steps: Vec<PlanStep>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PlanView {
    pub plan: TaskPlan,
    pub latest: u32,
}

fn key(source: PlanSource) -> &'static str {
    match source {
        PlanSource::User => "user",
        PlanSource::Tool => "tool",
    }
}

fn valid(steps: &[PlanStep]) -> bool {
    steps.len() <= 64
        && steps.iter().all(|s| {
            !s.text.trim().is_empty()
                && s.text.len() <= 1024
                && !s
                    .text
                    .chars()
                    .any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
        })
        && steps.iter().map(|s| s.text.len()).sum::<usize>() <= 32 * 1024
}

fn latest(tx: &Transaction<'_>, id: &str, source: PlanSource) -> rusqlite::Result<u32> {
    tx.prepare_cached(
        "SELECT coalesce(max(version),0) FROM agents_plans WHERE task=?1 AND source=?2",
    )?
    .query_row(params![id, key(source)], |row| row.get(0))
}

fn read(
    tx: &Transaction<'_>,
    id: &str,
    source: PlanSource,
    version: u32,
) -> rusqlite::Result<Option<TaskPlan>> {
    if version == 0 {
        return Ok(Some(TaskPlan {
            id: id.into(),
            version,
            at_ms: 0,
            source,
            steps: vec![],
            position: None,
            generation: None,
        }));
    }
    let body = tx
        .prepare_cached("SELECT body FROM agents_plans WHERE task=?1 AND source=?2 AND version=?3")?
        .query_row(params![id, key(source), version], |row| {
            row.get::<_, String>(0)
        })
        .optional()?;
    Ok(body
        .and_then(|s| serde_json::from_str::<TaskPlan>(&s).ok())
        .filter(|v| v.id == id && v.source == source && v.version == version && valid(&v.steps)))
}

fn append(tx: &Transaction<'_>, plan: &TaskPlan) -> rusqlite::Result<()> {
    let body = serde_json::to_string(plan)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    tx.prepare_cached(
        "INSERT INTO agents_plans(task,source,version,at_ms,body) VALUES(?1,?2,?3,?4,?5)",
    )?
    .execute(params![
        plan.id,
        key(plan.source),
        plan.version,
        plan.at_ms,
        body
    ])?;
    Ok(())
}

/// Called in the transaction that records the actual timeline position.
/// Free-form plans and clipped text remain in the transcript only.
pub(crate) fn reported(
    tx: &Transaction<'_>,
    id: &str,
    generation: u32,
    position: u64,
    at_ms: i64,
    items: &[ChatPlanStep],
) -> rusqlite::Result<()> {
    if items.len() > 64 {
        return Ok(());
    }
    let steps = items
        .iter()
        .map(|item| PlanStep {
            text: item.text.clone(),
            status: match item.status {
                ChatPlanProgress::Pending => PlanProgress::Pending,
                ChatPlanProgress::InProgress => PlanProgress::InProgress,
                ChatPlanProgress::Completed => PlanProgress::Completed,
                ChatPlanProgress::Failed => PlanProgress::Failed,
                ChatPlanProgress::Skipped => PlanProgress::Skipped,
            },
        })
        .collect::<Vec<_>>();
    if !valid(&steps) {
        return Ok(());
    }
    let source = PlanSource::Tool;
    let version = latest(tx, id, source)?;
    if version == u32::MAX
        || read(tx, id, source, version)?.is_some_and(|old| {
            // A replay can replace the original row after a later turn's plan arrived.
            let prior = (old.generation, old.position);
            let incoming = (Some(generation), Some(position));
            prior > incoming || prior == incoming && old.steps == steps
        })
    {
        return Ok(());
    }
    append(
        tx,
        &TaskPlan {
            id: id.into(),
            source,
            version: version + 1,
            position: Some(position),
            generation: Some(generation),
            at_ms,
            steps,
        },
    )
}

impl AgentsService {
    pub async fn plan(&self, request: GetPlan) -> Result<PlanView> {
        if request.version == Some(0) {
            return Err(AgentsError::InvalidInput.into());
        }
        self.db
            .read(move |tx| {
                if !tx
                    .prepare_cached("SELECT 1 FROM agents_tasks WHERE id=?1")?
                    .exists([&request.id])?
                {
                    return Ok(Err(AgentsError::NotFound { id: request.id }));
                }
                let latest = latest(tx, &request.id, request.source)?;
                let version = request.version.unwrap_or(latest);
                let Some(plan) = read(tx, &request.id, request.source, version)? else {
                    return Ok(Err(AgentsError::ListChanged));
                };
                Ok(Ok(PlanView { latest, plan }))
            })
            .await
            .internal("read plan revision")?
            .map_err(Fail::Domain)
    }

    pub async fn set_plan(&self, request: EditPlan) -> Result<Done> {
        if !valid(&request.steps) {
            return Err(AgentsError::InvalidInput.into());
        }
        let hub = self.hub.clone();
        let (_, rev) = self
            .db
            .write_checked_with_commit(
                move |tx| {
                    let Some(task) = store::get(tx, &request.id)? else {
                        return Ok(Err(AgentsError::NotFound { id: request.id }));
                    };
                    if task.state == AgentState::Closed {
                        return Ok(Err(AgentsError::BadState {
                            state: "closed".into(),
                        }));
                    }
                    let source = PlanSource::User;
                    let version = latest(tx, &task.id, source)?;
                    if version != request.version || version == u32::MAX {
                        return Ok(Err(AgentsError::ListChanged));
                    }
                    append(
                        tx,
                        &TaskPlan {
                            id: task.id.clone(),
                            source,
                            version: version + 1,
                            at_ms: now_ms(),
                            steps: request.steps,
                            position: None,
                            generation: None,
                        },
                    )?;
                    Ok(Ok(task.id))
                },
                move |id, rev| crate::events::changed_id(&hub, id, rev),
            )
            .await
            .internal("append personal plan")??;
        Ok(Done {
            rev: rev.to_string(),
        })
    }
}
